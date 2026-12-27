const NATIVE_WINDOW_SESSION_VERSION: u8 = 1;
const MAX_NATIVE_WINDOW_SESSION_BYTES: u64 = 1024 * 1024;

#[derive(serde::Deserialize, serde::Serialize)]
struct NativeWindowSession {
    version: u8,
    #[cfg(windows)]
    #[serde(default)]
    windows_frame_v2: bool,
    windows: Vec<SavedNativeWindow>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct SavedNativeWindow {
    layout: rterm_core::app_shell::layout::WindowLayout,
    geometry: Option<native_window_geometry::Geometry>,
    #[serde(default)]
    focused: bool,
}

impl NativeWindowSession {
    fn load(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        if file.metadata().ok()?.len() > MAX_NATIVE_WINDOW_SESSION_BYTES {
            return None;
        }
        let session: Self = serde_json::from_reader(std::io::BufReader::new(file)).ok()?;
        (session.version == NATIVE_WINDOW_SESSION_VERSION).then_some(session)
    }
}

impl NativeWindowManager {
    fn with_window_session(mut self, options: &WindowOptions) -> Self {
        // An explicit launch (command, directory, profile or window overrides)
        // remains a new terminal for that invocation.
        if cfg!(feature = "functional-test-observer")
            || !pty_command_matches_default_shell(&options.command)
            || options.command.cwd().is_some()
            || options.command.env_value(PROFILE_NAME_ENV).is_some()
            || options.workspace.is_some()
            || options.window_class.is_some()
            || options.position.is_some()
            || options.log.is_some()
            || options.metrics
            || options.metrics_json
        {
            return self;
        }
        let Some(app) = self.startup_app.as_mut() else {
            return self;
        };
        let Some(path) = app
            .native_window_geometry_path()
            .map(|path| path.with_file_name("native-window-session.json"))
        else {
            return self;
        };
        let session = NativeWindowSession::load(&path);
        #[cfg(windows)]
        let upgrade_frame = session.as_ref().is_none_or(|s|!s.windows_frame_v2)
            && app.wants_windows_frame() && app.restore_native_window_size();
        #[cfg(windows)]
        if upgrade_frame && session.as_ref().is_none_or(|s|s.windows.is_empty()) {
            // Last-window close can leave only the older geometry file.
            app.startup.normal_geometry.set(app.native_window_geometry_path().as_deref()
                .and_then(native_window_geometry::load)
                .map(native_window_geometry::Geometry::upgrade_legacy_default));
        }
        self.session_path = Some(path);
        if let Some(session) = session {
            let default_launch = app.app_shell.active_pane().launch().clone();
            let mut windows = session.windows.into_iter().filter_map(|window| {
                let shell = AppShell::from_window_layout(window.layout, default_launch.clone())?;
                let geometry = window.geometry;
                #[cfg(windows)]
                let geometry = if upgrade_frame {
                    geometry.map(native_window_geometry::Geometry::upgrade_legacy_default)
                } else {
                    geometry
                };
                Some((shell, geometry, window.focused))
            });
            if let Some((shell, geometry, focused)) = windows.next() {
                app.install_window_layout(shell, geometry);
                if focused {
                    self.restored_window_focus = Some(app.app_window_id);
                }
                for (index, (shell, geometry, focused)) in windows.enumerate() {
                    let mut window = NativeWindowApp::new_with_command_and_osc52_policy(
                        None,
                        app.osc52_policy,
                        app.startup_command.clone(),
                    );
                    window.app_window_id = rterm_core::WindowId::new(index as u64 + 2);
                    window.event_proxy.clone_from(&app.event_proxy);
                    window
                        .reload_request_sender
                        .clone_from(&app.reload_request_sender);
                    window.closed_tab_history = Arc::clone(&app.closed_tab_history);
                    window.inherit_effective_config_from(app);
                    window.install_window_layout(shell, geometry);
                    if focused {
                        self.restored_window_focus
                            .get_or_insert(window.app_window_id);
                    }
                    self.pending_apps.push(window);
                }
            }
        }
        self.last_focused_window = self.restored_window_focus;
        self
    }

    fn record_window_session_focus(&mut self, id: rterm_core::WindowId) {
        if self.session_path.is_some() && self.last_focused_window != Some(id) {
            self.last_focused_window = Some(id);
            self.schedule_window_session_save();
        }
    }

    fn record_settled_window_session_focus(&mut self) {
        if self.session_path.is_some()
            && let Some(app) = self.focus.focused.and_then(|id| self.windows.get(&id))
            && self.last_focused_window != Some(app.app_window_id)
            && app
                .window
                .as_ref()
                .is_some_and(|window| window.has_focus() && window.is_visible() != Some(false))
        {
            self.record_window_session_focus(app.app_window_id);
        }
    }

    fn schedule_window_session_save(&mut self) {
        if self.session_path.is_some() {
            self.session_save_after
                .get_or_insert_with(|| Instant::now() + Duration::from_millis(250));
        }
    }

    fn poll_window_session_save(&mut self, now: Instant) -> Option<Instant> {
        let deadline = self.session_save_after?;
        if now < deadline {
            return Some(deadline);
        }
        self.session_save_after = None;
        self.save_window_session(None);
        None
    }

