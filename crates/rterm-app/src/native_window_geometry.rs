//! Normal native window geometry; no renderer, terminal or immersive-mode ownership.
//!
//! macOS queries each target NSScreen.visibleFrame through safe `AppKit` APIs.
//! Logical frame-relative insets are applied to winit's physical monitor origin,
//! so Retina scales and negative/mixed-screen origins are never conflated.
//! Platforms lacking a safe work-area adapter use a documented reserve fallback.
use std::{fs, path::Path, sync::OnceLock, time::Instant};
#[path = "native_geometry_writer.rs"]
mod native_geometry_writer;
use native_geometry_writer::GeometryStore;

fn store() -> &'static GeometryStore {
    static STORE: OnceLock<GeometryStore> = OnceLock::new();
    STORE.get_or_init(GeometryStore::default)
}

/// Keep the exit wait outside winit callbacks, including `run_app` error returns.
/// Window close/hide only requests a background flush and keeps the shared
/// writer alive for other windows and later reopen operations.
pub(super) struct FlushOnExit;
impl Drop for FlushOnExit {
    fn drop(&mut self) {
        if let Err(error) = store().shutdown() {
            eprintln!("native window geometry shutdown failed: {error}");
        }
    }
}

pub(super) fn flush_soon(path: &Path) {
    store().flush_soon(path);
}

pub(super) fn publish(path: &Path, contents: String) -> std::io::Result<()> {
    if store().cached(path).as_deref() != Some(contents.as_str()) {
        store().publish(path, contents)?;
    }
    Ok(())
}

pub(super) fn flush_until(path: &Path, deadline: Instant) -> std::io::Result<()> {
    store().flush_until(path, deadline)
}

use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::InnerSizeWriter,
    monitor::MonitorHandle,
    window::Window,
};

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub(super) struct Geometry {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    scale: f64,
}

impl Geometry {
    /// Upgrade only the exact 96-DPI legacy default. Preserve the origin and
    /// any hand-sized frame. New session records opt out even at this size.
    #[cfg(windows)]
    pub(super) fn upgrade_legacy_default(mut self) -> Self {
        if (self.width, self.height, self.scale) == (828.0, 587.0, 1.0) {
            self.width = 1113.0;
            self.height = 626.0;
        }
        self
    }

    fn is_valid(self) -> bool {
        [self.x, self.y, self.width, self.height, self.scale]
            .iter()
            .all(|value| value.is_finite())
            && self.width >= 160.0
            && self.height >= 120.0
            && self.scale > 0.0
    }
}

#[derive(Clone, Copy, Debug)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    scale: f64,
}

