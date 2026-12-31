use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tauri::{Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow};

use crate::{terminal_window_label, terminal_window_number, window_layout::WindowLayout};

const SESSION_VERSION: u8 = 1;
const MAX_SESSION_BYTES: u64 = 1024 * 1024;
const SAVE_DELAY: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct SavedGeometry {
    display_name: Option<String>,
    work_x: i32,
    work_y: i32,
    offset_x: f64,
    offset_y: f64,
    width: f64,
    height: f64,
}

impl SavedGeometry {
    fn from_frame(
        monitor: &Monitor,
        position: PhysicalPosition<i32>,
        size: PhysicalSize<u32>,
    ) -> Option<Self> {
        let area = WorkArea::from_monitor(monitor);
        if !area.valid() || size.width == 0 || size.height == 0 {
            return None;
        }
        Some(Self {
            display_name: monitor.name().cloned(),
            work_x: area.x,
            work_y: area.y,
            offset_x: (f64::from(position.x) - f64::from(area.x)) / area.scale,
            offset_y: (f64::from(position.y) - f64::from(area.y)) / area.scale,
            width: f64::from(size.width) / area.scale,
            height: f64::from(size.height) / area.scale,
        })
    }

    fn is_on(&self, monitor: &Monitor) -> bool {
        monitor.name() == self.display_name.as_ref()
            && monitor.work_area().position.x == self.work_x
            && monitor.work_area().position.y == self.work_y
    }

