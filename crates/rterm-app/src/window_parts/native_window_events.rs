impl NativeWindowApp {
    fn handle_cycle_window_shortcut(
        &mut self,
        key: &Key,
        physical_key: PhysicalKey,
        modifiers: ModifiersState,
    ) -> bool {
        let Some(offset) = window_cycle_shortcut(key, physical_key, modifiers) else {
            return false;
        };
        self.request_activate_window_relative(offset, true);
        true
    }

    fn handle_close_window_shortcut(
        &mut self,
        key: &Key,
        physical_key: PhysicalKey,
        modifiers: ModifiersState,
    ) -> bool {
        if !cfg!(target_os = "macos")
            || !window_key_assignment_matches_key_event(
                "SUPER+SHIFT+W",
                key,
                physical_key,
                modifiers,
                self.key_map_preference,
            )
        {
            return false;
        }
        self.handle_window_close_requested();
        true
    }

    #[allow(clippy::too_many_lines)]
    fn handle_native_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.handle_window_close_requested();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Err(error) = self.handle_keyboard_input(&event) {
                    eprintln!("PTY input error: {error}");
                    event_loop.exit();
                    return;
                }
                self.update_ime_cursor_area();
            }
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => {
                if let Err(error) = self.handle_ime_commit(&text) {
                    eprintln!("PTY IME input error: {error}");
                    event_loop.exit();
                }
            }
            WindowEvent::Ime(winit::event::Ime::Preedit(text, _cursor)) => {
                self.handle_ime_preedit(&text);
                if self.prompt_input_line.is_some() || self.active_ui.search().is_some() {
                    self.frame_needs_full_repaint = true;
                    self.update_ime_cursor_area();
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::Ime(winit::event::Ime::Disabled) => {
                if self.ime_preedit.take().is_some() {
                    if self.prompt_input_line.is_some() {
                        self.refresh_prompt_input();
                    } else if let Some(window) = self.window.clone() {
                        self.frame_needs_full_repaint = true;
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                if !self.modifiers.contains(ModifiersState::ALT) {
                    self.left_alt_pressed = false;
                    self.right_alt_pressed = false;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let previous_tab_bar_hover = self.tab_bar_hover_column();
                if let Err(error) = self.handle_cursor_moved(position) {
                    eprintln!("PTY mouse error: {error}");
                    event_loop.exit();
                } else if previous_tab_bar_hover != self.tab_bar_hover_column()
                    && let Some(window) = &self.window
                {
                    // The tab bar is rendered into the terminal snapshot, so
                    // AppKit does not invalidate it automatically on pointer
                    // motion.  Repaint only when the hover target changes;
                    // this keeps close/new-tab feedback responsive without
                    // turning every mouse move into a full frame request.
                    window.request_redraw();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                let was_tab_bar_hovered = self.tab_bar_hover_column().is_some();
                self.handle_cursor_left();
                if was_tab_bar_hovered && let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Err(error) = self.handle_mouse_input(state, button) {
                    eprintln!("PTY mouse error: {error}");
                    event_loop.exit();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => match self.handle_window_mouse_wheel(delta) {
                Ok(true) => {
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    eprintln!("PTY mouse error: {error}");
                    event_loop.exit();
                }
            },
            WindowEvent::DroppedFile(path) => {
                if let Err(error) = self.handle_dropped_file_path(&path) {
                    eprintln!("PTY dropped file error: {error}");
                    event_loop.exit();
                }
            }
            WindowEvent::Moved(position) => {
                self.handle_window_moved(position);
                self.schedule_native_window_geometry_save();
            }
            WindowEvent::Resized(size) => {
                #[cfg(windows)]
                if self.windows_frame.enabled && !self.full_screen
                    && let Some(window) = &self.window
                {
                    self.window_maximized = window.is_maximized();
                }
                if let Err(error) = self.handle_window_resize(size) {
                    eprintln!("resize error: {error}");
                    event_loop.exit();
                } else {
                    self.update_ime_cursor_area();
                    self.schedule_native_window_geometry_save();
                }
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                mut inner_size_writer,
            } => {
                if !self.diagnostic_scale_override_enabled()
                    && self.frame_limit.is_none()
                    && let Some(window) = &self.window
                {
                    native_window_geometry::scale_changed(
                        window,
                        f64::from(self.detected_window_dpi.max(1)) / f64::from(DEFAULT_WINDOW_DPI),
                        scale_factor,
                        self.full_screen,
                        self.window_maximized,
                        &mut inner_size_writer,
                    );
                }
                self.apply_window_scale_factor(startup_window_scale_factor(
                    self.diagnostic_scale_override_enabled(),
                    scale_factor,
                ));
                self.update_ime_cursor_area();
            }
            #[cfg(target_os = "macos")]
            WindowEvent::Occluded(occluded) => {
                self.set_display_refresh_visibility(!occluded);
            }
            WindowEvent::Destroyed => {
                self.acknowledge_cadence_redraw();
            }
            WindowEvent::RedrawRequested => {
                self.draw_frame(event_loop);
            }
            _ => {}
        }
    }
}