fn usable_area(position: PhysicalPosition<i32>, size: PhysicalSize<u32>, scale: f64) -> Area {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let width = f64::from(size.width) / scale;
    let height = f64::from(size.height) / scale;
    let side_margin = 24.0_f64.min(width / 10.0);
    let top = 32.0_f64.min(height / 10.0);
    let bottom = 96.0_f64.min(height / 5.0);
    Area {
        x: f64::from(position.x) + side_margin * scale,
        y: f64::from(position.y) + top * scale,
        width: (width - side_margin * 2.0).max(1.0),
        height: (height - top - bottom).max(1.0),
        scale,
    }
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn visible_area(
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    scale: f64,
    frame: Rect,
    visible: Rect,
) -> Option<Area> {
    if ![
        scale,
        frame.x,
        frame.y,
        frame.width,
        frame.height,
        visible.x,
        visible.y,
        visible.width,
        visible.height,
    ]
    .iter()
    .all(|v| v.is_finite())
        || scale <= 0.0
        || frame.width <= 0.0
        || frame.height <= 0.0
        || visible.width <= 0.0
        || visible.height <= 0.0
    {
        return None;
    }
    let left = (visible.x - frame.x).max(0.0);
    let right = ((frame.x + frame.width) - (visible.x + visible.width)).max(0.0);
    let bottom = (visible.y - frame.y).max(0.0);
    let top = ((frame.y + frame.height) - (visible.y + visible.height)).max(0.0);
    let width = f64::from(size.width) / scale - left - right;
    let height = f64::from(size.height) / scale - top - bottom;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some(Area {
        x: f64::from(position.x) + left * scale,
        y: f64::from(position.y) + top * scale,
        width,
        height,
        scale,
    })
}

#[cfg(target_os = "macos")]
fn platform_area(monitor: &MonitorHandle) -> Option<Area> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSScreen;
    use objc2_foundation::{NSNumber, NSString};
    use winit::platform::macos::MonitorHandleExtMacOS;
    let mtm = MainThreadMarker::new()?;
    let key = NSString::from_str("NSScreenNumber");
    let screens = NSScreen::screens(mtm);
    for index in 0..screens.count() {
        let screen = screens.objectAtIndex(index);
        let description = screen.deviceDescription();
        let Some(value) = description.objectForKey(&key) else {
            continue;
        };
        let Some(number) = value.downcast_ref::<NSNumber>() else {
            continue;
        };
        if number.unsignedIntValue() != monitor.native_id() {
            continue;
        }
        let frame = screen.frame();
        let visible = screen.visibleFrame();
        return visible_area(
            monitor.position(),
            monitor.size(),
            monitor.scale_factor(),
            Rect {
                x: frame.origin.x,
                y: frame.origin.y,
                width: frame.size.width,
                height: frame.size.height,
            },
            Rect {
                x: visible.origin.x,
                y: visible.origin.y,
                width: visible.size.width,
                height: visible.size.height,
            },
        );
    }
    None
}

#[cfg(target_os = "windows")]
fn platform_area(monitor: &MonitorHandle) -> Option<Area> {
    use winit::platform::windows::MonitorHandleExtWindows;
    let (x, y, width, height) = rterm_native::window_work_area_windows::query(monitor.hmonitor())?;
    let scale = monitor.scale_factor();
    Some(physical_work_area(x, y, width, height, scale))
}