    fn monitor<'a>(&self, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
        monitors
            .iter()
            .find(|monitor| self.is_on(monitor))
            .or_else(|| {
                let name = self.display_name.as_ref()?;
                let mut matches = monitors
                    .iter()
                    .filter(|monitor| monitor.name() == Some(name));
                let first = matches.next()?;
                matches.next().is_none().then_some(first)
            })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct WindowPlacement {
    #[serde(flatten)]
    preferred: SavedGeometry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fallback: Option<SavedGeometry>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct SavedWindow {
    geometry: Option<WindowPlacement>,
    layout: Option<WindowLayout>,
    #[serde(skip)]
    live_fallback: Option<SavedGeometry>,
    #[serde(skip)]
    restoring: bool,
}

impl SavedWindow {
    fn observe(&mut self, observation: GeometryObservation) {
        let GeometryObservation {
            geometry,
            monitors,
            relocated,
        } = observation;
        let Some(placement) = &mut self.geometry else {
            self.geometry = Some(WindowPlacement {
                preferred: geometry,
                fallback: None,
            });
            return;
        };
        let preferred = placement.preferred.monitor(&monitors);
        let on_preferred = preferred.is_some_and(|monitor| geometry.is_on(monitor));
        let previous = self.live_fallback.as_ref();
        let previous_monitor = previous.and_then(|previous| previous.monitor(&monitors));
        let on_fallback = previous.is_some()
            && !on_preferred
            && previous_monitor.is_none_or(|monitor| geometry.is_on(monitor));

        if preferred.is_none() || on_fallback {
            // The first observation after a display disappears is the system's
            // relocation. Save later movement while that fallback display is attached.
            if !relocated && previous_monitor.is_some() && previous != Some(&geometry) {
                placement.fallback = Some(geometry.clone());
            }
            self.live_fallback = Some(geometry);
        } else {
            if !on_preferred {
                placement.fallback = None;
            }
            placement.preferred = geometry;
            self.live_fallback = None;
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct WindowSession {
    version: u8,
    #[cfg(windows)]
    #[serde(default)]
    integrated_tabs: bool,
    last_geometry: Option<WindowPlacement>,
    windows: BTreeMap<u64, SavedWindow>,
    #[serde(default)]
    focused_window: Option<u64>,
}

impl WindowSession {
    fn load(path: &Path) -> Self {
        let bytes = fs::metadata(path)
            .ok()
            .filter(|metadata| metadata.len() <= MAX_SESSION_BYTES)
            .and_then(|_| fs::read(path).ok());
        Self::decode(bytes.as_deref().unwrap_or_default())
    }

    fn decode(bytes: &[u8]) -> Self {
        let mut session = serde_json::from_slice::<Self>(bytes)
            .ok()
            .filter(|session| session.version == SESSION_VERSION)
            .unwrap_or_else(|| Self {
                version: SESSION_VERSION,
                #[cfg(windows)]
                integrated_tabs: false,
                last_geometry: serde_json::from_slice(bytes).ok(),
                windows: BTreeMap::new(),
                focused_window: None,
            });
        #[cfg(windows)]
        if !session.integrated_tabs {
            // Migrate just the original default once, including the fallback
            // used when the saved monitor is disconnected.
            session.integrated_tabs = true;
            let windows = session
                .windows
                .values_mut()
                .filter_map(|w| w.geometry.as_mut());
            for placement in session.last_geometry.iter_mut().chain(windows) {
                for frame in
                    std::iter::once(&mut placement.preferred).chain(&mut placement.fallback)
                {
                    if (frame.width, frame.height) == (1200., 760.) {
                        (frame.width, frame.height) = (1113., 626.);
                    }
                }
            }
        }
        // The configured Tauri window is always called main. If the prior main
        // was closed, promote the first surviving window and keep its layout.
        let previous_focus = session.focused_window.take();
        session.windows = session
            .windows
            .into_iter()
            .enumerate()
            .map(|(index, (number, mut window))| {
                let restored_number = index as u64 + 1;
                if previous_focus == Some(number) {
                    session.focused_window = Some(restored_number);
                }
                window.layout = window.layout.filter(WindowLayout::is_valid);
                (restored_number, window)
            })
            .collect();
        session.windows.entry(1).or_default();
        session
    }
}

#[derive(Clone, Copy, Debug)]
struct WorkArea {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: f64,
}

impl WorkArea {
    fn from_monitor(monitor: &Monitor) -> Self {
        let area = monitor.work_area();
        Self {
            x: area.position.x,
            y: area.position.y,
            width: area.size.width,
            height: area.size.height,
            scale: monitor.scale_factor(),
        }
    }

    fn valid(self) -> bool {
        self.width > 0 && self.height > 0 && self.scale.is_finite() && self.scale > 0.0
    }

    fn intersects(self, position: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> bool {
        let (x, y, left, top) = (
            i64::from(position.x),
            i64::from(position.y),
            i64::from(self.x),
            i64::from(self.y),
        );
        self.valid()
            && x < left + i64::from(self.width)
            && y < top + i64::from(self.height)
            && x + i64::from(size.width) > left
            && y + i64::from(size.height) > top
    }
}

fn fit_saved_geometry(
    saved: &SavedGeometry,
    area: WorkArea,
) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    if !area.valid()
        || ![saved.offset_x, saved.offset_y, saved.width, saved.height]
            .iter()
            .all(|value| value.is_finite())
        || !(1.0..=16384.0).contains(&saved.width)
        || !(1.0..=16384.0).contains(&saved.height)
    {
        return None;
    }

    let width = (saved.width * area.scale)
        .round()
        .clamp(1.0, f64::from(area.width));
    let height = (saved.height * area.scale)
        .round()
        .clamp(1.0, f64::from(area.height));
    let x = (f64::from(area.x) + saved.offset_x * area.scale).clamp(
        f64::from(area.x),
        f64::from(area.x) + f64::from(area.width) - width,
    );
    let y = (f64::from(area.y) + saved.offset_y * area.scale).clamp(
        f64::from(area.y),
        f64::from(area.y) + f64::from(area.height) - height,
    );
    Some((
        PhysicalPosition::new(x.round() as i32, y.round() as i32),
        PhysicalSize::new(width as u32, height as u32),
    ))
}

fn same_monitor(left: &Monitor, right: &Monitor) -> bool {
    left.name() == right.name() && left.work_area().position == right.work_area().position
}

fn place_on_monitor(
    window: &WebviewWindow,
    saved: &SavedGeometry,
    monitor: &Monitor,
) -> Option<SavedGeometry> {
    let (position, size) = fit_saved_geometry(saved, WorkArea::from_monitor(monitor))?;
    if let Err(error) = window.set_size(size) {
        eprintln!("Unable to restore terminal window size: {error}");
        return None;
    }
    if let Err(error) = window.set_position(position) {
        eprintln!("Unable to restore terminal window position: {error}");
        return None;
    }
    // Query the applied frame on the same display so window-manager clamping
    // does not look like a later user move.
    let applied = window
        .current_monitor()
        .ok()
        .flatten()
        .filter(|current| same_monitor(current, monitor))
        .and_then(|_| {
            SavedGeometry::from_frame(
                monitor,
                window.outer_position().ok()?,
                window.inner_size().ok()?,
            )
        });
    applied.or_else(|| SavedGeometry::from_frame(monitor, position, size))
}

fn restore_geometry(
    window: &WebviewWindow,
    placement: &WindowPlacement,
    monitors: &[Monitor],
) -> Option<SavedGeometry> {
    if let Some(monitor) = placement.preferred.monitor(monitors) {
        place_on_monitor(window, &placement.preferred, monitor);
        return None;
    }
    if let Some(fallback) = &placement.fallback
        && let Some(monitor) = fallback.monitor(monitors)
    {
        return place_on_monitor(window, fallback, monitor);
    }
    let usable = |candidate: Monitor| {
        monitors.iter().find(|monitor| {
            same_monitor(monitor, &candidate) && WorkArea::from_monitor(monitor).valid()
        })
    };
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .and_then(usable)
        .or_else(|| window.primary_monitor().ok().flatten().and_then(usable))
        .or_else(|| {
            monitors
                .iter()
                .find(|monitor| WorkArea::from_monitor(monitor).valid())
        })?;
    place_on_monitor(window, &placement.preferred, monitor)
}

pub fn cascade(window: &WebviewWindow, source: &WebviewWindow) {
    let (Ok(position), Ok(size), Ok(Some(monitor))) = (
        source.outer_position(),
        window.outer_size(),
        source.current_monitor(),
    ) else {
        return;
    };
    let area = WorkArea::from_monitor(&monitor);
    if !area.valid() {
        return;
    }
    let offset = (28.0 * area.scale).round() as i64;
    let max_x = i64::from(area.x) + i64::from(area.width.saturating_sub(size.width));
    let max_y = i64::from(area.y) + i64::from(area.height.saturating_sub(size.height));
    let next_axis = |current: i32, minimum: i32, maximum: i64| {
        let minimum = i64::from(minimum);
        let shifted = i64::from(current) + offset;
        if shifted > maximum {
            minimum
        } else {
            shifted.max(minimum)
        }
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    };
    let target = PhysicalPosition::new(
        next_axis(position.x, area.x, max_x),
        next_axis(position.y, area.y, max_y),
    );
    if let Err(error) = window.set_position(target) {
        eprintln!("Unable to position terminal window: {error}");
    }
}

struct GeometryObservation {
    geometry: SavedGeometry,
    monitors: Vec<Monitor>,
    relocated: bool,
}

fn capture(
    window: &WebviewWindow,
    previous: Option<&WindowPlacement>,
    recover: bool,
) -> Option<GeometryObservation> {
    if window.is_maximized().ok()? || window.is_minimized().ok()? || window.is_fullscreen().ok()? {
        return None;
    }
    let position = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    let monitors = window.available_monitors().ok()?;
    let reachable = |monitor: &&Monitor| WorkArea::from_monitor(monitor).intersects(position, size);
    let current = window.current_monitor().ok().flatten();
    let monitor = current
        .as_ref()
        .and_then(|current| {
            monitors
                .iter()
                .find(|monitor| same_monitor(monitor, current))
                .filter(reachable)
        })
        .or_else(|| monitors.iter().find(reachable));
    if let Some(geometry) =
        monitor.and_then(|monitor| SavedGeometry::from_frame(monitor, position, size))
    {
        return Some(GeometryObservation {
            geometry,
            monitors,
            relocated: false,
        });
    }
    let previous =
        previous.filter(|saved| recover && saved.preferred.monitor(&monitors).is_none())?;
    let geometry = restore_geometry(window, previous, &monitors)?;
    Some(GeometryObservation {
        geometry,
        monitors,
        relocated: true,
    })
}

fn save_session(session: &WindowSession, path: &Path) {
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let Some(directory) = path.parent() else {
            return Ok(());
        };
        let contents = serde_json::to_vec(session)?;
        if contents.len() as u64 > MAX_SESSION_BYTES {
            return Err("terminal window session exceeds the size limit".into());
        }
        fs::create_dir_all(directory)?;
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temporary, contents)?;
        fs::rename(temporary, path)?;
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("Unable to save terminal window session: {error}");
    }
}

enum GeometryEvent {
    Save(BTreeSet<u64>),
    Close(u64, Box<SavedWindow>),
    #[cfg(target_os = "macos")]
    Quit,
}

struct PendingGeometry {
    session: WindowSession,
    changed: BTreeSet<u64>,
    save_after: Option<Instant>,
    close: VecDeque<(u64, Box<SavedWindow>)>,
    #[cfg(target_os = "macos")]
    quit: bool,
}

impl PendingGeometry {
    fn schedule_save(&mut self) {
        self.save_after
            .get_or_insert_with(|| Instant::now() + SAVE_DELAY);
    }
}

struct GeometryQueue {
    pending: Mutex<PendingGeometry>,
    ready: Condvar,
}

impl GeometryQueue {
    fn new(session: WindowSession) -> Self {
        Self {
            pending: Mutex::new(PendingGeometry {
                session,
                changed: BTreeSet::new(),
                save_after: None,
                close: VecDeque::new(),
                #[cfg(target_os = "macos")]
                quit: false,
            }),
            ready: Condvar::new(),
        }
    }

    fn pending(&self) -> MutexGuard<'_, PendingGeometry> {
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn next(&self) -> GeometryEvent {
        let mut pending = self.pending();
        loop {
            if let Some((number, window)) = pending.close.pop_front() {
                return GeometryEvent::Close(number, window);
            }
            #[cfg(target_os = "macos")]
            if pending.quit {
                return GeometryEvent::Quit;
            }
            if let Some(deadline) = pending.save_after {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    pending.save_after = None;
                    return GeometryEvent::Save(std::mem::take(&mut pending.changed));
                }
                pending = self
                    .ready
                    .wait_timeout(pending, remaining)
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0;
            } else {
                pending = self
                    .ready
                    .wait(pending)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }
    }

    fn record_geometry(&self, number: u64, window: &WebviewWindow, recover: bool) {
        let previous = {
            let pending = self.pending();
            let Some(saved) = pending
                .session
                .windows
                .get(&number)
                .filter(|saved| !saved.restoring)
            else {
                return;
            };
            saved.geometry.clone()
        };
        let Some(observation) = capture(window, previous.as_ref(), recover) else {
            return;
        };
        let mut pending = self.pending();
        let Some(saved) = pending
            .session
            .windows
            .get_mut(&number)
            .filter(|saved| !saved.restoring)
        else {
            return;
        };
        saved.observe(observation);
        pending.session.last_geometry = saved.geometry.clone();
    }

    fn save(&self, path: &Path) {
        let snapshot = self.pending().session.clone();
        save_session(&snapshot, path);
    }
}

pub struct GeometryManager {
    queue: Arc<GeometryQueue>,
}

impl GeometryManager {
    pub fn start(app: tauri::AppHandle, path: PathBuf) -> std::io::Result<Self> {
        let queue = Arc::new(GeometryQueue::new(WindowSession::load(&path)));
        let worker = Arc::clone(&queue);
        thread::Builder::new()
            .name("rterm-tauri-window-geometry".to_owned())
            .spawn(move || {
                loop {
                    match worker.next() {
                        GeometryEvent::Save(changed) => {
                            for number in changed {
                                if let Some(window) =
                                    app.get_webview_window(&terminal_window_label(number))
                                {
                                    worker.record_geometry(number, &window, true);
                                }
                            }
                            worker.save(&path);
                        }
                        GeometryEvent::Close(number, mut saved_window) => {
                            let window = app.get_webview_window(&terminal_window_label(number));
                            if !saved_window.restoring
                                && let Some(observation) = window.as_ref().and_then(|window| {
                                    capture(window, saved_window.geometry.as_ref(), false)
                                })
                            {
                                saved_window.observe(observation);
                            }
                            if saved_window.geometry.is_some() {
                                worker.pending().session.last_geometry =
                                    saved_window.geometry.clone();
                            }
                            worker.save(&path);
                            if let Some(window) = window
                                && let Err(error) = window.destroy()
                            {
                                eprintln!("Unable to close terminal window: {error}");
                                saved_window.restoring = false;
                                worker
                                    .pending()
                                    .session
                                    .windows
                                    .insert(number, *saved_window);
                                worker.save(&path);
                            }
                        }
                        #[cfg(target_os = "macos")]
                        GeometryEvent::Quit => {
                            let mut windows =
                                app.webview_windows().into_values().collect::<Vec<_>>();
                            windows
                                .sort_by_cached_key(|window| window.is_focused().unwrap_or(false));
                            for window in windows {
                                if let Some(number) = terminal_window_number(window.label()) {
                                    worker.record_geometry(number, &window, false);
                                }
                            }
                            worker.save(&path);
                            app.exit(0);
                            return;
                        }
                    }
                }
            })?;
        Ok(Self { queue })
    }

    pub fn initial_windows(&self) -> (Vec<u64>, Option<u64>) {
        let pending = self.queue.pending();
        (
            pending.session.windows.keys().copied().collect(),
            pending.session.focused_window,
        )
    }

    pub fn register_window(&self, number: u64) {
        self.queue
            .pending()
            .session
            .windows
            .entry(number)
            .or_default()
            .restoring = true;
    }

    pub fn placement_finished(&self, number: u64) {
        if let Some(window) = self.queue.pending().session.windows.get_mut(&number) {
            window.restoring = false;
        }
    }

    pub fn discard_window(&self, number: u64) {
        let mut pending = self.queue.pending();
        pending.session.windows.remove(&number);
        pending.changed.remove(&number);
        pending.schedule_save();
        self.queue.ready.notify_one();
    }

    pub fn restore(&self, window: &WebviewWindow, allow_last_geometry: bool) {
        let Some(number) = terminal_window_number(window.label()) else {
            return;
        };
        let placement = {
            let mut pending = self.queue.pending();
            let last_geometry = pending
                .session
                .last_geometry
                .as_ref()
                .filter(|_| allow_last_geometry)
                .cloned();
            let Some(saved) = pending.session.windows.get_mut(&number) else {
                return;
            };
            let Some(placement) = saved.geometry.clone().or(last_geometry) else {
                saved.restoring = false;
                return;
            };
            saved.geometry = Some(placement.clone());
            saved.restoring = true;
            placement
        };
        let live_fallback = window
            .available_monitors()
            .ok()
            .and_then(|monitors| restore_geometry(window, &placement, &monitors));
        if let Some(saved) = self.queue.pending().session.windows.get_mut(&number) {
            saved.live_fallback = live_fallback;
            saved.restoring = false;
        }
    }

    pub fn layout(&self, number: u64) -> Option<WindowLayout> {
        self.queue
            .pending()
            .session
            .windows
            .get(&number)?
            .layout
            .clone()
    }

    pub fn set_layout(&self, number: u64, layout: WindowLayout) -> Result<(), String> {
        let mut pending = self.queue.pending();
        let window = pending
            .session
            .windows
            .get_mut(&number)
            .ok_or_else(|| "terminal window is no longer open".to_owned())?;
        if window.layout.as_ref() != Some(&layout) {
            window.layout = Some(layout);
            pending.schedule_save();
            self.queue.ready.notify_one();
        }
        Ok(())
    }

    pub fn changed(&self, number: u64) {
        let mut pending = self.queue.pending();
        if pending.session.windows.contains_key(&number) {
            pending.changed.insert(number);
            pending.schedule_save();
            self.queue.ready.notify_one();
        }
    }

    pub fn focused(&self, number: u64) {
        let mut pending = self.queue.pending();
        if pending.session.focused_window != Some(number)
            && pending.session.windows.contains_key(&number)
        {
            pending.session.focused_window = Some(number);
            pending.schedule_save();
            self.queue.ready.notify_one();
        }
    }

    pub fn close(&self, number: u64) {
        let mut pending = self.queue.pending();
        // Once closed, late renderer updates cannot put the window back.
        if let Some(window) = pending.session.windows.remove(&number) {
            if pending.session.focused_window == Some(number) {
                pending.session.focused_window = None;
            }
            pending.changed.remove(&number);
            pending.close.push_back((number, Box::new(window)));
            self.queue.ready.notify_one();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn quit(&self) {
        self.queue.pending().quit = true;
        self.queue.ready.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{from_value, json, to_vec};

    use super::{
        GeometryEvent, GeometryManager, GeometryQueue, SavedGeometry, WindowPlacement,
        WindowSession, WorkArea, fit_saved_geometry,
    };

    fn saved() -> SavedGeometry {
        SavedGeometry {
            display_name: Some("Display".to_owned()),
            work_x: 0,
            work_y: 0,
            offset_x: 100.0,
            offset_y: 80.0,
            width: 900.0,
            height: 600.0,
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_default_size_migrates_once_and_preserves_custom_bounds() {
        let mut old = saved();
        (old.width, old.height) = (1200., 760.);
        let data = json!({ "version": 1, "windows": { "1": {
            "geometry": WindowPlacement { preferred: old.clone(), fallback: Some(saved()) }
        }}});
        let mut session = WindowSession::decode(&to_vec(&data).unwrap());
        let placement = session
            .windows
            .get_mut(&1)
            .unwrap()
            .geometry
            .as_mut()
            .unwrap();
        assert_eq!(
            (placement.preferred.width, placement.preferred.height),
            (1113., 626.)
        );
        assert_eq!(placement.fallback, Some(saved()));
        placement.preferred = old.clone();
        let restored = WindowSession::decode(&to_vec(&session).unwrap());
        assert_eq!(
            restored.windows[&1].geometry.as_ref().unwrap().preferred,
            old
        );
    }

    #[test]
    fn restores_logical_bounds_at_the_current_display_scale() {
        let area = WorkArea {
            x: -2400,
            y: 40,
            width: 2400,
            height: 1600,
            scale: 2.0,
        };
        let (position, size) = fit_saved_geometry(&saved(), area).unwrap();
        assert_eq!((position.x, position.y), (-2200, 200));
        assert_eq!((size.width, size.height), (1800, 1200));
    }

    #[test]
    fn clamps_bounds_to_a_smaller_work_area() {
        let area = WorkArea {
            x: 0,
            y: 30,
            width: 800,
            height: 500,
            scale: 1.0,
        };
        let (position, size) = fit_saved_geometry(&saved(), area).unwrap();
        assert_eq!((position.x, position.y), (0, 30));
        assert_eq!((size.width, size.height), (800, 500));
    }

    #[test]
    fn ignores_invalid_saved_bounds() {
        let area = WorkArea {
            x: 0,
            y: 0,
            width: 1600,
            height: 1000,
            scale: 1.0,
        };
        let mut invalid = saved();
        invalid.width = f64::NAN;
        assert!(fit_saved_geometry(&invalid, area).is_none());
    }

    #[test]
    fn resize_events_are_coalesced_and_close_requests_are_deduplicated() {
        let queue = Arc::new(GeometryQueue::new(WindowSession::decode(&[])));
        let manager = GeometryManager {
            queue: Arc::clone(&queue),
        };
        manager.register_window(2);
        for _ in 0..1_000 {
            manager.changed(1);
        }
        manager.changed(2);
        manager.close(1);
        manager.close(1);
        {
            let pending = queue.pending();
            assert_eq!(pending.close.len(), 1);
            assert_eq!(pending.changed.iter().copied().collect::<Vec<_>>(), [2]);
        }
        assert!(matches!(queue.next(), GeometryEvent::Close(1, _)));
        assert!(
            matches!(queue.next(), GeometryEvent::Save(changed) if changed.iter().copied().eq([2]))
        );
    }

    #[test]
    fn legacy_geometry_starts_one_window_without_a_saved_layout() {
        let session = WindowSession::decode(&to_vec(&saved()).unwrap());
        assert_eq!(session.last_geometry.unwrap().preferred.width, 900.0);
        assert_eq!(session.windows.len(), 1);
        assert!(session.windows[&1].layout.is_none());
    }

    #[test]
    fn placement_round_trips_both_displays_without_live_observation_state() {
        let mut session = WindowSession::decode(&[]);
        let preferred = saved();
        let mut fallback = saved();
        fallback.display_name = Some("Other display".to_owned());
        fallback.offset_x = 220.0;
        let placement = WindowPlacement {
            preferred: preferred.clone(),
            fallback: Some(fallback.clone()),
        };
        session.last_geometry = Some(placement.clone());
        let window = session.windows.get_mut(&1).unwrap();
        window.geometry = Some(placement);
        window.live_fallback = Some(fallback.clone());
        window.restoring = true;

        let encoded = to_vec(&session).unwrap();
        let legacy_shape = serde_json::from_slice::<serde_json::Value>(&encoded).unwrap();
        let geometry = &legacy_shape["windows"]["1"]["geometry"];
        assert_eq!(geometry["display_name"], "Display");
        assert_eq!(geometry["fallback"]["display_name"], "Other display");

        let reopened = WindowSession::decode(&encoded);
        let window = &reopened.windows[&1];
        assert_eq!(window.geometry.as_ref().unwrap().preferred, preferred);
        assert_eq!(
            window.geometry.as_ref().unwrap().fallback.as_ref(),
            Some(&fallback)
        );
        assert_eq!(reopened.last_geometry.unwrap().fallback, Some(fallback));
        assert!(window.live_fallback.is_none());
        assert!(!window.restoring);
    }

    #[test]
    fn closing_main_promotes_the_survivor_and_ignores_late_renderer_updates() {
        let manager = GeometryManager {
            queue: Arc::new(GeometryQueue::new(WindowSession::decode(&[]))),
        };
        manager.register_window(2);
        manager.focused(2);
        let layout = from_value(
            json!({ "activeTab": 0, "tabs": [{ "activePane": 1, "root": {
            "kind": "split", "direction": "horizontal", "ratio": 0.5,
            "first": { "kind": "pane" }, "second": { "kind": "pane" }
        }}] }),
        )
        .unwrap();
        manager.set_layout(2, layout).unwrap();
        let saved_layout = manager.layout(2).unwrap();
        manager.close(1);
        manager.focused(1);
        assert!(manager.set_layout(1, saved_layout.clone()).is_err());
        let saved = to_vec(&manager.queue.pending().session).unwrap();
        let reopened = WindowSession::decode(&saved);
        assert_eq!(reopened.windows.len(), 1);
        assert_eq!(reopened.windows[&1].layout.as_ref(), Some(&saved_layout));
        assert_eq!(reopened.focused_window, Some(1));
    }
}