    fn finish_window_session(&self) {
        if let Some(path) = &self.session_path {
            if !self.windows.is_empty() {
                self.save_window_session(None);
            }
            // AppKit can terminate the process after `exiting` without returning
            // through the event loop's Rust scope. The writer owns the disk I/O.
            if let Err(error) =
                native_window_geometry::flush_until(path, Instant::now() + Duration::from_secs(1))
            {
                eprintln!("Unable to flush native window session: {error}");
            }
        }
    }

    fn save_window_session(&self, quitting_window: Option<&NativeWindowApp>) {
        let Some(path) = &self.session_path else {
            return;
        };
        let mut windows = self
            .windows
            .values()
            .chain(self.startup_app.iter())
            .chain(self.pending_apps.iter())
            .map(Box::as_ref)
            .chain(quitting_window)
            .collect::<Vec<_>>();
        windows.sort_unstable_by_key(|app| app.app_window_id.get());
        let session = NativeWindowSession {
            version: NATIVE_WINDOW_SESSION_VERSION,
            #[cfg(windows)]
            windows_frame_v2: true,
            windows: windows
                .into_iter()
                .map(|app| SavedNativeWindow {
                    layout: app.app_shell.capture_window_layout(),
                    focused: self.last_focused_window == Some(app.app_window_id),
                    geometry: app
                        .capture_native_window_geometry()
                        .or(app.startup.normal_geometry.get()),
                })
                .collect(),
        };
        let result = serde_json::to_string(&session)
            .map_err(io::Error::other)
            .and_then(|contents| {
                if contents.len() as u64 > MAX_NATIVE_WINDOW_SESSION_BYTES {
                    return Err(io::Error::other(
                        "native window session exceeds the size limit",
                    ));
                }
                native_window_geometry::publish(path, contents)
            });
        match result {
            Ok(()) => native_window_geometry::flush_soon(path),
            Err(error) => eprintln!("Unable to save native window session: {error}"),
        }
    }
}

#[cfg(test)]
mod native_window_session_tests {
    use super::*;

    #[test]
    fn native_window_session_uses_the_active_pane_and_ignores_teardown_focus() {
        let home = rterm_test_support::TempHome::new().unwrap();
        let path = home.path().join("native-window-session.json");
        let mut primary = NativeWindowApp::new(None);
        let primary_id = primary.app_window_id;
        let first_pane = primary.app_shell.active_pane_id();
        primary
            .app_shell
            .apply_action(AppAction::SplitPane {
                pane: first_pane,
                direction: SplitDirection::Right,
                launch: None,
            })
            .unwrap();
        assert_ne!(primary.app_shell.active_pane_id(), first_pane);

        let mut other = Box::new(NativeWindowApp::new(None));
        other.app_window_id = rterm_core::WindowId::new(primary_id.get() + 1);
        let other_window = winit::window::WindowId::dummy();
        let mut manager = NativeWindowManager::new_for_test(primary);
        manager.session_path = Some(path.clone());
        manager.windows.insert(other_window, other);
        manager.record_window_session_focus(primary_id);

        // AppKit can focus the second window as it closes the first, then
        // proceed directly to exiting without another normal event-loop turn.
        manager
            .handle_window_platform_event(other_window, &rterm_native::PlatformEvent::Focused(true))
            .unwrap();
        assert_eq!(manager.focus.focused(), Some(other_window));
        manager.finish_window_session();

        let saved = NativeWindowSession::load(&path).unwrap();
        assert_eq!(saved.windows.len(), 2);
        assert!(saved.windows[0].focused);
        assert!(!saved.windows[1].focused);
        let restored = AppShell::from_window_layout(
            saved.windows.into_iter().next().unwrap().layout,
            PaneLaunch::local("fresh-shell"),
        )
        .unwrap();
        let panes = restored.active_tab().panes();
        assert_eq!(panes.len(), 2);
        assert_eq!(restored.active_pane_id(), panes[1].id());
        assert_eq!(restored.active_pane().launch().program(), "fresh-shell");
    }

    #[test]
    fn native_window_session_defaults_focus_for_existing_version_one_data() {
        let window: SavedNativeWindow = serde_json::from_str(
            r#"{"layout":{"workspaces":[],"active_workspace":0},"geometry":null}"#,
        )
        .unwrap();
        assert!(!window.focused);
    }
}

impl NativeWindowApp {
    fn install_window_layout(
        &mut self,
        shell: AppShell,
        geometry: Option<native_window_geometry::Geometry>,
    ) {
        self.app_shell = shell;
        self.startup.restored_layout = true;
        self.startup.normal_geometry.set(geometry);
        let active = self.app_shell.active_pane_id();
        for pane in self
            .app_shell
            .pane_ids()
            .into_iter()
            .filter(|pane| *pane != active)
        {
            let runtime = self.new_inactive_pane_runtime();
            self.pane_runtimes.insert(pane, runtime);
        }
        self.apply_window_title();
    }

    fn spawn_restored_inactive_panes(&mut self) {
        let panes = self.pane_runtimes.keys().copied().collect::<Vec<_>>();
        for pane in panes {
            match self.spawn_pane_runtime_for_pane(pane) {
                Ok(runtime) => {
                    self.pane_runtimes.insert(pane, runtime);
                }
                Err(error) => {
                    self.pane_runtimes.remove(&pane);
                    eprintln!("Unable to start restored pane: {error}");
                }
            }
        }
    }
}