#[cfg(any(target_os = "windows", test))]
fn physical_work_area(x: i32, y: i32, width: u32, height: u32, scale: f64) -> Area {
    Area {
        x: f64::from(x),
        y: f64::from(y),
        width: f64::from(width) / scale,
        height: f64::from(height) / scale,
        scale,
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_area(_monitor: &MonitorHandle) -> Option<Area> {
    None
}

fn area(monitor: &MonitorHandle) -> Area {
    platform_area(monitor)
        .unwrap_or_else(|| usable_area(monitor.position(), monitor.size(), monitor.scale_factor()))
}

fn overlap(geometry: Geometry, area: Area) -> f64 {
    let right =
        (geometry.x + geometry.width * geometry.scale).min(area.x + area.width * area.scale);
    let bottom =
        (geometry.y + geometry.height * geometry.scale).min(area.y + area.height * area.scale);
    (right - geometry.x.max(area.x)).max(0.0) * (bottom - geometry.y.max(area.y)).max(0.0)
}

fn fit(mut geometry: Geometry, area: Area, first: bool, border: (f64, f64)) -> Geometry {
    let width = if first {
        (area.width * 0.85).max((640.0 + border.0).min(area.width))
    } else {
        area.width
    };
    let height = if first {
        (area.height * 0.85).max((420.0 + border.1).min(area.height))
    } else {
        area.height
    };
    geometry.width = geometry.width.clamp(1.0, (width - border.0).max(1.0));
    geometry.height = geometry.height.clamp(1.0, (height - border.1).max(1.0));
    let outer_width = (geometry.width + border.0) * area.scale;
    let outer_height = (geometry.height + border.1) * area.scale;
    geometry.x = if first {
        area.x + (area.width * area.scale - outer_width) / 2.0
    } else {
        geometry.x.clamp(
            area.x,
            (area.x + area.width * area.scale - outer_width).max(area.x),
        )
    };
    geometry.y = if first {
        area.y + (area.height * area.scale - outer_height) / 2.0
    } else {
        geometry.y.clamp(
            area.y,
            (area.y + area.height * area.scale - outer_height).max(area.y),
        )
    };
    geometry.scale = area.scale;
    geometry
}

fn parse(text: &str) -> Option<Geometry> {
    let values = text
        .split_whitespace()
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if values.len() != 5 {
        return None;
    }
    let geometry = Geometry {
        x: values[0],
        y: values[1],
        width: values[2],
        height: values[3],
        scale: values[4],
    };
    geometry.is_valid().then_some(geometry)
}

pub(super) fn load(path: &Path) -> Option<Geometry> {
    if fs::metadata(path).ok()?.len() > 512 {
        return None;
    }
    parse(&fs::read_to_string(path).ok()?)
}

fn record(geometry: Geometry) -> String {
    format!(
        "{} {} {} {} {}\n",
        geometry.x, geometry.y, geometry.width, geometry.height, geometry.scale
    )
}

#[cfg(test)]
fn write(path: &Path, geometry: Geometry) -> std::io::Result<()> {
    native_geometry_writer::atomic_write(path, &record(geometry))
}

fn snapshot(window: &Window, scale: f64) -> Option<Geometry> {
    // Wayland may reject global positions. Size fitting still works; the
    // compositor retains placement ownership on platforms without this API.
    let position = window
        .outer_position()
        .ok()
        .or_else(|| {
            window
                .current_monitor()
                .or_else(|| window.available_monitors().next())
                .map(|monitor| monitor.position())
        })
        .unwrap_or(PhysicalPosition::new(0, 0));
    let size = window.inner_size();
    if size.width == 0 || size.height == 0 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    Some(Geometry {
        x: f64::from(position.x),
        y: f64::from(position.y),
        width: f64::from(size.width) / scale,
        height: f64::from(size.height) / scale,
        scale,
    })
}

fn normal_window_state(immersive_states: [bool; 5]) -> bool {
    !immersive_states.into_iter().any(|state| state)
}

#[cfg(any(target_os = "macos", test))]
fn fills_work_area(position: PhysicalPosition<i32>, size: PhysicalSize<u32>, area: Area) -> bool {
    let tolerance = area.scale.max(1.0);
    (f64::from(position.x) - area.x).abs() <= tolerance
        && (f64::from(position.y) - area.y).abs() <= tolerance
        && (f64::from(size.width) - area.width * area.scale).abs() <= tolerance
        && (f64::from(size.height) - area.height * area.scale).abs() <= tolerance
}

#[cfg(target_os = "macos")]
fn macos_window_fills_work_area(window: &Window) -> bool {
    let Some(area) = window
        .current_monitor()
        .and_then(|monitor| platform_area(&monitor))
    else {
        return false;
    };
    window
        .outer_position()
        .ok()
        .is_some_and(|position| fills_work_area(position, window.outer_size(), area))
}

fn normal(window: &Window, fullscreen_requested: bool, maximized_requested: bool) -> bool {
    #[cfg(target_os = "macos")]
    let simple_fullscreen = {
        use winit::platform::macos::WindowExtMacOS;
        window.simple_fullscreen()
    };
    #[cfg(not(target_os = "macos"))]
    let simple_fullscreen = false;
    // winit temporarily changes a borderless macOS window's style mask when
    // queried for zoom. That generates layout and move events recursively.
    #[cfg(target_os = "macos")]
    let maximized = maximized_requested || macos_window_fills_work_area(window);
    #[cfg(not(target_os = "macos"))]
    let maximized = maximized_requested || window.is_maximized();
    normal_window_state([
        maximized,
        window.fullscreen().is_some(),
        window.is_minimized().unwrap_or(false),
        simple_fullscreen,
        fullscreen_requested,
    ])
}

fn bounds(position: PhysicalPosition<i32>, size: PhysicalSize<u32>, scale: f64) -> Area {
    Area {
        x: f64::from(position.x),
        y: f64::from(position.y),
        width: f64::from(size.width) / scale,
        height: f64::from(size.height) / scale,
        scale,
    }
}

fn contains(geometry: Geometry, area: Area, border: (f64, f64)) -> bool {
    geometry.x >= area.x
        && geometry.y >= area.y
        && geometry.x + (geometry.width + border.0) * area.scale <= area.x + area.width * area.scale
        && geometry.y + (geometry.height + border.1) * area.scale
            <= area.y + area.height * area.scale
}

fn selected_monitor(window: &Window, geometry: Geometry) -> Option<MonitorHandle> {
    window
        .available_monitors()
        .filter(|monitor| {
            overlap(
                geometry,
                bounds(monitor.position(), monitor.size(), monitor.scale_factor()),
            ) > 0.0
        })
        .max_by(|a, b| {
            overlap(geometry, bounds(a.position(), a.size(), a.scale_factor())).total_cmp(&overlap(
                geometry,
                bounds(b.position(), b.size(), b.scale_factor()),
            ))
        })
        .or_else(|| window.current_monitor())
        .or_else(|| window.primary_monitor())
        .or_else(|| window.available_monitors().next())
}

fn set_minimum(window: &Window, geometry: Geometry) {
    window.set_min_inner_size(Some(PhysicalSize::new(
        physical_dimension(640.0_f64.min(geometry.width) * geometry.scale),
        physical_dimension(420.0_f64.min(geometry.height) * geometry.scale),
    )));
}

fn border(window: &Window, scale: f64) -> (f64, f64) {
    let inner = window.inner_size();
    let outer = window.outer_size();
    (
        f64::from(outer.width.saturating_sub(inner.width)) / scale,
        f64::from(outer.height.saturating_sub(inner.height)) / scale,
    )
}

fn physical_size(geometry: Geometry) -> PhysicalSize<u32> {
    PhysicalSize::new(
        physical_dimension(geometry.width * geometry.scale),
        physical_dimension(geometry.height * geometry.scale),
    )
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "screen dimensions are rounded and saturate to the physical size range"
)]
fn physical_dimension(value: f64) -> u32 {
    value.round().max(1.0) as u32
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "screen coordinates are rounded and saturate to the physical position range"
)]
fn physical_origin(value: f64) -> i32 {
    value.round() as i32
}

