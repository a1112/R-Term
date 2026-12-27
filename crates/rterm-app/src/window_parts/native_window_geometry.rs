impl NativeWindowApp {
    fn native_window_geometry_path(&self) -> Option<PathBuf> {
        if self.diagnostic_scale_override_enabled() || self.frame_limit.is_some() {
            return None;
        }
        Some(default_rterm_state_dir()?.join("native-window-geometry.txt"))
    }

    fn save_native_window_geometry(&self) {
        if let Some(path) = self.native_window_geometry_path()
            && let Some(geometry) = self.capture_native_window_geometry()
        {
            self.startup.normal_geometry.set(Some(geometry));
            native_window_geometry::save(&path, geometry);
        }
    }

    fn capture_native_window_geometry(&self) -> Option<native_window_geometry::Geometry> {
        native_window_geometry::capture_normal(
            self.window.as_ref()?,
            self.full_screen,
            self.window_maximized,
        )
    }

    fn flush_native_window_geometry(&self) {
        if let Some(path) = self.native_window_geometry_path() {
            native_window_geometry::flush_soon(&path);
        }
    }

    fn schedule_native_window_geometry_save(&mut self) {
        self.startup.geometry_save_deadline = Some(Instant::now() + Duration::from_millis(150));
    }

    fn poll_native_window_geometry_save(&mut self, now: Instant) -> Option<Instant> {
        let deadline = self.startup.geometry_save_deadline?;
        if now < deadline {
            return Some(deadline);
        }
        self.startup.geometry_save_deadline = None;
        #[cfg(target_os = "macos")]
        self.hide_native_titlebar_buttons();
        self.save_native_window_geometry();
        None
    }

    #[cfg(target_os = "macos")]
    fn hide_native_titlebar_buttons(&self) {
        if !self.has_desktop_workspace() && !self.full_screen
            && self.macos_self_drawn_window_controls()
            && !self.window_decorations.macos_force_square_corners
            && let Some(window) = &self.window
        {
            let _ = rterm_native::macos_window::set_titlebar_buttons_hidden(window.as_ref(), true);
        }
    }

    fn restore_native_window_size(&self) -> bool {
        self.startup.initial_size_override.is_none()
            && self
                .config_overrides
                .initial_cols
                .is_none_or(|columns| columns == 0)
            && self
                .config_overrides
                .initial_rows
                .is_none_or(|rows| rows == 0)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "native window creation keeps platform setup and presentation ownership atomic"
    )]
    fn create_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_index: usize,
    ) -> Result<(), Box<dyn Error>> {
        #[cfg(windows)]
        self.configure_windows_frame(true);
        if let Some(size) = self.startup.initial_size_override {
            self.initial_cols = size.columns;
            self.initial_rows = size.rows;
        }
        self.apply_window_scale_factor(startup_window_scale_factor(
            self.diagnostic_scale_override_enabled(),
            event_loop
                .primary_monitor()
                .map_or(1.0, |monitor| monitor.scale_factor()),
        ));
        let initial_size = self.initial_frame_size();
        #[cfg(target_os = "windows")]
        let chrome_policy = native_window_chrome_policy(self.window_decorations);
        let macos_self_drawn_controls = self.macos_self_drawn_window_controls();
        #[cfg(target_os = "macos")]
        let macos_self_drawn_controls = macos_self_drawn_controls && !self.wants_desktop_workspace();
        let macos_rounded_self_drawn =
            macos_self_drawn_controls && !self.window_decorations.macos_force_square_corners;
        let mut window_attributes = Window::default_attributes()
            .with_title(self.window_title.clone())
            .with_visible(false)
            .with_inner_size(initial_size)
            .with_resizable(self.window_decorations.resize)
            .with_decorations(if macos_self_drawn_controls && !macos_rounded_self_drawn {
                false
            } else {
                self.window_decorations.winit_decorations_enabled()
            });
        #[cfg(target_os = "windows")]
        {
            use winit::{platform::windows::IconExtWindows, window::Icon};
            window_attributes =
                window_attributes.with_undecorated_shadow(chrome_policy.undecorated_shadow);
            if self.windows_frame.enabled {
                window_attributes = window_attributes
                    .with_min_inner_size(winit::dpi::LogicalSize::new(360., 160.));
            }
            let icon = |dip| {
                let size = winbar::px(dip, self.window_dpi);
                Icon::from_resource(101, Some(PhysicalSize::new(size, size))).ok()
                    .or_else(|| Icon::from_rgba(winbar::app_icon(size)?, size, size).ok())
            };
            window_attributes = window_attributes
                .with_window_icon(icon(16))
                .with_taskbar_icon(icon(32));
        }
        #[cfg(target_os = "macos")]
        {
            let chrome_policy = native_macos_window_chrome_policy(self.window_decorations);
            if chrome_policy.unified_titlebar
                && (!macos_self_drawn_controls || macos_rounded_self_drawn)
            {
                window_attributes = window_attributes
                    .with_titlebar_transparent(true)
                    .with_title_hidden(true)
                    .with_fullsize_content_view(true)
                    // The terminal body must remain selectable. Window drag
                    // starts only from non-interactive tab-bar cells below.
                    .with_movable_by_window_background(false);
            }
            if macos_rounded_self_drawn {
                window_attributes = window_attributes.with_titlebar_buttons_hidden(true);
            }
            window_attributes = window_attributes.with_has_shadow(chrome_policy.has_shadow);
        }
        if let Some(position) = self.initial_window_position.as_ref() {
            let primary_monitor_position = event_loop
                .primary_monitor()
                .map(|monitor| monitor.position());
            let monitor_positions = match &position.origin {
                WindowPositionOrigin::Monitor(_) => event_loop
                    .available_monitors()
                    .map(|monitor| NativeMonitorPosition {
                        name: monitor.name(),
                        position: monitor.position(),
                    })
                    .collect::<Vec<_>>(),
                WindowPositionOrigin::Screen
                | WindowPositionOrigin::Main
                | WindowPositionOrigin::Active => Vec::new(),
            };
            let Some(resolved_position) = resolve_initial_window_position(
                position,
                primary_monitor_position,
                primary_monitor_position,
                &monitor_positions,
            ) else {
                let WindowPositionOrigin::Monitor(name) = &position.origin else {
                    unreachable!("only named monitor positions can fail to resolve");
                };
                return Err(format!("monitor not found for --position: {name}").into());
            };
            window_attributes = window_attributes.with_position(resolved_position);
        }
        if let Some(resize_increments) = self.window_resize_increments() {
            window_attributes = window_attributes.with_resize_increments(resize_increments);
        }
        window_attributes =
            window_attributes_with_class(window_attributes, self.initial_window_class.as_deref());

        let window = Arc::new(event_loop.create_window(window_attributes)?);
        // winit keeps IME delivery disabled by default.  Without explicitly
        // enabling it, macOS can show the candidate UI but no Commit/Preedit
        // events reach the terminal input path.
        window.set_ime_allowed(self.use_ime);
        #[cfg(target_os = "windows")]
        if chrome_policy.rounded_corners {
            window.set_corner_preference(CornerPreference::Round);
        }
        self.apply_window_scale_factor(startup_window_scale_factor(
            self.diagnostic_scale_override_enabled(),
            window.scale_factor(),
        ));
        #[cfg(target_os = "macos")]
        if self.wants_desktop_workspace() {
            self.desktop_workspace = rterm_native::macos_workspace::Workspace::install(window.as_ref());
            self.font_size = self.config_overrides.font_size.unwrap_or_else(|| self.default_window_font_size());
            self.line_height = self.config_overrides.line_height.unwrap_or_else(|| self.default_window_line_height());
            self.apply_window_padding_override(self.config_overrides.window_padding);
        }
        let requested_size = self.initial_frame_size();
        #[cfg(target_os = "macos")]
        let requested_size = if self.has_desktop_workspace() {
            if self.restore_native_window_size() && !self.diagnostic_scale_override_enabled() && self.frame_limit.is_none() {
                winit::dpi::LogicalSize::new(1200.0, 760.0).to_physical(window.scale_factor())
            } else {
                self.frame_including_desktop_workspace(requested_size, window.scale_factor(), TAB_BAR_ROWS + self.workspace_chrome_frame_rows())
            }
        } else { requested_size };
        let size = if self.diagnostic_scale_override_enabled() || self.frame_limit.is_some() {
            window
                .request_inner_size(requested_size)
                .unwrap_or(requested_size)
        } else {
            let path = self.native_window_geometry_path();
            native_window_geometry::startup(
                &window,
                requested_size,
                path.as_deref(),
                self.startup.normal_geometry.get(),
                self.restore_native_window_size(),
                self.initial_window_position.is_none(),
                window_index,
            )
        };
        self.acknowledge_cadence_redraw();
        self.window = Some(window);
        #[cfg(windows)]
        self.sync_windows_snap();
        #[cfg(target_os = "macos")]
        self.install_display_refresh();
        #[cfg(target_os = "macos")]
        if self.has_desktop_workspace() {
            self.layout_desktop_workspace(size);
            self.sync_desktop_workspace();
            let config = Arc::clone(&self.config_overrides);
            self.apply_terminal_base_colors(&config);
        }
        self.frame_width = size.width;
        self.frame_height = size.height;
        if self.renderer_mode == RendererMode::Gpu {
            self.presentation_owner = PresentationOwner::GpuInitializing;
            self.metrics.mark_gpu_started();
            let gpu = self.initialize_gpu(event_loop)?;
            self.gpu_owners.active = Some(Box::new(gpu));
            self.presentation_owner = PresentationOwner::GpuActive;
            self.metrics.mark_gpu_finished();
        } else {
            let bootstrap = WindowBootstrapSurface::new(
                event_loop,
                self.window
                    .as_ref()
                    .expect("window is installed before bootstrap surface")
                    .clone(),
                size,
            )?;
            self.bootstrap_surface = Some(bootstrap);
            self.presentation_owner = PresentationOwner::Bootstrap;
        }
        self.last_ime_cursor_area.set(None);
        if let Some(window) = &self.window {
            window.set_cursor_visible(self.mouse_cursor_visible);
        }
        self.refresh_window_frame_from_window();
        self.update_ime_cursor_area();
        self.mark_diagnostic_window_created();
        if let Some(window) = &self.window {
            window.set_visible(true);
        }

        Ok(())
    }
}
