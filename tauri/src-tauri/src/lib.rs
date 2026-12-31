use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

#[cfg(feature = "functional-test-observer")]
use std::{collections::BTreeMap, env, io, path::Path, thread, time::Duration};

#[cfg(feature = "functional-test-observer")]
use rterm_functional_tests::{
    ObserverServer, ObserverSnapshotV1, ObserverState, ObserverToken, RuntimeObservationV1,
    TerminalObservationV1, WindowObservationV1,
};
use rterm_web::{WebServer, WebServerConfig};
#[cfg(not(debug_assertions))]
use tauri::path::BaseDirectory;
use tauri::webview::PageLoadEvent;
use tauri::{Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::sync::oneshot;

#[cfg(not(feature = "functional-test-observer"))]
mod window_geometry;
mod window_layout;

use window_layout::WindowLayout;

struct BackendState {
    shutdown: Mutex<Option<oneshot::Sender<()>>>,
    origin: Url,
    backend_ready: AtomicBool,
    next_window_id: AtomicU64,
}

// The Web server enforces this limit across all windows. Each window also
// limits the number of panes it can create.
const DESKTOP_MAX_SESSIONS: usize = 64;

#[cfg(windows)]
fn windows_initial_size(scale: f64) -> tauri::PhysicalSize<u32> {
    // xterm rounds font metrics to physical cells before fitting. Rounding
    // the entire client area instead loses a row at 125% and 150% scale.
    let px = |dip: f64| (dip * scale).round() as u32;
    let width = (9.375 * scale).floor() as u32; // Cascadia Mono at 16 CSS px
    let height = (19.0 * scale).ceil() as u32;
    tauri::PhysicalSize::new(width * 120 + px(33.), height * 30 + px(56.))
}

#[cfg(windows)]
fn fit_initial_windows_grid(window: &WebviewWindow) {
    if let (Ok(scale), Ok(Some(monitor))) = (window.scale_factor(), window.current_monitor()) {
        let available = monitor.work_area().size;
        let mut desired = windows_initial_size(scale);
        desired.width = desired.width.min(available.width);
        desired.height = desired.height.min(available.height);
        if window.inner_size().ok() != Some(desired) {
            let _ = window.set_size(desired);
        }
    }
}

#[derive(serde::Serialize)]
struct TerminalWindow {
    label: String,
    title: String,
}

fn is_terminal_window_label(label: &str) -> bool {
    terminal_window_number(label).is_some()
}

fn terminal_window_number(label: &str) -> Option<u64> {
    if label == "main" {
        return Some(1);
    }
    let suffix = label.strip_prefix("terminal-")?;
    if suffix.starts_with('0') || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    suffix.parse().ok().filter(|number| *number > 1)
}

fn terminal_window_label(number: u64) -> String {
    if number == 1 {
        "main".to_owned()
    } else {
        format!("terminal-{number}")
    }
}

fn same_origin(left: &Url, right: &Url) -> bool {
    left.origin() == right.origin()
}

fn authorize_window(window: &WebviewWindow, state: &BackendState) -> Result<(), String> {
    let url = window.url().map_err(|error| error.to_string())?;
    if is_terminal_window_label(window.label()) && same_origin(&url, &state.origin) {
        Ok(())
    } else {
        Err("window management is only available to the R-Term desktop UI".to_owned())
    }
}

async fn wait_for_terminal_backend(
    app: &tauri::AppHandle,
    state: &BackendState,
) -> Result<(), String> {
    // A native menu action can arrive before the one-time bootstrap redirect
    // has installed the shared WebView cookie.
    for _ in 0..50 {
        if state.backend_ready.load(Ordering::Acquire) || app.webview_windows().is_empty() {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    Err("the terminal backend is still starting".to_owned())
}

async fn open_terminal_window(app: &tauri::AppHandle) -> Result<String, String> {
    let state = app.state::<BackendState>();
    wait_for_terminal_backend(app, &state).await?;
    let number = state.next_window_id.fetch_add(1, Ordering::Relaxed);
    build_terminal_window(app, number, &state.origin, false)
}

fn build_terminal_window(
    app: &tauri::AppHandle,
    number: u64,
    origin: &Url,
    restoring: bool,
) -> Result<String, String> {
    let label = terminal_window_label(number);
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .cloned()
        .ok_or_else(|| "main Tauri window configuration is missing".to_owned())?;
    config.label.clone_from(&label);
    config.title = format!("R-Term — Window {number}");
    config.url = WebviewUrl::External(origin.clone());
    if restoring {
        config.visible = false;
        config.focus = false;
    }
    #[cfg(not(feature = "functional-test-observer"))]
    let geometry = app.try_state::<window_geometry::GeometryManager>();
    #[cfg(not(feature = "functional-test-observer"))]
    let source = if restoring {
        None
    } else {
        app.webview_windows()
            .into_values()
            .find(|window| window.is_focused().unwrap_or(false))
    };
    #[cfg(not(feature = "functional-test-observer"))]
    if let Some(geometry) = &geometry {
        geometry.register_window(number);
    }
    let window = match WebviewWindowBuilder::from_config(app, &config)
        .and_then(WebviewWindowBuilder::build)
    {
        Ok(window) => window,
        Err(error) => {
            #[cfg(not(feature = "functional-test-observer"))]
            if !restoring && let Some(geometry) = &geometry {
                geometry.discard_window(number);
            }
            return Err(error.to_string());
        }
    };
    #[cfg(windows)]
    fit_initial_windows_grid(&window);
    #[cfg(not(feature = "functional-test-observer"))]
    if let Some(source) = source {
        window_geometry::cascade(&window, &source);
        if let Some(geometry) = &geometry {
            geometry.placement_finished(number);
        }
    } else if let Some(geometry) = &geometry {
        geometry.restore(&window, !restoring && app.webview_windows().len() == 1);
    }
    if restoring {
        window.show().map_err(|error| error.to_string())?;
    }
    Ok(label)
}

#[cfg(not(feature = "functional-test-observer"))]
async fn restore_terminal_windows(app: tauri::AppHandle, numbers: Vec<u64>, focused: Option<u64>) {
    let state = app.state::<BackendState>();
    if let Err(error) = wait_for_terminal_backend(&app, &state).await {
        eprintln!("Unable to restore terminal windows: {error}");
        return;
    }
    let mut last_opened = 1;
    for number in numbers.into_iter().skip(1) {
        if let Err(error) = build_terminal_window(&app, number, &state.origin, true) {
            eprintln!("Unable to restore terminal window {number}: {error}");
        } else {
            last_opened = number;
        }
    }
    let label = terminal_window_label(focused.unwrap_or(last_opened));
    if let Err(error) = focus_window(&app, &label) {
        eprintln!("Unable to focus restored terminal window: {error}");
    }
}

fn focus_window(app: &tauri::AppHandle, label: &str) -> Result<(), String> {
    if !is_terminal_window_label(label) {
        return Err("unknown terminal window".to_owned());
    }
    let window = app
        .get_webview_window(label)
        .ok_or_else(|| "terminal window is no longer open".to_owned())?;
    window.show().map_err(|error| error.to_string())?;
    window.unminimize().map_err(|error| error.to_string())?;
    window.set_focus().map_err(|error| error.to_string())
}

#[tauri::command]
async fn create_terminal_window(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<String, String> {
    authorize_window(&window, &app.state::<BackendState>())?;
    open_terminal_window(&app).await
}

#[tauri::command]
async fn list_terminal_windows(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<Vec<TerminalWindow>, String> {
    authorize_window(&window, &app.state::<BackendState>())?;
    let mut windows = app
        .webview_windows()
        .into_iter()
        .filter(|(label, _)| is_terminal_window_label(label))
        .map(|(label, window)| TerminalWindow {
            label,
            title: window.title().unwrap_or_else(|_| "R-Term".to_owned()),
        })
        .collect::<Vec<_>>();
    windows.sort_by_key(|window| terminal_window_number(&window.label));
    Ok(windows)
}

#[tauri::command]
async fn focus_terminal_window(
    app: tauri::AppHandle,
    window: WebviewWindow,
    label: String,
) -> Result<(), String> {
    authorize_window(&window, &app.state::<BackendState>())?;
    focus_window(&app, &label)
}

#[tauri::command]
fn load_terminal_layout(window: WebviewWindow) -> Result<Option<WindowLayout>, String> {
    authorize_window(&window, &window.state::<BackendState>())?;
    #[cfg(not(feature = "functional-test-observer"))]
    if let Some(geometry) = window.try_state::<window_geometry::GeometryManager>() {
        return Ok(
            terminal_window_number(window.label()).and_then(|number| geometry.layout(number))
        );
    }
    Ok(None)
}

#[tauri::command]
fn save_terminal_layout(window: WebviewWindow, layout: WindowLayout) -> Result<(), String> {
    authorize_window(&window, &window.state::<BackendState>())?;
    if !layout.is_valid() {
        return Err("invalid terminal window layout".to_owned());
    }
    #[cfg(not(feature = "functional-test-observer"))]
    if let Some(geometry) = window.try_state::<window_geometry::GeometryManager>()
        && let Some(number) = terminal_window_number(window.label())
    {
        return geometry.set_layout(number, layout);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn desktop_menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, Submenu, WINDOW_SUBMENU_ID};

    let menu = Menu::default(app)?;
    let file = Submenu::with_items(
        app,
        "File",
        true,
        &[
            &MenuItem::with_id(
                app,
                "new-terminal-window",
                "New Window",
                true,
                Some("Cmd+N"),
            )?,
            &MenuItem::with_id(
                app,
                "close-terminal-window",
                "Close Window",
                true,
                Some("Cmd+Shift+W"),
            )?,
        ],
    )?;
    // The default File and Window menus both contain a Cmd+W close action.
    // Cmd+W belongs to the active terminal tab in the desktop UI.
    if let Some(item) = menu.items()?.first()
        && let Some(app_menu) = item.as_submenu()
    {
        let count = app_menu.items()?.len();
        if count > 0 {
            app_menu.remove_at(count - 1)?;
        }
        app_menu.append(&MenuItem::with_id(
            app,
            "quit-terminal",
            "Quit R-Term",
            true,
            Some("Cmd+Q"),
        )?)?;
    }
    menu.remove_at(1)?;
    menu.insert(&file, 1)?;
    if let Some(item) = menu.get(WINDOW_SUBMENU_ID)
        && let Some(window_menu) = item.as_submenu()
    {
        let count = window_menu.items()?.len();
        if count >= 2 {
            window_menu.remove_at(count - 1)?;
            window_menu.remove_at(count - 2)?;
        }
    }
    Ok(menu)
}

#[cfg(feature = "functional-test-observer")]
struct FunctionalObserverState {
    observer: ObserverState,
    publication: Mutex<()>,
    closing: AtomicBool,
}

#[cfg(feature = "functional-test-observer")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct FunctionalWebSnapshot {
    schema: u16,
    terminal_text: String,
    cursor_row: u32,
    cursor_column: u32,
    cols: u32,
    rows: u32,
    window_width: u32,
    window_height: u32,
    connection_state: String,
}

#[cfg(feature = "functional-test-observer")]
#[tauri::command]
fn functional_observer_publish(
    state: tauri::State<'_, FunctionalObserverState>,
    snapshot: FunctionalWebSnapshot,
) -> Result<(), String> {
    if snapshot.schema != 1 {
        return Err(format!(
            "unsupported functional Web snapshot {}",
            snapshot.schema
        ));
    }
    let _publication = state
        .publication
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if state.closing.load(Ordering::Acquire) {
        return Ok(());
    }
    let current = state.observer.snapshot();
    state
        .observer
        .publish(ObserverSnapshotV1 {
            schema: 1,
            revision: current.revision.saturating_add(1),
            config_generation: 0,
            config_diagnostic_present: false,
            terminal: TerminalObservationV1 {
                text: snapshot.terminal_text,
                cursor_row: snapshot.cursor_row,
                cursor_column: snapshot.cursor_column,
                modes: BTreeMap::new(),
            },
            window: WindowObservationV1 {
                width: snapshot.window_width,
                height: snapshot.window_height,
                active_tab_id: Some(1),
                active_pane_id: Some(1),
                overlay: None,
                panes: vec![rterm_functional_tests::PaneObservationV1 {
                    tab_id: 1,
                    pane_id: 1,
                    active: true,
                    row: 0,
                    column: 0,
                    rows: snapshot.rows,
                    columns: snapshot.cols,
                }],
            },
            runtime: RuntimeObservationV1 {
                transport_state: snapshot.connection_state.clone(),
                effects: current.runtime.effects,
                render_digest: None,
                worker_count: u32::from(matches!(
                    snapshot.connection_state.as_str(),
                    "connecting" | "open" | "closing"
                )),
                listener_count: 1,
                child_process_count: u32::from(snapshot.connection_state == "open"),
            },
        })
        .map_err(|error| error.to_string())
}

pub fn run() {
    let builder = tauri::Builder::default().on_page_load(|webview, payload| {
        // WKWebView has no readable URL until navigation has committed.
        if payload.event() == PageLoadEvent::Finished
            && is_terminal_window_label(webview.label())
            && let Some(state) = webview.try_state::<BackendState>()
            && same_origin(payload.url(), &state.origin)
            && payload.url().query().is_none()
        {
            state.backend_ready.store(true, Ordering::Release);
        }
    });
    #[cfg(all(target_os = "macos", feature = "macos-high-refresh"))]
    let builder = builder.plugin(
        tauri::plugin::Builder::<_, ()>::new("macos-high-refresh")
            .on_webview_ready(|webview| {
                if let Err(error) = webview.with_webview(|platform| {
                    unsafe extern "C" {
                        fn rterm_request_display_refresh(view: *mut std::ffi::c_void);
                    }
                    // SAFETY: Tauri supplies a live WKWebView on the UI thread
                    // for this callback. The bridge never retains the pointer.
                    unsafe { rterm_request_display_refresh(platform.inner()) }
                }) {
                    eprintln!("Could not configure the window refresh rate: {error}");
                }
            })
            .build(),
    );
    #[cfg(feature = "functional-test-observer")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        functional_observer_publish,
        create_terminal_window,
        list_terminal_windows,
        focus_terminal_window,
        load_terminal_layout,
        save_terminal_layout
    ]);
    #[cfg(not(feature = "functional-test-observer"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        create_terminal_window,
        list_terminal_windows,
        focus_terminal_window,
        load_terminal_layout,
        save_terminal_layout
    ]);
    #[cfg(target_os = "macos")]
    let builder = builder.menu(desktop_menu).on_menu_event(|app, event| {
        if event.id() == "new-terminal-window" {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = open_terminal_window(&app).await {
                    eprintln!("Unable to open terminal window: {error}");
                }
            });
        } else if event.id() == "close-terminal-window" {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Some(window) = app
                    .webview_windows()
                    .into_values()
                    .find(|window| window.is_focused().unwrap_or(false))
                    && let Err(error) = window.close()
                {
                    eprintln!("Unable to close terminal window: {error}");
                }
            });
        } else if event.id() == "quit-terminal" {
            #[cfg(not(feature = "functional-test-observer"))]
            if let Some(geometry) = app.try_state::<window_geometry::GeometryManager>() {
                geometry.quit();
                return;
            }
            app.exit(0);
        }
    });
    builder
        .setup(|app| {
            #[cfg(feature = "functional-test-observer")]
            if let Some(observer) = functional_observer_from_environment()? {
                app.manage(observer);
            }
            let web_root = web_root(app.handle())?;
            let server = tauri::async_runtime::block_on(WebServer::bind(WebServerConfig {
                listen: "127.0.0.1:0".parse().expect("loopback endpoint is valid"),
                web_root,
                max_sessions: DESKTOP_MAX_SESSIONS,
                allowed_origin: None,
            }))?;
            #[cfg(windows)]
            let server = server.with_windows_desktop();
            let bootstrap_url = server.bootstrap_url();
            let mut origin = bootstrap_url
                .parse::<Url>()
                .map_err(|error| format!("invalid backend URL: {error}"))?;
            origin.set_query(None);
            let (shutdown_tx, shutdown_rx) = oneshot::channel();

            tauri::async_runtime::spawn(async move {
                if let Err(error) = server
                    .run_until(async move {
                        let _ = shutdown_rx.await;
                    })
                    .await
                {
                    eprintln!("R-Term Web backend stopped: {error}");
                }
            });
            app.manage(BackendState {
                shutdown: Mutex::new(Some(shutdown_tx)),
                origin,
                backend_ready: AtomicBool::new(false),
                next_window_id: AtomicU64::new(2),
            });

            let window = app
                .get_webview_window("main")
                .ok_or_else(|| "main Tauri window is missing".to_owned())?;
            #[cfg(windows)]
            fit_initial_windows_grid(&window);
            #[cfg(not(feature = "functional-test-observer"))]
            let mut restored_windows = (Vec::new(), None);
            #[cfg(not(feature = "functional-test-observer"))]
            if let Ok(directory) = app.path().app_config_dir() {
                #[cfg(debug_assertions)]
                let path = std::env::var_os("RTERM_WINDOW_GEOMETRY_PATH")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| directory.join("window-geometry.json"));
                #[cfg(not(debug_assertions))]
                let path = directory.join("window-geometry.json");
                match window_geometry::GeometryManager::start(app.handle().clone(), path) {
                    Ok(geometry) => {
                        restored_windows = geometry.initial_windows();
                        app.state::<BackendState>().next_window_id.store(
                            restored_windows.0.last().copied().unwrap_or(1) + 1,
                            Ordering::Relaxed,
                        );
                        geometry.restore(&window, true);
                        app.manage(geometry);
                    }
                    Err(error) => {
                        eprintln!("Unable to start terminal window session storage: {error}")
                    }
                }
            }
            window.navigate(
                bootstrap_url
                    .parse::<Url>()
                    .map_err(|error| format!("invalid backend URL: {error}"))?,
            )?;
            #[cfg(not(feature = "functional-test-observer"))]
            if restored_windows.0.len() > 1 {
                tauri::async_runtime::spawn(restore_terminal_windows(
                    app.handle().clone(),
                    restored_windows.0,
                    restored_windows.1,
                ));
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building R-Term Tauri application")
        .run(|app_handle, event| {
            #[cfg(target_os = "macos")]
            if let RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } = &event
            {
                let app = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let label = app
                        .webview_windows()
                        .keys()
                        .find(|label| is_terminal_window_label(label))
                        .cloned();
                    let result = match label {
                        Some(label) => focus_window(&app, &label),
                        None => open_terminal_window(&app).await.map(|_| ()),
                    };
                    if let Err(error) = result {
                        eprintln!("Unable to reopen terminal window: {error}");
                    }
                });
                return;
            }
            #[cfg(target_os = "macos")]
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = &event
            {
                #[cfg(feature = "functional-test-observer")]
                let keep_running = app_handle.try_state::<FunctionalObserverState>().is_none();
                #[cfg(not(feature = "functional-test-observer"))]
                let keep_running = true;
                if keep_running {
                    api.prevent_exit();
                    return;
                }
            }
            #[cfg(not(feature = "functional-test-observer"))]
            if let RunEvent::WindowEvent { label, event, .. } = &event
                && let Some(number) = terminal_window_number(label)
                && let Some(geometry) = app_handle.try_state::<window_geometry::GeometryManager>()
            {
                match event {
                    tauri::WindowEvent::Focused(true) => geometry.focused(number),
                    tauri::WindowEvent::Moved(_)
                    | tauri::WindowEvent::Resized(_)
                    | tauri::WindowEvent::ScaleFactorChanged { .. } => {
                        geometry.changed(number);
                    }
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        geometry.close(number);
                        return;
                    }
                    _ => {}
                }
            }
            let defer_main_window_close = if let RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::CloseRequested { api: _api, .. },
                ..
            } = &event
                && is_terminal_window_label(label)
                && app_handle.webview_windows().len() == 1
            {
                #[cfg(feature = "functional-test-observer")]
                let defer_main_window_close =
                    app_handle.try_state::<FunctionalObserverState>().is_some();
                #[cfg(not(feature = "functional-test-observer"))]
                let defer_main_window_close = false;
                if defer_main_window_close {
                    _api.prevent_close();
                }
                defer_main_window_close
            } else {
                false
            };
            if !defer_main_window_close
                && !matches!(event, RunEvent::ExitRequested { .. } | RunEvent::Exit)
            {
                return;
            }
            if let Some(state) = app_handle.try_state::<BackendState>()
                && let Ok(mut shutdown) = state.shutdown.lock()
                && let Some(sender) = shutdown.take()
            {
                let _ = sender.send(());
            }
            #[cfg(feature = "functional-test-observer")]
            let mut final_observation_delivery = None;
            #[cfg(feature = "functional-test-observer")]
            if let Some(state) = app_handle.try_state::<FunctionalObserverState>() {
                let _publication = state
                    .publication
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.closing.store(true, Ordering::Release);
                let mut snapshot = state.observer.snapshot();
                snapshot.revision = snapshot.revision.saturating_add(1);
                snapshot.runtime.transport_state = "closed".to_owned();
                snapshot.runtime.worker_count = 0;
                snapshot.runtime.listener_count = 0;
                snapshot.runtime.child_process_count = 0;
                if state.observer.publish(snapshot.clone()).is_ok() {
                    if defer_main_window_close {
                        final_observation_delivery =
                            Some((state.observer.clone(), snapshot.revision));
                    } else {
                        let _ = state
                            .observer
                            .wait_until_delivered(snapshot.revision, Duration::from_millis(250));
                    }
                }
            }
            if defer_main_window_close {
                #[cfg(feature = "functional-test-observer")]
                if let Some((observer, revision)) = final_observation_delivery {
                    exit_after_final_observation_delivery(app_handle.clone(), observer, revision);
                    return;
                }
                destroy_main_window_or_exit(app_handle.clone());
            }
        });
}