fn cascade(
    mut geometry: Geometry,
    area: Area,
    border: (f64, f64),
    window_index: usize,
) -> Geometry {
    let index = u32::try_from(window_index.min(8)).unwrap_or(8);
    let offset = f64::from(index) * 28.0 * area.scale;
    let max_x = (area.x + (area.width - geometry.width - border.0) * area.scale).max(area.x);
    let max_y = (area.y + (area.height - geometry.height - border.1) * area.scale).max(area.y);
    geometry.x = if geometry.x + offset <= max_x {
        geometry.x + offset
    } else {
        (geometry.x - offset).max(area.x)
    };
    geometry.y = if geometry.y + offset <= max_y {
        geometry.y + offset
    } else {
        (geometry.y - offset).max(area.y)
    };
    geometry
}

/// Restore normal dimensions only when the user did not provide an initial grid;
/// explicit CLI position is retained. Invalid/offscreen values are fitted once.
pub(super) fn startup(
    window: &Window,
    desired: PhysicalSize<u32>,
    path: Option<&Path>,
    saved_window: Option<Geometry>,
    restore_size: bool,
    restore_position: bool,
    window_index: usize,
) -> PhysicalSize<u32> {
    let scale = window.scale_factor();
    let Some(mut geometry) = snapshot(window, scale) else {
        return desired;
    };
    geometry.width = f64::from(desired.width) / scale;
    geometry.height = f64::from(desired.height) / scale;
    // Reopening before a background write completes must restore the latest
    // normal cache, not an older on-disk record. Prepare the worker at startup.
    let saved_window = saved_window.filter(|geometry| geometry.is_valid());
    let legacy = path.and_then(|path| {
        if let Err(error) = store().prepare(path) {
            eprintln!("native window geometry writer unavailable: {error}");
        }
        saved_window
            .is_none()
            .then(|| {
                store()
                    .cached(path)
                    .and_then(|text| parse(&text))
                    .or_else(|| load(path))
            })
            .flatten()
    });
    let stored = saved_window.or(legacy);
    if let Some(saved) = stored {
        if restore_size {
            geometry.width = saved.width;
            geometry.height = saved.height;
        }
        if restore_position {
            geometry.x = saved.x;
            geometry.y = saved.y;
            geometry.scale = saved.scale;
        }
    }
    let Some(monitor) = selected_monitor(window, geometry) else {
        return window.request_inner_size(desired).unwrap_or(desired);
    };
    let frame = border(window, scale);
    let full = bounds(monitor.position(), monitor.size(), monitor.scale_factor());
    // A measured work area detects Dock/menu changes. On unsupported platforms,
    // preserve a known in-bounds normal edge placement instead of guessing it invalid.
    let target = platform_area(&monitor).unwrap_or_else(|| {
        if stored.is_some() && contains(geometry, full, frame) {
            full
        } else {
            area(&monitor)
        }
    });
    let mut geometry = fit(
        geometry,
        target,
        stored.is_none() && restore_size && restore_position,
        frame,
    );
    if saved_window.is_none() && window_index > 0 && restore_position {
        geometry = cascade(geometry, target, frame, window_index);
    }
    // Native backends interpret physical constraints at the current monitor's
    // DPI. Release old constraints and move before applying the target minimum.
    window.set_min_inner_size(None::<PhysicalSize<u32>>);
    let position = PhysicalPosition::new(physical_origin(geometry.x), physical_origin(geometry.y));
    let position_supported = window.outer_position().is_ok();
    if position_supported {
        window.set_outer_position(position);
    }
    set_minimum(window, geometry);
    let requested = physical_size(geometry);
    let size = window.request_inner_size(requested).unwrap_or(requested);
    // AppKit can preserve the bottom edge while changing content size, which
    // changes the top-left origin used by winit. Restore it after sizing.
    #[cfg(target_os = "macos")]
    if position_supported {
        window.set_outer_position(position);
    }
    size
}

