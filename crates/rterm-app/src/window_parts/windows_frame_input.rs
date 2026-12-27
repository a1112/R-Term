use winit::window::ResizeDirection as WinResize;

fn windows_resize_edge(
    size: PhysicalSize<u32>,
    dpi: u32,
    position: PhysicalPosition<f64>,
) -> Option<WinResize> {
    let (x, y) = (position.x, position.y);
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    if !(0.0..w).contains(&x) || !(0.0..h).contains(&y) {
        return None;
    }
    let edge = f64::from(winbar::px(5, dpi));
    let corner = f64::from(winbar::px(12, dpi));
    let (left, right, top, bottom) = (x < edge, x >= w - edge, y < edge, y >= h - edge);
    if !left && !right && !top && !bottom {
        return None;
    }
    Some(if x < corner && y < corner {
        WinResize::NorthWest
    } else if x >= w - corner && y < corner {
        WinResize::NorthEast
    } else if x < corner && y >= h - corner {
        WinResize::SouthWest
    } else if x >= w - corner && y >= h - corner {
        WinResize::SouthEast
    } else if top {
        WinResize::North
    } else if bottom {
        WinResize::South
    } else if left {
        WinResize::West
    } else {
        WinResize::East
    })
}

impl NativeWindowApp {
    fn windows_redraw(&mut self) {
        self.frame_needs_full_repaint = true;
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn windows_menu_open(&mut self, kind: WinMenu, anchor: (u32, u32), keyboard: bool) {
        self.windows_frame.menu = Some(WinMenuState {
            kind,
            anchor,
            selected: keyboard.then_some(0),
            first: 0,
            pressed: None,
        });
        self.windows_frame.hover = None;
        self.windows_redraw();
    }

    fn windows_menu_dismiss(&mut self) {
        if let Some(menu) = self.windows_frame.menu.take() {
            if matches!(menu.kind, WinMenu::Confirm(_)) {
                self.exit_close_confirmation_mode();
            }
            self.windows_redraw();
        }
    }

    fn windows_close_tab(&mut self, tab: rterm_core::TabId) {
        self.windows_close_target(WindowCloseTarget::Tab(tab));
    }

    fn windows_close_pane_or_tab(&mut self) {
        if self.app_shell.active_tab().panes().len() > 1 {
            self.windows_close_target(WindowCloseTarget::Pane(self.app_shell.active_pane_id()));
        } else {
            self.windows_close_tab(self.app_shell.active_tab_id());
        }
    }

    fn windows_close_target(&mut self, target: WindowCloseTarget) {
        if self.window_close_confirmation == NativeWindowCloseConfirmation::NeverPrompt {
            self.close_target_without_confirmation(target);
        } else {
            self.request_close_confirmation_or_close(target);
        }
    }

    fn windows_menu_action(&mut self, menu: WinMenuState, index: usize) {
        let Some(&(_, action)) = menu.kind.entries().get(index) else {
            return;
        };
        self.windows_frame.menu = None;
        self.windows_redraw();
        if let WinMenu::Tab(tab) = menu.kind
            && self.app_shell.active_tab_id() != tab
        {
            return;
        }
        let command = match action {
            WinAction::NewTab => WindowCommand::NewTab,
            WinAction::NewWindow => WindowCommand::SpawnWindow,
            WinAction::Duplicate => WindowCommand::DuplicateTab,
            WinAction::Detach => WindowCommand::MoveTabToNewWindow,
            WinAction::Reopen => WindowCommand::ReopenClosedTab,
            WinAction::SplitRight => WindowCommand::SplitRight,
            WinAction::SplitDown => WindowCommand::SplitDown,
            WinAction::ZoomPane => WindowCommand::TogglePaneZoom,
            WinAction::ClosePane => return self.windows_close_pane_or_tab(),
            WinAction::ZoomIn => WindowCommand::IncreaseFontSize,
            WinAction::ZoomOut => WindowCommand::DecreaseFontSize,
            WinAction::ResetZoom => WindowCommand::ResetFontSize,
            WinAction::Reload => WindowCommand::ReloadConfiguration,
            WinAction::Fullscreen => WindowCommand::ToggleFullScreen,
            WinAction::Cmd | WinAction::PowerShell => {
                let exe = if matches!(action, WinAction::Cmd) {
                    "cmd.exe"
                } else {
                    "powershell.exe"
                };
                let mut launch = PaneLaunch::local(exe);
                if let Some(cwd) = self.app_shell.active_pane().launch().cwd() {
                    launch = launch.with_cwd(cwd);
                }
                if let Err(e) = self.dispatch_app_action(AppAction::NewTab {
                    launch: Some(launch),
                }) {
                    eprintln!("Opening local tab: {e:?}");
                }
                return;
            }
            WinAction::Rename => {
                let title = self.tab_title_for_tab(self.app_shell.active_tab());
                self.enter_prompt_input_line_mode(WindowPromptInputLineOptions {
                    prompt: Some(" Rename tab > ".into()),
                    initial_value: title,
                    action: Some(WindowPromptInputLineAction::RenameActiveTab),
                    ..WindowPromptInputLineOptions::default()
                });
                self.refresh_prompt_input();
                return;
            }
            WinAction::Close => return self.windows_close_tab(self.app_shell.active_tab_id()),
            WinAction::Palette => return self.enter_command_palette_mode(),
            WinAction::Settings => {
                return self.windows_menu_open(WinMenu::Settings, menu.anchor, true);
            }
            WinAction::Find => return self.enter_search_mode(),
            WinAction::Command => return self.enter_command_line(),
            WinAction::Confirm => return self.accept_close_confirmation(),
            WinAction::Cancel => return self.exit_close_confirmation_mode(),
        };
        if let Err(error) = self.command_palette_apply_command(command) {
            eprintln!("Windows menu: {error:?}");
        }
    }

    fn handle_windows_shortcut(
        &mut self,
        logical_key: &Key,
        modifiers: ModifiersState,
    ) -> io::Result<bool> {
        if matches!(logical_key.as_ref(), Key::Character("+"))
            && modifiers - ModifiersState::SHIFT == ModifiersState::CONTROL
        {
            self.adjust_font_size(WindowFontSizeAction::Increase);
            return Ok(true);
        }
        if self.windows_pane_shortcut(logical_key, modifiers) {
            return Ok(true);
        }
        if modifiers == ModifiersState::CONTROL
            && matches!(logical_key.as_ref(), Key::Character(","))
        {
            let x = self
                .windows_layout()
                .rect(WinButton::NewTab)
                .map_or(0, |r| r.x);
            self.windows_menu_open(WinMenu::Settings, (x, self.windows_caption_height()), true);
            return Ok(true);
        }
        if self.selection.is_some()
            && ((modifiers == ModifiersState::CONTROL
                && (matches!(logical_key.as_ref(), Key::Character(c) if c.eq_ignore_ascii_case("c"))
                    || matches!(logical_key, Key::Named(NamedKey::Insert))))
                || (modifiers.is_empty() && matches!(logical_key, Key::Named(NamedKey::Escape))))
        {
            if modifiers.is_empty() || self.copy_selection_to_clipboard() {
                self.clear_selection();
            }
            return Ok(true);
        }
        if modifiers == ModifiersState::CONTROL
            && matches!(logical_key.as_ref(), Key::Character(c) if c.eq_ignore_ascii_case("v"))
            && !self.runtime.terminal().alternate_screen_active()
            && !self.runtime.mouse_input_mode().reporting_enabled()
        {
            self.handle_window_paste()?;
            return Ok(true);
        }
        if modifiers == ModifiersState::ALT
            && matches!(logical_key, Key::Named(NamedKey::ArrowDown))
        {
            self.windows_show_launch_menu(true);
            return Ok(true);
        } else if modifiers.is_empty() && matches!(logical_key, Key::Named(NamedKey::F11)) {
            self.toggle_full_screen();
            return Ok(true);
        }

        Ok(false)
    }

    fn windows_pane_shortcut(&mut self, key: &Key, modifiers: ModifiersState) -> bool {
        let command = if modifiers == (ModifiersState::ALT | ModifiersState::SHIFT) {
            match key.as_ref() {
                Key::Character("+" | "=") => WindowCommand::SplitRight,
                Key::Character("-" | "_") => WindowCommand::SplitDown,
                _ => return false,
            }
        } else if modifiers == ModifiersState::ALT && self.app_shell.active_tab().panes().len() > 1
        {
            match key.as_ref() {
                Key::Named(NamedKey::ArrowUp) => WindowCommand::ActivatePaneUp,
                Key::Named(NamedKey::ArrowDown) => WindowCommand::ActivatePaneDown,
                Key::Named(NamedKey::ArrowLeft) => WindowCommand::ActivatePaneLeft,
                Key::Named(NamedKey::ArrowRight) => WindowCommand::ActivatePaneRight,
                _ => return false,
            }
        } else {
            return false;
        };
        if let Err(e) = self.command_palette_apply_command(command) {
            eprintln!("Windows pane: {e:?}");
        }
        self.windows_redraw();
        true
    }

    fn windows_find_key(&mut self, key: &Key, modifiers: ModifiersState) -> Option<bool> {
        self.windows_find_layout()?;
        match key.as_ref() {
            Key::Character(c)
                if modifiers == ModifiersState::CONTROL && c.eq_ignore_ascii_case("v") =>
            {
                Some(self.paste_into_search(WindowPasteSource::Clipboard))
            }
            Key::Named(NamedKey::Enter) if modifiers == ModifiersState::SHIFT => {
                Some(self.step_search(SearchDirection::Previous))
            }
            _ => None,
        }
    }

    fn windows_menu_key(&mut self, key: &Key) -> bool {
        let Some(mut menu) = self.windows_frame.menu else {
            return false;
        };
        let count = menu.kind.entries().len();
        let layout = self.windows_popup(menu, count);
        let confirm = matches!(menu.kind, WinMenu::Confirm(_));
        match key.as_ref() {
            Key::Named(NamedKey::Escape) => self.windows_menu_dismiss(),
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                if let Some(index) = menu.selected {
                    self.windows_menu_action(menu, index);
                }
            }
            Key::Character("y" | "Y") if confirm => self.windows_menu_action(menu, 0),
            Key::Character("n" | "N") if confirm => self.windows_menu_dismiss(),
            Key::Named(
                direction @ (NamedKey::ArrowUp
                | NamedKey::ArrowDown
                | NamedKey::Home
                | NamedKey::End
                | NamedKey::Tab),
            ) => {
                let index = match direction {
                    NamedKey::Home => 0,
                    NamedKey::End => count - 1,
                    NamedKey::ArrowUp => {
                        menu.selected.map_or(count - 1, |i| (i + count - 1) % count)
                    }
                    _ => menu.selected.map_or(0, |i| (i + 1) % count),
                };
                menu.first = layout
                    .first
                    .min(index)
                    .max((index + 1).saturating_sub(layout.visible));
                menu.selected = Some(index);
                self.windows_frame.menu = Some(menu);
                self.windows_redraw();
            }
            _ => (),
        }
        true
    }