fn destroy_main_window_or_exit(app_handle: tauri::AppHandle) {
    let destroyed = app_handle
        .get_webview_window("main")
        .is_some_and(|window| window.destroy().is_ok());
    if !destroyed {
        app_handle.exit(0);
    }
}

#[cfg(feature = "functional-test-observer")]
fn exit_after_final_observation_delivery(
    app_handle: tauri::AppHandle,
    observer: ObserverState,
    revision: u64,
) {
    let fallback_handle = app_handle.clone();
    let spawn_result = thread::Builder::new()
        .name("rterm-tauri-observer-exit".to_owned())
        .spawn(move || {
            let _ = observer.wait_until_delivered(revision, Duration::from_secs(2));
            thread::sleep(Duration::from_secs(1));
            destroy_main_window_or_exit(app_handle);
        });
    if spawn_result.is_err() {
        destroy_main_window_or_exit(fallback_handle);
    }
}

#[cfg(feature = "functional-test-observer")]
fn functional_observer_from_environment()
-> Result<Option<FunctionalObserverState>, Box<dyn std::error::Error>> {
    let endpoint = env::var_os("RTERM_FUNCTIONAL_OBSERVER_ENDPOINT");
    let token = env::var("RTERM_FUNCTIONAL_OBSERVER_TOKEN").ok();
    let (endpoint, token) = match (endpoint, token) {
        (None, None) => return Ok(None),
        (Some(endpoint), Some(token)) => (endpoint, token),
        (Some(_), None) | (None, Some(_)) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "functional observer endpoint and token must be configured together",
            )
            .into());
        }
    };
    let token = ObserverToken::from_child_process(&token)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let observer = ObserverState::new(ObserverSnapshotV1 {
        schema: 1,
        revision: 0,
        config_generation: 0,
        config_diagnostic_present: false,
        terminal: TerminalObservationV1 {
            text: String::new(),
            cursor_row: 0,
            cursor_column: 0,
            modes: BTreeMap::new(),
        },
        window: WindowObservationV1 {
            width: 0,
            height: 0,
            active_tab_id: None,
            active_pane_id: None,
            overlay: None,
            panes: Vec::new(),
        },
        runtime: RuntimeObservationV1 {
            transport_state: "starting".to_owned(),
            effects: Vec::new(),
            render_digest: None,
            worker_count: 1,
            listener_count: 1,
            child_process_count: 0,
        },
    })?;
    let mut server = ObserverServer::bind(Path::new(&endpoint), token, observer.clone())?;
    thread::Builder::new()
        .name("rterm-tauri-functional-observer".to_owned())
        .spawn(move || {
            if let Err(error) = server.serve_one() {
                eprintln!("Tauri functional observer error: {error}");
            }
        })?;
    Ok(Some(FunctionalObserverState {
        observer,
        publication: Mutex::new(()),
        closing: AtomicBool::new(false),
    }))
}