/// Keep the normal logical dimensions through DPI changes, fitting only if the
/// new monitor cannot contain them. Fullscreen/maximized modes remain explicit.
pub(super) fn scale_changed(
    window: &Window,
    previous_scale: f64,
    scale: f64,
    fullscreen_requested: bool,
    maximized_requested: bool,
    writer: &mut InnerSizeWriter,
) {
    let Some(monitor) = window.current_monitor() else {
        return;
    };
    let usable = platform_area(&monitor)
        .unwrap_or_else(|| usable_area(monitor.position(), monitor.size(), scale));
    // Physical minimum constraints must track DPI even in an immersive mode.
    if !normal(window, fullscreen_requested, maximized_requested) {
        set_minimum(
            window,
            Geometry {
                x: usable.x,
                y: usable.y,
                width: usable.width,
                height: usable.height,
                scale,
            },
        );
        return;
    }
    let Some(geometry) = snapshot(window, previous_scale) else {
        return;
    };
    let frame = border(window, previous_scale);
    let full = bounds(monitor.position(), monitor.size(), scale);
    let target = platform_area(&monitor).unwrap_or_else(|| {
        if contains(geometry, full, frame) {
            full
        } else {
            usable
        }
    });
    let geometry = fit(geometry, target, false, frame);
    set_minimum(window, geometry);
    if window.outer_position().is_ok() {
        window.set_outer_position(PhysicalPosition::new(
            physical_origin(geometry.x),
            physical_origin(geometry.y),
        ));
    }
    let _ = writer.request_inner_size(physical_size(geometry));
}

pub(super) fn capture_normal(
    window: &Window,
    fullscreen_requested: bool,
    maximized_requested: bool,
) -> Option<Geometry> {
    normal(window, fullscreen_requested, maximized_requested)
        .then(|| snapshot(window, window.scale_factor()))
        .flatten()
}

pub(super) fn save(path: &Path, geometry: Geometry) {
    save_snapshot(store(), path, true, Some(geometry));
}