    fn windows_pointer_target(&self, pos: PhysicalPosition<f64>) -> Option<WinButton> {
        if self.full_screen || pos.y >= f64::from(self.windows_caption_height()) {
            return None;
        }
        self.windows_layout().hit(pos.x, pos.y)
    }

    fn windows_edge(&self, pos: PhysicalPosition<f64>) -> Option<WinResize> {
        if self.full_screen || self.window_maximized || !self.window_decorations.resize {
            return None;
        }
        windows_resize_edge(
            PhysicalSize::new(self.frame_width, self.frame_height),
            self.window_dpi,
            pos,
        )
    }

    fn windows_cursor_moved(&mut self, pos: PhysicalPosition<f64>) -> bool {
        if !self.windows_frame.enabled {
            return false;
        }
        if let Some(mut menu) = self.windows_frame.menu {
            let next = self
                .windows_popup(menu, menu.kind.entries().len())
                .at(pos.x, pos.y);
            if menu.selected != next {
                menu.selected = next;
                self.windows_frame.menu = Some(menu);
                self.windows_redraw();
            }
            self.set_mouse_cursor_icon(CursorIcon::Default);
            return true;
        }
        let edge = self.windows_edge(pos);
        let find = self.windows_find_layout().and_then(|f| f.at(pos.x, pos.y));
        if find != self.windows_frame.find_hover {
            self.windows_frame.find_hover = find;
            self.windows_redraw();
        }
        let scroll_hover = pos.x
            >= f64::from(
                self.frame_width
                    .saturating_sub(winbar::px(22, self.window_dpi)),
            )
            && self.config_overrides.window_padding.is_none()
            && self.scrollbar_hit_test(pos);
        if scroll_hover != self.windows_frame.scroll_hover {
            self.windows_frame.scroll_hover = scroll_hover;
            self.windows_redraw();
        }
        let hover = if edge.is_none() {
            self.windows_pointer_target(pos)
        } else {
            None
        };
        if hover != self.windows_frame.hover {
            self.windows_frame.hover = hover;
            self.windows_redraw();
        }
        if self.active_mouse_button.is_some()
            || self.split_resize_dragging.is_some()
            || self.scrollbar_dragging
        {
            return false;
        }
        if let Some(edge) = edge {
            self.set_mouse_cursor_icon(match edge {
                WinResize::West | WinResize::East => CursorIcon::EwResize,
                WinResize::North | WinResize::South => CursorIcon::NsResize,
                WinResize::NorthWest | WinResize::SouthEast => CursorIcon::NwseResize,
                WinResize::NorthEast | WinResize::SouthWest => CursorIcon::NeswResize,
            });
            return true;
        }
        if find.is_some() || self.windows_frame.find_press.is_some() {
            self.set_mouse_cursor_icon(if find == Some(winbar::FindButton::Field) {
                CursorIcon::Text
            } else {
                CursorIcon::Default
            });
            return true;
        }
        if hover.is_some() || self.windows_frame.press.is_some() {
            self.set_mouse_cursor_icon(CursorIcon::Default);
            return true;
        }
        false
    }