fn web_root(_app: &tauri::AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    #[cfg(debug_assertions)]
    {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/dist");
        if !root.join("index.html").is_file() {
            return Err(format!(
                "web assets are missing at {}; run `cd web && npm run build` first",
                root.display()
            )
            .into());
        }
        Ok(root)
    }

    #[cfg(not(debug_assertions))]
    {
        Ok(_app.path().resolve("web/dist", BaseDirectory::Resource)?)
    }
}

#[cfg(test)]
mod tests {
    use super::{is_terminal_window_label, same_origin};
    use tauri::Url;

    #[cfg(windows)]
    #[test]
    fn windows_initial_grid_matches_native_at_common_scales() {
        for (dpi, expected) in [
            (1., (1113, 626)),
            (1.25, (1361, 790)),
            (1.5, (1730, 954)),
            (2., (2226, 1252)),
        ] {
            let size = super::windows_initial_size(dpi);
            assert_eq!((size.width, size.height), expected);
        }
    }

    #[test]
    fn window_management_requires_the_backend_origin() {
        let backend = Url::parse("http://127.0.0.1:40000/").unwrap();
        let same_server = Url::parse("http://127.0.0.1:40000/?token=example").unwrap();
        let different_port = Url::parse("http://127.0.0.1:40001/").unwrap();
        let different_host = Url::parse("http://localhost:40000/").unwrap();
        let different_scheme = Url::parse("https://127.0.0.1:40000/").unwrap();
        assert!(same_origin(&backend, &same_server));
        assert!(!same_origin(&backend, &different_port));
        assert!(!same_origin(&backend, &different_host));
        assert!(!same_origin(&backend, &different_scheme));
    }

    #[test]
    fn window_management_accepts_only_terminal_window_labels() {
        assert!(is_terminal_window_label("main"));
        assert!(is_terminal_window_label("terminal-2"));
        assert!(!is_terminal_window_label("terminal-"));
        assert!(!is_terminal_window_label("terminal-other"));
        assert!(!is_terminal_window_label("other"));
    }
}
