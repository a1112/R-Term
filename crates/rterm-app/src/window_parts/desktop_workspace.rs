#[cfg(windows)]
include!("windows_workspace.rs");
#[cfg(windows)]
include!("windows_frame_input.rs");

// Default ANSI colors of the dark desktop workspace (web/src/main.ts).
const DESKTOP_DARK_ANSI: [Color; 16] = [
    Color::Rgb(0x0d, 0x11, 0x17),
    Color::Rgb(0xff, 0x7b, 0x72),
    Color::Rgb(0x7e, 0xe7, 0x87),
    Color::Rgb(0xe3, 0xb3, 0x41),
    Color::Rgb(0x79, 0xc0, 0xff),
    Color::Rgb(0xd2, 0xa8, 0xff),
    Color::Rgb(0xa5, 0xd6, 0xff),
    Color::Rgb(0xf0, 0xf6, 0xfc),
    Color::Rgb(0x6d, 0x7b, 0x87),
    Color::Rgb(0xff, 0xa1, 0x98),
    Color::Rgb(0xa1, 0xec, 0xaa),
    Color::Rgb(0xf0, 0xc6, 0x74),
    Color::Rgb(0xa5, 0xd6, 0xff),
    Color::Rgb(0xe1, 0xbd, 0xff),
    Color::Rgb(0xb3, 0xf0, 0xff),
    Color::Rgb(0xff, 0xff, 0xff),
];

// AppKit lays out controls in points; the PTY, picking and both renderers use
// this same rectangle after conversion to the native surface's pixel scale.
#[cfg(target_os = "macos")]
fn desktop_workspace_dimensions(width: f64, height: f64) -> (f64, f64, f64) {
    let rail = if width < 640.0 {
        72.0
    } else {
        (width * 0.18).clamp(164.0, 218.0)
    };
    (
        rail.min(width / 3.0),
        52.0_f64.min(height / 4.0),
        78.0_f64.min(height / 3.0),
    )
}

#[cfg(target_os = "macos")]
fn desktop_workspace_outer_size(body_width: f64, body_height: f64) -> (f64, f64) {
    let rail = if body_width < 640.0 - 164.0 {
        72.0_f64.min(body_width / 2.0)
    } else {
        (body_width * 0.18 / 0.82).clamp(164.0, 218.0)
    };
    // The 52-point toolbar and 78-point command/status area shrink in short
    // windows. Invert each linear segment of that same layout.
    let height = (body_height + 130.0)
        .min((body_height + 52.0) * 1.5)
        .min(body_height * 12.0 / 5.0);
    (body_width + rail, height)
}

impl NativeWindowApp {
    fn has_windows_frame(&self) -> bool {
        #[cfg(windows)]
        { self.windows_frame.enabled }
        #[cfg(not(windows))]
        { false }
    }

    fn default_window_line_height(&self) -> NativeLineHeight {
        if self.has_desktop_workspace() {
            // A 14-point face occupies a roughly 19.5-point row in the WebView.
            NativeLineHeight::from_per_mille(1125)
        } else {
            DEFAULT_LINE_HEIGHT
        }
    }

    fn default_window_font_size(&self) -> NativeFontSize {
        if self.has_desktop_workspace() {
            NativeFontSize::from_millipoints(14_000)
        } else if self.modern_tab_bar_brand {
            MODERN_DEFAULT_FONT_SIZE
        } else {
            DEFAULT_FONT_SIZE
        }
    }