    fn windows_popup_mouse(
        &mut self,
        down: bool,
        button: MouseButton,
        pos: PhysicalPosition<f64>,
    ) -> bool {
        if let Some(mut menu) = self.windows_frame.menu {
            let hit = self
                .windows_popup(menu, menu.kind.entries().len())
                .at(pos.x, pos.y);
            if down {
                if hit.is_none() || button != MouseButton::Left {
                    self.windows_menu_dismiss();
                    self.windows_frame.eat_release = Some(button);
                } else {
                    menu.pressed = hit;
                    menu.selected = hit;
                    self.windows_frame.menu = Some(menu);
                    self.windows_redraw();
                }
            } else if let Some(index) = hit
                && menu.pressed == hit
                && button == MouseButton::Left
            {
                self.windows_menu_action(menu, index);
            } else {
                menu.pressed = None;
                self.windows_frame.menu = Some(menu);
            }
            return true;
        }
        let find = self.windows_find_layout().and_then(|f| f.at(pos.x, pos.y));
        if down && let Some(button_hit) = find {
            if button == MouseButton::Left {
                self.windows_frame.find_press = Some(button_hit);
            } else {
                self.windows_frame.eat_release = Some(button);
            }
            return true;
        }
        if !down && let Some(pressed) = self.windows_frame.find_press.take() {
            if find == Some(pressed) && button == MouseButton::Left {
                match pressed {
                    winbar::FindButton::Close => self.exit_search_mode(),
                    winbar::FindButton::MatchMode => {
                        self.cycle_search_match_type();
                    }
                    winbar::FindButton::Previous => {
                        self.step_search(SearchDirection::Previous);
                    }
                    winbar::FindButton::Next => {
                        self.step_search(SearchDirection::Next);
                    }
                    winbar::FindButton::Field => (),
                }
                self.windows_redraw();
            }
            return true;
        }
        false
    }