fn save_snapshot(store: &GeometryStore, path: &Path, is_normal: bool, geometry: Option<Geometry>) {
    if is_normal && let Some(geometry) = geometry {
        // Only the worker creates directories, writes, syncs and renames.
        let _ = store.publish(path, record(geometry));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immersive_states_do_not_replace_normal_geometry() {
        assert!(normal_window_state([false, false, false, false, false]));
        assert!(!normal_window_state([true, false, false, false, false]));
        assert!(!normal_window_state([false, true, false, false, false]));
        assert!(!normal_window_state([false, false, true, false, false]));
        assert!(!normal_window_state([false, false, false, true, false]));
        assert!(!normal_window_state([false, false, false, false, true]));
    }

    #[test]
    fn detects_window_filling_scaled_work_area_without_changing_its_style() {
        let area = Area {
            x: -2400.0,
            y: 48.0,
            width: 1200.0,
            height: 760.0,
            scale: 2.0,
        };
        assert!(fills_work_area(
            PhysicalPosition::new(-2400, 48),
            PhysicalSize::new(2400, 1520),
            area,
        ));
        assert!(!fills_work_area(
            PhysicalPosition::new(-2300, 148),
            PhysicalSize::new(1600, 1000),
            area,
        ));
    }

    #[test]
    fn additional_window_cascades_without_leaving_the_work_area() {
        let area = screen();
        let first = fit(geometry(), area, false, (0.0, 0.0));
        let next = cascade(first, area, (0.0, 0.0), 1);
        assert_ne!((next.x, next.y), (first.x, first.y));
        assert!(contains(next, area, (0.0, 0.0)));

        let edge = fit(
            Geometry {
                x: f64::MAX,
                y: f64::MAX,
                ..first
            },
            area,
            false,
            (0.0, 0.0),
        );
        let next = cascade(edge, area, (0.0, 0.0), 1);
        assert_ne!((next.x, next.y), (edge.x, edge.y));
        assert!(contains(next, area, (0.0, 0.0)));
    }

    fn screen() -> Area {
        usable_area(
            PhysicalPosition::new(-2880, 0),
            PhysicalSize::new(2880, 1800),
            2.0,
        )
    }
    fn geometry() -> Geometry {
        Geometry {
            x: -2600.0,
            y: 100.0,
            width: 828.0,
            height: 545.0,
            scale: 2.0,
        }
    }
    #[test]
    fn existing_80_by_24_default_is_retained() {
        let g = fit(geometry(), screen(), true, (0.0, 0.0));
        assert_eq!((g.width, g.height), (828.0, 545.0));
    }
    #[test]
    fn valid_saved_large_window_and_edge_position_survive() {
        let a = screen();
        let g = Geometry {
            x: a.x,
            y: a.y,
            width: a.width,
            height: a.height,
            scale: a.scale,
        };
        assert_eq!(fit(g, a, false, (0.0, 0.0)), g);
    }
    #[test]
    fn small_screen_keeps_controls_accessible_without_overflow() {
        let a = usable_area(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(800, 600),
            1.0,
        );
        let g = fit(geometry(), a, true, (0.0, 24.0));
        assert!(g.width <= 752.0 && g.height <= 448.0);
        assert!(g.width >= 640.0);
        assert!(g.y + g.height + 24.0 <= a.y + a.height);
    }
    #[test]
    fn removed_monitor_is_recovered_and_negative_origin_is_supported() {
        let a = screen();
        let g = fit(
            Geometry {
                x: 8000.0,
                y: -4000.0,
                width: 1800.0,
                height: 1000.0,
                scale: 1.0,
            },
            a,
            false,
            (0.0, 24.0),
        );
        assert!(g.x >= a.x && g.y >= a.y);
        assert!(g.x + (g.width * 2.0) <= a.x + a.width * 2.0);
    }
    #[test]
    fn largest_physical_overlap_selects_target_monitor() {
        let a = screen();
        let b = usable_area(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(1920, 1080),
            1.0,
        );
        assert!(overlap(geometry(), a) > overlap(geometry(), b));
    }
    #[test]
    fn logical_size_is_preserved_across_dpi() {
        let g = fit(
            geometry(),
            usable_area(
                PhysicalPosition::new(0, 0),
                PhysicalSize::new(1920, 1080),
                1.0,
            ),
            false,
            (0.0, 0.0),
        );
        assert_eq!(physical_size(g), PhysicalSize::new(828, 545));
        assert_eq!(physical_size(geometry()), PhysicalSize::new(1656, 1090));
    }
    #[test]
    fn saved_screen_edge_does_not_receive_first_launch_margins() {
        let full = bounds(
            PhysicalPosition::new(-2880, 0),
            PhysicalSize::new(2880, 1800),
            2.0,
        );
        let g = Geometry {
            x: full.x,
            y: full.y,
            width: 1000.0,
            height: 700.0,
            scale: 2.0,
        };
        assert!(contains(g, full, (0.0, 24.0)));
        assert_eq!(fit(g, full, false, (0.0, 24.0)), g);
    }
    #[test]
    fn mac_bottom_origin_insets_map_to_target_physical_origin() {
        let a = visible_area(
            PhysicalPosition::new(-2880, -1800),
            PhysicalSize::new(2880, 1800),
            2.0,
            Rect {
                x: -1440.0,
                y: 900.0,
                width: 1440.0,
                height: 900.0,
            },
            Rect {
                x: -1344.0,
                y: 996.0,
                width: 1344.0,
                height: 780.0,
            },
        )
        .unwrap();
        assert_eq!(
            (a.x, a.y, a.width, a.height),
            (-2688.0, -1752.0, 1344.0, 780.0)
        );
    }
    #[test]
    fn mac_dock_height_and_side_are_measured_instead_of_fixed() {
        let frame = Rect {
            x: 0.0,
            y: 0.0,
            width: 1440.0,
            height: 900.0,
        };
        let low = visible_area(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(1440, 900),
            1.0,
            frame,
            Rect {
                x: 0.0,
                y: 72.0,
                width: 1440.0,
                height: 804.0,
            },
        )
        .unwrap();
        let high = visible_area(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(1440, 900),
            1.0,
            frame,
            Rect {
                x: 0.0,
                y: 180.0,
                width: 1440.0,
                height: 696.0,
            },
        )
        .unwrap();
        assert_eq!((low.y, high.y), (24.0, 24.0));
        assert!((low.height - high.height - 108.0).abs() < f64::EPSILON);
        let right = visible_area(
            PhysicalPosition::new(2880, 0),
            PhysicalSize::new(1920, 1080),
            1.0,
            Rect {
                x: 1440.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            },
            Rect {
                x: 1440.0,
                y: 0.0,
                width: 1800.0,
                height: 1056.0,
            },
        )
        .unwrap();
        assert_eq!((right.x, right.y, right.width), (2880.0, 24.0, 1800.0));
    }
    #[test]
    fn saved_work_area_edge_is_preserved_and_dock_change_recovers_geometry() {
        let frame = Rect {
            x: 0.0,
            y: 0.0,
            width: 1440.0,
            height: 900.0,
        };
        let a = visible_area(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(2880, 1800),
            2.0,
            frame,
            Rect {
                x: 0.0,
                y: 96.0,
                width: 1440.0,
                height: 780.0,
            },
        )
        .unwrap();
        let g = Geometry {
            x: a.x,
            y: a.y,
            width: 1000.0,
            height: 700.0,
            scale: 2.0,
        };
        assert_eq!(fit(g, a, false, (0.0, 24.0)), g);
        let b = visible_area(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(2880, 1800),
            2.0,
            frame,
            Rect {
                x: 0.0,
                y: 180.0,
                width: 1440.0,
                height: 696.0,
            },
        )
        .unwrap();
        assert!(fit(g, b, false, (0.0, 24.0)).height < g.height);
    }
    #[test]
    fn win32_work_rect_stays_physical_and_taskbar_size_is_variable() {
        let a = physical_work_area(-2880, 48, 2880, 1704, 2.0);
        assert_eq!(
            (a.x, a.y, a.width, a.height),
            (-2880.0, 48.0, 1440.0, 852.0)
        );
        let b = physical_work_area(-2880, 180, 2880, 1572, 2.0);
        assert!((a.height - b.height - 66.0).abs() < f64::EPSILON);
        let g = Geometry {
            x: a.x,
            y: a.y,
            width: 1000.0,
            height: 700.0,
            scale: 2.0,
        };
        assert_eq!(fit(g, a, false, (0.0, 24.0)), g);
    }
    #[test]
    fn macbook_air_and_large_native_work_area_matrix() {
        for (width, height) in [
            (1024.0, 640.0),
            (1280.0, 720.0),
            (1280.0, 800.0),
            (1440.0, 800.0),
            (1470.0, 833.0),
            (1920.0, 1040.0),
            (2560.0, 1400.0),
        ] {
            for scale in [1.0, 2.0] {
                let area = Area {
                    x: -width * scale,
                    y: 32.0 * scale,
                    width,
                    height,
                    scale,
                };
                let oversized = Geometry {
                    x: 9000.0,
                    y: -9000.0,
                    width: 3000.0,
                    height: 2000.0,
                    scale,
                };
                for first in [true, false] {
                    let fitted = fit(oversized, area, first, (0.0, 24.0));
                    assert!(contains(fitted, area, (0.0, 24.0)));
                    assert!(f64::from(physical_size(fitted).width) <= (width * scale).round());
                    assert!(f64::from(physical_size(fitted).height) <= (height * scale).round());
                }
                let saved = Geometry {
                    x: area.x + 20.0 * scale,
                    y: area.y + 20.0 * scale,
                    width: 640.0,
                    height: 400.0,
                    scale,
                };
                assert_eq!(fit(saved, area, false, (0.0, 24.0)), saved);
            }
        }
    }
    #[test]
    fn corrupt_storage_is_ignored() {
        for text in [
            "",
            "0 0 NaN 525 2",
            "0 0 800 525 0",
            "0 0 20 20 1",
            "0 0 800 525 1 extra",
        ] {
            assert!(parse(text).is_none());
        }
    }
    #[test]
    fn synthetic_storage_round_trip_and_atomic_replacement() {
        let dir =
            std::env::temp_dir().join(format!("rterm-native-window-test-{}", std::process::id()));
        let path = dir.join("geometry.txt");
        write(&path, geometry()).unwrap();
        assert_eq!(load(&path), Some(geometry()));
        let updated = Geometry {
            width: 1000.0,
            ..geometry()
        };
        write(&path, updated).unwrap();
        assert_eq!(load(&path), Some(updated));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn close_hide_and_immersive_snapshots_keep_final_normal_cache() {
        let dir = std::env::temp_dir().join(format!("rterm-normal-cache-{}", std::process::id()));
        let path = dir.join("geometry.txt");
        let store = GeometryStore::default();
        save_snapshot(&store, &path, true, Some(geometry()));
        let last_normal = Geometry {
            width: 1100.0,
            ..geometry()
        };
        save_snapshot(&store, &path, true, Some(last_normal));
        // Minimize/fullscreen/maximize and unavailable zero-size snapshots
        // must not replace the latest known normal frame before close/exit.
        save_snapshot(
            &store,
            &path,
            false,
            Some(Geometry {
                width: 2400.0,
                ..geometry()
            }),
        );
        save_snapshot(&store, &path, true, None);
        store.flush_soon(&path);
        assert_eq!(
            store.cached(&path).and_then(|text| parse(&text)),
            Some(last_normal)
        );
        store.shutdown().unwrap();
        assert_eq!(load(&path), Some(last_normal));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exit_guard_drains_latest_record_on_event_loop_error_return() {
        fn simulate_error(path: &Path) -> Result<(), &'static str> {
            let _guard = FlushOnExit;
            save_snapshot(store(), path, true, Some(geometry()));
            Err("synthetic event-loop failure; no GUI created")
        }
        let dir = std::env::temp_dir().join(format!("rterm-error-exit-{}", std::process::id()));
        let path = dir.join("geometry.txt");
        let result = simulate_error(&path);
        assert!(result.is_err());
        assert_eq!(load(&path), Some(geometry()));
        assert!(store().cached(&path).is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