    #[cfg_attr(not(target_os = "macos"), allow(clippy::unused_self))]
    fn has_desktop_workspace(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            #[cfg(test)]
            if self.desktop_workspace_for_test {
                return true;
            }
            self.desktop_workspace.is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    #[cfg(target_os = "macos")]
    fn wants_desktop_workspace(&self) -> bool {
        self.modern_tab_bar_uses_compact_labels()
            && self.enable_tab_bar
            && !self.tab_bar_at_bottom
            && !self.hide_tab_bar_if_only_one_tab
            && self.window_decorations.title
            && self.config_overrides.integrated_title_buttons.is_none()
            && self
                .config_overrides
                .integrated_title_button_style
                .is_none()
            && self.config_overrides.use_fancy_tab_bar.is_none()
            && self.config_overrides.show_tab_index_in_tab_bar.is_none()
            && self.config_overrides.show_tabs_in_tab_bar != Some(false)
            && self.config_overrides.show_new_tab_button_in_tab_bar != Some(false)
            && self.config_overrides.show_close_tab_button_in_tabs != Some(false)
            && self.lua_update_status.is_none()
            && self.lua_tab_title.is_none()
            && self.left_status.is_empty()
            && self.right_status.is_empty()
    }

    #[cfg(target_os = "macos")]
    fn reconcile_desktop_workspace(&mut self) {
        let wanted = self.wants_desktop_workspace();
        if wanted == self.has_desktop_workspace() {
            return;
        }
        let Some(window) = self.window.clone() else {
            return;
        };
        self.desktop_workspace = if wanted {
            rterm_native::macos_workspace::Workspace::install(window.as_ref())
        } else {
            None
        };
        self.desktop_workspace_state.replace(None);
        self.desktop_workspace_live.set(None);
        if !self.full_screen && self.macos_self_drawn_window_controls() {
            rterm_native::macos_window::set_titlebar_buttons_hidden(
                window.as_ref(),
                !self.has_desktop_workspace(),
            );
        }
        let config = Arc::clone(&self.config_overrides);
        self.font_size = config
            .font_size
            .unwrap_or_else(|| self.default_window_font_size());
        self.line_height = config
            .line_height
            .unwrap_or_else(|| self.default_window_line_height());
        self.apply_window_padding_override(config.window_padding);
        self.apply_terminal_base_colors(&config);
        if let Err(err) = self.handle_window_resize(window.inner_size()) {
            eprintln!("Resizing native terminal workspace: {err}");
        }
        window.request_redraw();
    }

    fn adjust_font_size(&mut self, action: WindowFontSizeAction) {
        let terminal_size = self.window_terminal_size_for_layout();
        let window_size = if self.has_windows_frame() {
            PhysicalSize::new(self.frame_width, self.frame_height)
        } else {
            PhysicalSize::new(self.window_frame.width, self.window_frame.height)
        };
        match action {
            WindowFontSizeAction::Decrease => {
                self.font_size_scale /= FONT_SIZE_STEP;
            }
            WindowFontSizeAction::Increase => {
                self.font_size_scale *= FONT_SIZE_STEP;
            }
            WindowFontSizeAction::Reset => {
                self.font_size_scale = DEFAULT_FONT_SIZE_SCALE;
            }
        }
        if self.has_windows_frame() {
            self.font_size_scale = self.font_size_scale.clamp(0.5, 4.0);
        }
        self.apply_window_resize_increments();
        let requested_size = if self.adjust_window_size_when_changing_font_size {
            self.frame_size_for_terminal_size(terminal_size)
        } else {
            window_size
        };
        let frame_size = if self.adjust_window_size_when_changing_font_size {
            self.window
                .as_ref()
                .and_then(|window| window.request_inner_size(requested_size))
                .unwrap_or(requested_size)
        } else {
            requested_size
        };
        if let Err(error) = self.handle_window_resize(frame_size) {
            eprintln!("font size resize failed: {error}");
        }
    }

    fn reset_font_and_window_size(&mut self) {
        self.font_size_scale = DEFAULT_FONT_SIZE_SCALE;
        self.apply_window_resize_increments();
        let requested_size = self.initial_frame_size();
        let frame_size = self
            .window
            .as_ref()
            .and_then(|window| window.request_inner_size(requested_size))
            .unwrap_or(requested_size);
        if let Err(error) = self.handle_window_resize(frame_size) {
            eprintln!("reset font and window size failed: {error}");
        }
    }

    fn initial_frame_size(&self) -> PhysicalSize<u32> {
        self.frame_size_for_terminal_size(TerminalSize::new(self.initial_cols, self.initial_rows))
    }

    fn frame_size_for_terminal_size(&self, terminal_size: TerminalSize) -> PhysicalSize<u32> {
        let terminal_width = u32::from(terminal_size.columns) * self.cell_width();
        let terminal_height = u32::from(terminal_size.rows) * self.cell_height();
        let padding = window_padding_pixels_for_terminal_size(
            self.window_padding,
            terminal_width,
            terminal_height,
            self.cell_width(),
            self.cell_height(),
            self.window_dpi,
        );
        #[cfg(windows)]
        if self.windows_frame.enabled {
            return PhysicalSize::new(
                terminal_width.saturating_add(padding.horizontal()),
                terminal_height.saturating_add(padding.vertical())
                    .saturating_add(self.windows_caption_height()),
            );
        }
        let base = PhysicalSize::new(
            terminal_width.saturating_add(padding.horizontal()),
            u32::from(terminal_size.rows.saturating_add(TAB_BAR_ROWS).saturating_add(self.workspace_chrome_frame_rows()))
                .saturating_mul(self.cell_height())
                .saturating_add(padding.vertical()),
        );
        #[cfg(target_os = "macos")]
        if let Some(window) = &self.window && self.has_desktop_workspace() {
            return self.frame_including_desktop_workspace(base, window.scale_factor(), TAB_BAR_ROWS);
        }
        base
    }

    fn window_resize_increment_cell_size(&self) -> PhysicalSize<u32> {
        PhysicalSize::new(self.cell_width().max(1), self.cell_height().max(1))
    }

    fn window_resize_increments(&self) -> Option<PhysicalSize<u32>> {
        (self.use_resize_increments && native_window_resize_increments_supported())
            .then(|| self.window_resize_increment_cell_size())
    }

    fn apply_window_resize_increments(&self) {
        if let Some(window) = &self.window {
            window.set_resize_increments(self.window_resize_increments());
        }
    }

    fn cell_width(&self) -> u32 {
        #[cfg(windows)]
        if self.windows_frame.enabled {
            return scaled_cell_dimension(9, self.windows_cell_scale() * self.cell_width.as_f64());
        }
        let dpi_scale = if self.modern_tab_bar_brand {
            self.window_dpi_scale()
        } else {
            1.0
        };
        scaled_cell_dimension(
            if self.modern_tab_bar_brand {
                MODERN_CELL_WIDTH
            } else {
                CELL_WIDTH
            },
            dpi_scale
                * self.font_size_scale_against_default()
                * self.font_size_scale
                * self.cell_width.as_f64(),
        )
    }

    fn cell_height(&self) -> u32 {
        #[cfg(windows)]
        if self.windows_frame.enabled {
            return scaled_cell_dimension(19, self.windows_cell_scale() * self.line_height.as_f64());
        }
        let dpi_scale = if self.modern_tab_bar_brand {
            self.window_dpi_scale()
        } else {
            1.0
        };
        scaled_cell_dimension(
            if self.modern_tab_bar_brand {
                MODERN_CELL_HEIGHT
            } else {
                CELL_HEIGHT
            },
            dpi_scale
                * self.font_size_scale_against_default()
                * self.font_size_scale
                * self.line_height.as_f64(),
        )
    }

    fn window_dpi_scale(&self) -> f64 {
        f64::from(self.window_dpi.max(1)) / f64::from(DEFAULT_WINDOW_DPI)
    }

    fn desktop_workspace_insets(&self, width: u32, height: u32) -> NativeWindowPaddingPixels {
        #[cfg(windows)]
        if self.windows_frame.enabled {
            return NativeWindowPaddingPixels {
                top: self.windows_caption_height().min(height),
                ..NativeWindowPaddingPixels::default()
            };
        }
        #[cfg(target_os = "macos")]
        if self.has_desktop_workspace() {
            #[cfg(not(test))]
            let scale = self.window.as_ref().map_or(1., |w| w.scale_factor());
            #[cfg(test)]
            let scale = self.window.as_ref().map_or_else(
                || {
                    if self.desktop_workspace_for_test {
                        self.window_dpi_scale()
                    } else {
                        1.
                    }
                },
                |w| w.scale_factor(),
            );
            let (rail, top, bottom) =
                desktop_workspace_dimensions(f64::from(width) / scale, f64::from(height) / scale);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            return NativeWindowPaddingPixels {
                left: (rail * scale).round() as u32,
                right: 0,
                top: (top * scale).round() as u32,
                bottom: (bottom * scale).round() as u32,
            };
        }
        let _ = (width, height);
        NativeWindowPaddingPixels::default()
    }

    // Invert the same responsive rail used for physical resize, so an explicit
    // --cols/--rows or a font zoom retains the requested PTY grid.
    #[cfg(target_os = "macos")]
    fn frame_including_desktop_workspace(
        &self,
        body: PhysicalSize<u32>,
        scale: f64,
        old_rows: u16,
    ) -> PhysicalSize<u32> {
        let width = f64::from(body.width) / scale;
        let height = f64::from(
            body.height
                .saturating_sub(u32::from(old_rows) * self.cell_height()),
        ) / scale;
        let (outer_width, outer_height) = desktop_workspace_outer_size(width, height);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        PhysicalSize::new(
            (outer_width * scale).round() as u32,
            (outer_height * scale).round() as u32,
        )
    }

    fn terminal_grid_for_frame(&self, width: u32, height: u32) -> TerminalSize {
        let ui = self.desktop_workspace_insets(width, height);
        let rows = if self.has_desktop_workspace() || self.has_windows_frame() {
            0
        } else {
            TAB_BAR_ROWS + self.workspace_chrome_frame_rows()
        };
        terminal_size_from_window_pixels_with_padding(
            width.saturating_sub(ui.horizontal()),
            height.saturating_sub(ui.vertical()),
            self.cell_width(),
            self.cell_height(),
            self.window_padding,
            self.window_dpi,
            rows,
        )
    }

    #[cfg(target_os = "macos")]
    fn layout_desktop_workspace(&self, size: PhysicalSize<u32>) {
        if let (Some(ui), Some(window)) = (&self.desktop_workspace, &self.window) {
            let scale = window.scale_factor();
            let (left, top, bottom) = desktop_workspace_dimensions(
                f64::from(size.width) / scale,
                f64::from(size.height) / scale,
            );
            ui.layout(left, top, bottom);
        }
    }

    #[cfg(target_os = "macos")]
    fn desktop_workspace_live_values(&self) -> (bool, bool, u16, u16) {
        let pane = self.app_shell.active_pane_id();
        let alive = self
            .runtime
            .worker()
            .is_some_and(|worker| worker.contains_pane(pane))
            || self.active_runtime_transport.is_some()
            || self.writer.is_some();
        let grid = self.runtime.terminal().grid().size();
        (
            alive,
            self.presentation_owner == PresentationOwner::GpuActive,
            grid.columns,
            grid.rows,
        )
    }

    #[cfg(target_os = "macos")]
    fn sync_desktop_workspace(&self) {
        let Some(ui) = &self.desktop_workspace else {
            return;
        };
        let active = self.app_shell.active_tab_id();
        let live = self.desktop_workspace_live_values();
        let pane = self.app_shell.active_pane();
        let tabs: Vec<_> = self
            .app_shell
            .active_workspace()
            .tabs()
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let shell = tab
                    .panes()
                    .iter()
                    .find(|pane| pane.id() == tab.active_pane_id())
                    .map(|pane| {
                        compact_terminal_tab_title(pane_launch_display_program(pane.launch()))
                    });
                let title = self
                    .tab_title_for_tab(tab)
                    .filter(|title| tab.title().is_some() || Some(title) != shell.as_ref())
                    .unwrap_or_else(|| format!("Terminal {}", index + 1));
                let id = tab.active_pane_id();
                let connected = if id == pane.id() {
                    live.0
                } else {
                    self.runtime
                        .worker()
                        .is_some_and(|worker| worker.contains_pane(id))
                        || self
                            .pane_runtimes
                            .get(&id)
                            .is_some_and(|p| p.transport.is_some() || p.writer.is_some())
                };
                serde_json::json!({ "id": tab.id().get(), "title": title, "connected": connected })
            })
            .collect();
        let shell = compact_terminal_tab_title(pane_launch_display_program(pane.launch()));
        let shell = pane
            .launch()
            .cwd()
            .filter(|cwd| !cwd.is_empty())
            .map_or_else(|| shell.clone(), |cwd| format!("{shell} · {cwd}"));
        let title = tabs
            .iter()
            .find(|t| t["id"].as_u64() == Some(active.get()))
            .and_then(|t| t["title"].as_str())
            .unwrap_or("Local terminal");
        self.desktop_workspace_live.set(Some(live));
        let (connected, gpu, cols, rows) = live;
        let render = if gpu { "GPU" } else { "CPU" };
        let matches = if ui.search_open() {
            self.desktop_workspace_match_count()
        } else {
            String::new()
        };
        let font_size = f64::from(self.font_size.millipoints) / 1000.0 * self.font_size_scale;
        let state = serde_json::json!({ "tabs": tabs, "active": active.get(), "title": title, "shell": shell,
            "metrics": format!("{cols} × {rows}  │  UTF-8  │  {render}"),
            "pane": pane.id().get(), "matches": matches, "fontSize": format!("{font_size:.1}"), "fullscreen": self.full_screen, "connected": connected,
            "status": if connected { "Connected" } else { "Disconnected" } });
        if self.desktop_workspace_state.borrow().as_ref() != Some(&state) {
            ui.update(state.to_string().as_bytes());
            self.desktop_workspace_state.replace(Some(state));
        }
    }

    #[cfg(target_os = "macos")]
    fn desktop_workspace_match_count(&self) -> String {
        let Some(matches) = self
            .active_ui
            .cached_search_matches(self.runtime.terminal())
        else {
            return String::from("No matches");
        };
        if matches.is_empty() {
            return String::from("No matches");
        }
        let current = self
            .active_ui
            .search()
            .and_then(|s| s.current)
            .and_then(|current| matches.iter().position(|m| *m == current));
        current.map_or_else(
            || format!("{} matches", matches.len()),
            |i| format!("{} / {}", i + 1, matches.len()),
        )
    }

    #[cfg(target_os = "macos")]
    fn drain_desktop_workspace(&mut self) {
        use rterm_native::macos_workspace::Action;
        if self.desktop_workspace.is_some()
            && self.desktop_workspace_live.get() != Some(self.desktop_workspace_live_values())
        {
            self.sync_desktop_workspace();
        }
        while let Some(action) = self
            .desktop_workspace
            .as_ref()
            .and_then(|ui| ui.next_action())
        {
            let split = |app: &mut Self, direction| {
                app.dispatch_app_action(AppAction::SplitPane {
                    pane: app.app_shell.active_pane_id(),
                    direction,
                    launch: None,
                })
            };
            let result = match action {
                Action::NewTab => self.dispatch_app_action(AppAction::NewTab { launch: None }),
                Action::Select(id) => self.dispatch_app_action(AppAction::ActivateTab {
                    tab: rterm_core::TabId::new(id),
                }),
                Action::Close(id) => {
                    self.request_close_confirmation_or_close(WindowCloseTarget::Tab(
                        rterm_core::TabId::new(id),
                    ));
                    Ok(())
                }
                Action::SplitRight => split(self, SplitDirection::Right),
                Action::SplitDown => split(self, SplitDirection::Down),
                Action::SplitThree => split(self, SplitDirection::Right)
                    .and_then(|()| split(self, SplitDirection::Down)),
                Action::OpenSearch(id) => {
                    if self.app_shell.active_pane_id().get() == id {
                        self.enter_search_mode();
                        self.update_search_query("");
                    }
                    Ok(())
                }
                Action::SearchQuery(id, query) => {
                    if self.app_shell.active_pane_id().get() == id {
                        self.update_search_query(&query);
                    }
                    Ok(())
                }
                Action::PreviousMatch(id) | Action::NextMatch(id) => {
                    if self.app_shell.active_pane_id().get() == id {
                        let direction = if matches!(action, Action::NextMatch(_)) {
                            SearchDirection::Next
                        } else {
                            SearchDirection::Previous
                        };
                        self.step_search(direction);
                    }
                    Ok(())
                }
                Action::CloseSearch(id) => {
                    if self.app_shell.active_pane_id().get() == id
                        && self.active_ui.search().is_some()
                    {
                        self.exit_search_mode();
                    } else if let Some(pane) =
                        self.pane_runtimes.get_mut(&rterm_core::PaneId::new(id))
                        && pane.ui.search().is_some()
                    {
                        pane.ui.exit_overlay();
                    }
                    Ok(())
                }
                Action::DecreaseFont => {
                    self.command_palette_apply_command(WindowCommand::DecreaseFontSize)
                }
                Action::IncreaseFont => {
                    self.command_palette_apply_command(WindowCommand::IncreaseFontSize)
                }
                Action::NewWindow => self.command_palette_apply_command(WindowCommand::SpawnWindow),
                Action::FullScreen => {
                    self.command_palette_apply_command(WindowCommand::ToggleFullScreen)
                }
                Action::Run(mut text) => {
                    text.push('\r');
                    if let Err(e) = self.write_pty_bytes(text.as_bytes()) {
                        eprintln!("Command input: {e}");
                    }
                    Ok(())
                }
            };
            if let Err(e) = result {
                eprintln!("Workspace action: {e:?}");
            }
            self.refresh_workspace_command_palette();
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod desktop_workspace_tests {
    use super::{desktop_workspace_dimensions, desktop_workspace_outer_size};

    #[test]
    fn desktop_workspace_preserves_the_requested_body_across_layout_breakpoints() {
        for width in [10.0, 144.0, 475.0, 476.0, 567.0, 750.0, 1000.0, 1800.0] {
            for height in [
                1.0, 54.0, 84.0, 86.666_667, 87.0, 100.0, 104.0, 105.0, 600.0,
            ] {
                let (w, h) = desktop_workspace_outer_size(width, height);
                let (rail, top, bottom) = desktop_workspace_dimensions(w, h);
                assert!((w - rail - width).abs() < 0.001);
                assert!((h - top - bottom - height).abs() < 0.001);
            }
        }
    }
}