    fn windows_chrome_mouse(&mut self, state: ElementState, button: MouseButton) -> bool {
        if !self.windows_frame.enabled {
            return false;
        }
        let down = state == ElementState::Pressed;
        if !down && self.windows_frame.eat_release == Some(button) {
            self.windows_frame.eat_release = None;
            return true;
        }
        let pos = self
            .mouse_pixel_position
            .unwrap_or(PhysicalPosition::new(-1., -1.));
        if self.windows_popup_mouse(down, button, pos) {
            return true;
        }
        let hit = self.windows_pointer_target(pos);
        if !down {
            if let Some((pressed, source_button)) = self.windows_frame.press.take() {
                let drag = self.windows_frame.drag_tab.take();
                let original = self.windows_frame.pressed_tab.take();
                self.windows_redraw();
                if button != source_button {
                    return true;
                }
                if let Some(tab) = drag
                    && self.app_shell.active_tab_id() == tab
                    && let Some(WinButton::Tab(index) | WinButton::CloseTab(index)) = hit
                {
                    if index != self.windows_active_tab() {
                        let _ = self.dispatch_app_action(AppAction::MoveTab { index });
                    }
                } else if hit == Some(pressed) && original == self.windows_tab_for_button(pressed) {
                    self.windows_click(pressed, button, pos);
                }
                return true;
            }
            return hit.is_some()
                && self.active_mouse_button.is_none()
                && !self.ui_left_release_pending;
        }
        self.windows_frame.eat_release = None;
        if button == MouseButton::Left
            && let Some(edge) = self.windows_edge(pos)
        {
            if let Some(window) = &self.window {
                let _ = window.drag_resize_window(edge);
            }
            return true;
        }
        let Some(target) = hit else {
            return false;
        };
        if target == WinButton::Drag {
            if button == MouseButton::Left {
                let now = Instant::now();
                let near = self
                    .windows_frame
                    .last_caption_click
                    .is_some_and(|(when, p)| {
                        now.duration_since(when) <= Duration::from_millis(500)
                            && (p.x - pos.x).abs() < 5.
                            && (p.y - pos.y).abs() < 5.
                    });
                if near && self.window_decorations.resize {
                    self.windows_frame.last_caption_click = None;
                    self.toggle_window_maximized();
                    self.windows_redraw();
                } else {
                    self.windows_frame.last_caption_click = Some((now, pos));
                    self.start_window_drag();
                }
            } else if button == MouseButton::Right
                && let Some(window) = &self.window
            {
                window.show_window_menu(pos);
            }
            return true;
        }
        self.windows_frame.press = Some((target, button));
        self.windows_frame.pressed_tab = self.windows_tab_for_button(target);
        if matches!(target, WinButton::Tab(_))
            && button == MouseButton::Left
            && let Some(tab) = self.windows_frame.pressed_tab
            && self
                .dispatch_app_action(AppAction::ActivateTab { tab })
                .is_ok()
        {
            self.windows_frame.drag_tab = Some(tab);
        }
        self.windows_redraw();
        true
    }

    fn windows_tab_for_button(&self, button: WinButton) -> Option<rterm_core::TabId> {
        let (WinButton::Tab(index) | WinButton::CloseTab(index)) = button else {
            return None;
        };
        self.app_shell
            .active_workspace()
            .tabs()
            .get(index)
            .map(rterm_core::app_shell::Tab::id)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn windows_click(
        &mut self,
        target: WinButton,
        button: MouseButton,
        pos: PhysicalPosition<f64>,
    ) {
        let left = button == MouseButton::Left;
        match target {
            WinButton::Close if left => self.handle_window_close_requested(),
            WinButton::Minimize if left => self.hide_window(),
            WinButton::Maximize if left && self.window_decorations.resize => {
                self.toggle_window_maximized();
            }
            WinButton::Dropdown | WinButton::NewTab
                if button == MouseButton::Right || (left && target == WinButton::Dropdown) =>
            {
                self.windows_show_launch_menu(false);
            }
            WinButton::NewTab if left => {
                let command = if self.modifiers.shift_key() {
                    WindowCommand::SpawnWindow
                } else if self.modifiers.alt_key() {
                    WindowCommand::SplitRight
                } else {
                    WindowCommand::NewTab
                };
                if let Err(error) = self.command_palette_apply_command(command) {
                    eprintln!("New tab: {error:?}");
                }
            }
            WinButton::Previous | WinButton::Next if left => {
                let layout = self.windows_layout();
                let next = target == WinButton::Next;
                let count = self.app_shell.active_workspace().tabs().len();
                let index = if next {
                    layout.first + layout.visible
                } else {
                    layout.first.saturating_sub(1)
                };
                if index < count
                    && (next || layout.first > 0)
                    && let Ok(index) = isize::try_from(index)
                {
                    let _ = self.dispatch_app_action(AppAction::ActivateTabIndex { index });
                }
            }
            WinButton::Tab(i) | WinButton::CloseTab(i) => {
                let Some(tab) = self
                    .app_shell
                    .active_workspace()
                    .tabs()
                    .get(i)
                    .map(rterm_core::app_shell::Tab::id)
                else {
                    return;
                };
                if button == MouseButton::Middle
                    || (left && matches!(target, WinButton::CloseTab(_)))
                {
                    self.windows_close_tab(tab);
                } else if button == MouseButton::Right
                    && self
                        .dispatch_app_action(AppAction::ActivateTab { tab })
                        .is_ok()
                {
                    self.windows_menu_open(WinMenu::Tab(tab), (pos.x as u32, pos.y as u32), false);
                }
            }
            _ => (),
        }
    }

    fn windows_show_launch_menu(&mut self, keyboard: bool) {
        let x = self
            .windows_layout()
            .rect(WinButton::NewTab)
            .map_or(0, |r| r.x);
        self.windows_menu_open(
            WinMenu::Launch,
            (x, self.windows_caption_height()),
            keyboard,
        );
    }

    fn windows_wheel(&mut self, delta: MouseScrollDelta) -> bool {
        if !self.windows_frame.enabled {
            return false;
        }
        let lines = scrollback_lines_from_mouse_delta(delta);
        if let Some(mut menu) = self.windows_frame.menu {
            let count = menu.kind.entries().len();
            let popup = self.windows_popup(menu, count);
            menu.first = if lines > 0 {
                popup.first.saturating_sub(1)
            } else {
                (popup.first + 1).min(count - popup.visible)
            };
            menu.selected = None;
            self.windows_frame.menu = Some(menu);
            self.windows_redraw();
            return true;
        }
        if let Some(f) = self.windows_find_layout()
            && self
                .mouse_pixel_position
                .is_some_and(|p| f.rect.contains(p.x, p.y))
        {
            if lines != 0 {
                self.step_search(if lines > 0 {
                    SearchDirection::Previous
                } else {
                    SearchDirection::Next
                });
                self.windows_redraw();
            }
            return true;
        }
        if self
            .mouse_pixel_position
            .and_then(|p| self.windows_pointer_target(p))
            .is_none()
        {
            return false;
        }
        if lines != 0 && self.tab_bar_wheel_behavior != NativeTabBarWheelBehavior::Disabled {
            let _ = self.dispatch_app_action(AppAction::ActivateTabRelative {
                offset: if lines > 0 { -1 } else { 1 },
            });
            self.windows_redraw();
        }
        true
    }
}
