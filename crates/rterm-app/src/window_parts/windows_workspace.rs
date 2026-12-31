// Windows desktop UI uses a single strip outside the terminal cell grid.
// Explicit WezTerm tab layouts retain the existing configurable cell renderer.
use rterm_native::windows_chrome::{self as winbar, Button as WinButton};
use rterm_render_wgpu::gpu::WindowSurface;

type SolidSurface = ((u32, u32, [u8; 4]), WindowSurface);

#[derive(Default)]
struct WindowsFrame {
    enabled: bool,
    painter: Option<Box<winbar::Painter>>,
    bar: Option<(winbar::Bar, WindowSurface)>,
    menu: Option<WinMenuState>,
    menu_surface: Option<(WinMenu, winbar::Popup, Option<usize>, WindowSurface)>,
    find_surface: Option<(winbar::Find, WindowSurface, u32)>,
    find_hover: Option<winbar::FindButton>,
    find_press: Option<winbar::FindButton>,
    dividers: Vec<SolidSurface>,
    hover: Option<WinButton>,
    press: Option<(WinButton, MouseButton)>,
    pressed_tab: Option<rterm_core::TabId>,
    drag_tab: Option<rterm_core::TabId>,
    last_caption_click: Option<(Instant, PhysicalPosition<f64>)>,
    first_tab: usize,
    scroll_hover: bool,
    thumb: Option<SolidSurface>,
    eat_release: Option<MouseButton>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WinMenu {
    Launch,
    Tab(rterm_core::TabId),
    Settings,
    Confirm(&'static str),
}

#[derive(Clone, Copy)]
struct WinMenuState {
    kind: WinMenu,
    anchor: (u32, u32),
    selected: Option<usize>,
    first: usize,
    pressed: Option<usize>,
}

#[derive(Clone, Copy)]
enum WinAction {
    NewTab,
    Cmd,
    PowerShell,
    NewWindow,
    SplitRight,
    SplitDown,
    Find,
    Command,
    Palette,
    Settings,
    Fullscreen,
    Duplicate,
    Rename,
    Detach,
    Close,
    Reopen,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    Reload,
    Confirm,
    Cancel,
    ZoomPane,
    ClosePane,
}

impl WinMenu {
    fn entries(self) -> Vec<(winbar::Entry, WinAction)> {
        use WinAction::{
            Cancel, Close, ClosePane, Cmd, Command, Confirm, Detach, Duplicate, Find, Fullscreen,
            NewTab, NewWindow, Palette, PowerShell, Reload, Rename, Reopen, ResetZoom, Settings,
            SplitDown, SplitRight, ZoomIn, ZoomOut, ZoomPane,
        };
        let item = |icon, label, shortcut, separator, action| {
            (
                winbar::Entry {
                    label,
                    shortcut,
                    separator,
                    icon,
                },
                action,
            )
        };
        match self {
            Self::Launch => vec![
                item("\u{e710}", "New tab", "Ctrl+Shift+T", false, NewTab),
                item("\u{e756}", "Command Prompt", "", false, Cmd),
                item("\u{e756}", "Windows PowerShell", "", false, PowerShell),
                item("\u{e8a7}", "New window", "Ctrl+Shift+N", false, NewWindow),
                item("\u{e89f}", "Split right", "Alt+Shift++", true, SplitRight),
                item("\u{e8a0}", "Split down", "Alt+Shift+-", false, SplitDown),
                item(
                    "\u{e739}",
                    "Toggle pane zoom",
                    "Ctrl+Shift+Z",
                    false,
                    ZoomPane,
                ),
                item("\u{e711}", "Close pane", "Ctrl+Shift+W", false, ClosePane),
                item("\u{e721}", "Find", "Ctrl+Shift+F", true, Find),
                item("\u{e70f}", "Edit command", "Ctrl+Shift+J", false, Command),
                item(
                    "\u{e8fd}",
                    "Command palette",
                    "Ctrl+Shift+P",
                    false,
                    Palette,
                ),
                item("\u{e713}", "Settings", "Ctrl+,", true, Settings),
                item("\u{e740}", "Full screen", "Alt+Enter", false, Fullscreen),
            ],
            Self::Tab(_) => vec![
                item("\u{e8c8}", "Duplicate tab", "", false, Duplicate),
                item("\u{e70f}", "Rename tab", "", false, Rename),
                item("\u{e8a7}", "Move to new window", "", false, Detach),
                item("\u{e89f}", "Split right", "", true, SplitRight),
                item("\u{e8a0}", "Split down", "", false, SplitDown),
                item("\u{e7a7}", "Reopen closed tab", "", true, Reopen),
                item("\u{e711}", "Close tab", "", false, Close),
            ],
            Self::Settings => vec![
                item("\u{e8a3}", "Increase font size", "Ctrl++", false, ZoomIn),
                item("\u{e71f}", "Decrease font size", "Ctrl+-", false, ZoomOut),
                item("\u{e777}", "Reset font size", "Ctrl+0", false, ResetZoom),
                item("\u{e72c}", "Reload configuration", "", true, Reload),
                item("\u{e740}", "Full screen", "Alt+Enter", false, Fullscreen),
            ],
            Self::Confirm(label) => vec![
                item("\u{e711}", label, "Enter", false, Confirm),
                item("\u{e72b}", "Cancel", "Esc", false, Cancel),
            ],
        }
    }
}

const WINDOWS_ANSI: [Color; 16] = [
    Color::Rgb(12, 12, 12),
    Color::Rgb(197, 15, 31),
    Color::Rgb(19, 161, 14),
    Color::Rgb(193, 156, 0),
    Color::Rgb(0, 55, 218),
    Color::Rgb(136, 23, 152),
    Color::Rgb(58, 150, 221),
    Color::Rgb(204, 204, 204),
    Color::Rgb(118, 118, 118),
    Color::Rgb(231, 72, 86),
    Color::Rgb(22, 198, 12),
    Color::Rgb(249, 241, 165),
    Color::Rgb(59, 120, 255),
    Color::Rgb(180, 0, 158),
    Color::Rgb(97, 214, 214),
    Color::Rgb(242, 242, 242),
];

impl NativeWindowApp {
    fn sync_windows_snap(&self) {
        if let Some(window) = &self.window {
            let active =
                self.windows_frame.enabled && self.window_decorations.resize && !self.full_screen;
            winbar::set_snap_caption(window.as_ref(), active.then_some(self.window_dpi));
        }
    }

    fn wants_windows_frame(&self) -> bool {
        let c = &self.config_overrides;
        self.modern_tab_bar_uses_compact_labels()
            && self.window_decorations.integrated_buttons
            && self.enable_tab_bar
            && !self.tab_bar_at_bottom
            && !self.hide_tab_bar_if_only_one_tab
            && c.integrated_title_buttons.is_none()
            && c.integrated_title_button_alignment.is_none()
            && c.integrated_title_button_style.is_none()
            && c.integrated_title_button_color.is_none()
            && c.use_fancy_tab_bar.is_none()
            && c.show_tab_index_in_tab_bar.is_none()
            && c.show_tabs_in_tab_bar != Some(false)
            && c.show_new_tab_button_in_tab_bar != Some(false)
            && c.show_close_tab_button_in_tabs != Some(false)
            && self.lua_update_status.is_none()
            && self.lua_tab_title.is_none()
            && self.left_status.is_empty()
            && self.right_status.is_empty()
    }

    fn configure_windows_frame(&mut self, startup: bool) {
        let was_enabled = self.windows_frame.enabled;
        let enabled = self.wants_windows_frame();
        self.windows_frame.enabled = enabled;
        if enabled {
            let c = Arc::clone(&self.config_overrides);
            if startup && self.startup.initial_size_override.is_none() {
                self.initial_cols = c.initial_cols.filter(|c| *c > 0).unwrap_or(120);
                self.initial_rows = c.initial_rows.filter(|r| *r > 0).unwrap_or(30);
            }
            self.font_size = c
                .font_size
                .unwrap_or(NativeFontSize::from_millipoints(16_000));
            self.line_height = c.line_height.unwrap_or(DEFAULT_LINE_HEIGHT);
            self.adjust_window_size_when_changing_font_size = c
                .adjust_window_size_when_changing_font_size
                .unwrap_or(false);
            self.window_padding = c.window_padding.unwrap_or(NativeWindowPadding {
                left: NativeWindowPaddingDimension::Pixels(8),
                right: NativeWindowPaddingDimension::Pixels(25),
                top: NativeWindowPaddingDimension::Pixels(8),
                bottom: NativeWindowPaddingDimension::Pixels(8),
            });
            if c.colors.is_none() && c.color_scheme.is_none() {
                self.ansi_palette = c.ansi_palette.or(Some(WINDOWS_ANSI));
                self.renderer
                    .set_ansi_palette(self.ansi_palette.map(native_ansi_palette_to_rgba));
                self.background_color = c.background_color.unwrap_or(WINDOWS_ANSI[0]);
                self.foreground_color = c.foreground_color.unwrap_or(WINDOWS_ANSI[7]);
                self.renderer.set_default_foreground(color_to_rgba(
                    self.foreground_color,
                    DEFAULT_RENDER_FOREGROUND_RGBA,
                ));
                self.renderer.set_default_background(color_to_rgba(
                    self.background_color,
                    DEFAULT_RENDER_BACKGROUND_RGBA,
                ));
                self.selection_bg_color = c.selection_bg_color.or(Some(Color::Rgb(204, 204, 204)));
                self.selection_fg_color =
                    c.selection_fg_color.or(Some(Some(Color::Rgb(12, 12, 12))));
                self.copy_mode_inactive_highlight_bg = c
                    .copy_mode_inactive_highlight_bg
                    .or(Some(NativeColorSpec::Color(Color::Rgb(94, 75, 30))));
                self.copy_mode_inactive_highlight_fg = c
                    .copy_mode_inactive_highlight_fg
                    .or(Some(NativeColorSpec::Color(Color::Rgb(255, 245, 195))));
                self.cursor_bg_color = c.cursor_bg_color.unwrap_or(Color::Rgb(255, 255, 255));
                self.renderer.set_default_cursor_color(color_to_rgba(
                    self.cursor_bg_color,
                    DEFAULT_RENDER_FOREGROUND_RGBA,
                ));
            }
            self.enable_scroll_bar = c.enable_scroll_bar.unwrap_or(c.window_padding.is_none());
            self.apply_default_cursor_style_override(
                c.default_cursor_style
                    .or(Some(NativeCursorStyle::SteadyBar)),
            );
        } else if was_enabled {
            self.windows_frame = WindowsFrame::default();
        }
        if !startup && let Some(window) = self.window.clone() {
            self.sync_windows_snap();
            if was_enabled != enabled {
                window.set_min_inner_size(
                    enabled.then_some(winit::dpi::LogicalSize::new(360., 160.)),
                );
            }
            if let Err(e) = self.handle_window_resize(window.inner_size()) {
                eprintln!("Windows layout: {e}");
            }
            window.request_redraw();
        }
    }

    fn windows_cell_scale(&self) -> f64 {
        self.window_dpi_scale() * self.font_size_scale * f64::from(self.font_size.millipoints)
            / 16_000.0
    }

    fn windows_caption_height(&self) -> u32 {
        if self.full_screen {
            0
        } else {
            winbar::height(self.window_dpi)
        }
    }

    fn windows_active_tab(&self) -> usize {
        let active = self.app_shell.active_tab_id();
        self.app_shell
            .active_workspace()
            .tabs()
            .iter()
            .position(|t| t.id() == active)
            .unwrap_or_default()
    }

    fn windows_layout(&self) -> winbar::Layout {
        winbar::Layout::new(
            self.frame_width,
            self.window_dpi,
            self.app_shell.active_workspace().tabs().len(),
            self.windows_active_tab(),
            self.windows_frame.first_tab,
        )
    }

    fn windows_bar(&self) -> winbar::Bar {
        let layout = self.windows_layout();
        let tabs = self
            .app_shell
            .active_workspace()
            .tabs()
            .iter()
            .skip(layout.first)
            .take(layout.visible)
            .map(|tab| {
                let pane = tab.panes().iter().find(|p| p.id() == tab.active_pane_id());
                let program = pane.map_or("Terminal", |p| pane_launch_display_program(p.launch()));
                let title = tab
                    .title()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        self.pane_title(tab.active_pane_id())
                            .map(|s| compact_terminal_tab_title(&s))
                    })
                    .unwrap_or_else(|| compact_terminal_tab_title(program));
                let icon = match program
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "pwsh.exe" | "powershell.exe" | "pwsh" | "powershell" => {
                        winbar::ShellIcon::PowerShell
                    }
                    "wsl.exe" | "wsl" | "bash.exe" => winbar::ShellIcon::Linux,
                    _ if pane.is_some_and(|p| {
                        matches!(p.launch().domain(), PaneLaunchDomain::Ssh(_))
                    }) =>
                    {
                        winbar::ShellIcon::Remote
                    }
                    _ => winbar::ShellIcon::Console,
                };
                winbar::Tab {
                    title,
                    icon,
                    attention: pane.is_some_and(rterm_core::app_shell::Pane::has_unseen_output),
                }
            })
            .collect();
        let [r, g, b, _] = color_to_rgba(self.background_color, DEFAULT_RENDER_BACKGROUND_RGBA);
        winbar::Bar {
            layout,
            tabs,
            tab_count: self.app_shell.active_workspace().tabs().len(),
            active: self.windows_active_tab(),
            focused: self.window_focused,
            maximized: self.window_maximized,
            hovered: self.windows_frame.hover,
            pressed: self.windows_frame.press.map(|(b, _)| b),
            drop_index: self
                .windows_frame
                .drag_tab
                .and_then(|_| match self.windows_frame.hover {
                    Some(WinButton::Tab(i) | WinButton::CloseTab(i)) => Some(i),
                    _ => None,
                }),
            background: [r, g, b],
        }
    }

    fn windows_popup(&self, state: WinMenuState, count: usize) -> winbar::Popup {
        winbar::Popup::new(
            self.frame_width,
            self.frame_height,
            self.window_dpi,
            state.anchor,
            count,
            state.first,
        )
    }

    fn windows_scroll_thumb(&mut self) -> Option<(WindowSurface, u32, u32)> {
        if self.config_overrides.window_padding.is_some() {
            return None;
        }
        let scrollbar = self.scrollback_scrollbar()?;
        let hovered = self.windows_frame.scroll_hover || self.scrollbar_dragging;
        if !hovered
            && scrollbar.scrollback_offset == 0
            && self.config_overrides.enable_scroll_bar.is_none()
        {
            return None;
        }
        let width = winbar::px(if hovered { 7 } else { 4 }, self.window_dpi);
        let geometry = RenderGeometry::new(
            self.frame_width,
            self.terminal_content_pixel_height(),
            self.cell_width(),
            self.cell_height(),
        );
        let rect =
            rterm_render_cpu::scrollbar_thumb_rect(scrollbar, geometry, width, self.window_dpi);
        let color = scrollbar.thumb_color.unwrap_or(if hovered {
            [155, 155, 155, 255]
        } else {
            [96, 96, 96, 255]
        });
        let key = (width, rect.height, color);
        if self
            .windows_frame
            .thumb
            .as_ref()
            .is_none_or(|(k, _)| *k != key)
        {
            let count = usize::try_from(u64::from(width) * u64::from(rect.height)).ok()?;
            if count > 1_048_576 {
                return None;
            }
            self.windows_frame.thumb = Some((
                key,
                WindowSurface::new(width, rect.height, color.repeat(count).into())?,
            ));
        }
        let x = self
            .frame_width
            .saturating_sub(winbar::px(12, self.window_dpi) + width / 2);
        Some((
            self.windows_frame.thumb.as_ref()?.1.clone(),
            x,
            self.terminal_pixel_top() + rect.y,
        ))
    }

    fn windows_find_layout(&self) -> Option<winbar::FindLayout> {
        if !self.windows_frame.enabled
            || self.higher_level_ui_blocks_pane_surface_mouse()
            || !self.active_ui.search().is_some_and(|s| s.editing)
        {
            return None;
        }
        let mut layout = winbar::FindLayout::new(
            self.frame_width,
            self.frame_height,
            self.windows_caption_height(),
            self.window_dpi,
        );
        if let Some(selected) = self.selection
            && let Some(pane) = self
                .pane_render_layout()
                .panes
                .into_iter()
                .find(|r| r.pane_id == self.app_shell.active_pane_id())
        {
            let place = self.frame_content_placement();
            let top = place.y
                + u32::from(pane.row.saturating_add(selected.anchor.row)) * self.cell_height();
            let end = pane
                .column
                .saturating_add(selected.focus.column)
                .saturating_add(1);
            let right = place.x + u32::from(end) * self.cell_width();
            if top < layout.rect.y + layout.rect.h
                && (right > layout.rect.x || selected.anchor.row != selected.focus.row)
            {
                layout.rect.y = self.frame_height.saturating_sub(layout.rect.h + layout.pad);
            }
        }
        Some(layout)
    }

    fn windows_find_surface(&mut self) -> Option<(WindowSurface, u32, u32)> {
        let layout = self.windows_find_layout()?;
        let search = self.active_ui.search()?;
        let mode = match search.match_type {
            WindowSearchMatchType::CaseSensitive => "Aa",
            WindowSearchMatchType::CaseInsensitive => "aa",
            WindowSearchMatchType::Regex => ".*",
        };
        let mut text = search.query.clone();
        if self.ime_preedit_rendering == NativeImePreeditRendering::Builtin
            && let Some(preedit) = &self.ime_preedit
        {
            text.push_str(preedit);
        }
        let count = if search.query.is_empty() {
            String::new()
        } else if let Some(matches) = self
            .active_ui
            .cached_search_matches(self.runtime.terminal())
        {
            let active = search
                .current
                .and_then(|m| matches.iter().position(|found| *found == m))
                .map_or(0, |i| i + 1);
            format!("{active} / {}", matches.len())
        } else {
            "0 / 0".to_owned()
        };
        let key = winbar::Find {
            layout,
            text: text.replace(['\r', '\n', '\t'], " "),
            count,
            mode,
            hover: self.windows_frame.find_hover,
        };
        let frame = &mut self.windows_frame;
        if frame
            .find_surface
            .as_ref()
            .is_none_or(|(old, _, _)| old != &key)
        {
            frame.find_surface = None;
            let (s, caret) = frame.painter.get_or_insert_with(Box::default).find(&key)?;
            frame.find_surface = Some((key, WindowSurface::new(s.width, s.height, s.rgba)?, caret));
            self.update_ime_cursor_area();
        }
        Some((
            self.windows_frame.find_surface.as_ref()?.1.clone(),
            layout.rect.x,
            layout.rect.y,
        ))
    }

    // One solid device-pixel rule per split, independent of terminal glyph
    // bearings, line spacing and font zoom. Retain the wider cell for dragging.
    fn windows_dividers(&mut self, layers: &mut Vec<(WindowSurface, u32, u32)>) {
        if self.app_shell.active_tab().panes().len() < 2 {
            self.windows_frame.dividers.clear();
            return;
        }
        let layout = self.pane_render_layout();
        let place = self.frame_content_placement();
        let thickness = winbar::px(2, self.window_dpi).max(1);
        let color = self
            .split_color
            .map_or([79, 79, 79, 255], |c| color_to_rgba(c, [79, 79, 79, 255]));
        let (cw, ch) = (self.cell_width(), self.cell_height());
        let bottom = self
            .prompt_strip()
            .map_or(self.frame_height, |s| place.y + u32::from(s.row) * ch);
        let cache = &mut self.windows_frame.dividers;
        let mut used = 0;
        for sep in &layout.separators {
            let mut x = place.x + u32::from(sep.column) * cw;
            let mut y = place.y + u32::from(sep.row) * ch;
            let mut w = u32::from(sep.columns) * cw;
            let mut h = u32::from(sep.rows) * ch;
            if matches!(sep.direction, SplitDirection::Left | SplitDirection::Right) {
                x += w.saturating_sub(thickness) / 2;
                w = w.min(thickness);
            } else {
                y += h.saturating_sub(thickness) / 2;
                h = h.min(thickness);
            }
            h = h.min(bottom.saturating_sub(y));
            let key = (w, h, color);
            if cache.get(used).is_none_or(|(k, _)| *k != key) {
                cache.truncate(used);
                let pixel_count = u64::from(w) * u64::from(h);
                if pixel_count == 0 || pixel_count > 1_048_576 {
                    continue;
                }
                let Ok(count) = usize::try_from(pixel_count) else {
                    continue;
                };
                let Some(surface) = WindowSurface::new(w, h, color.repeat(count).into()) else {
                    continue;
                };
                cache.push((key, surface));
            }
            layers.push((cache[used].1.clone(), x, y));
            used += 1;
        }
        cache.truncate(used);
    }

    fn paint_windows_frame(&mut self, frame: &mut [u8], width: u32) {
        for (surface, x, y) in self.windows_surfaces() {
            surface.paint(frame, width, x, y);
        }
    }

    fn windows_surfaces(&mut self) -> Vec<(WindowSurface, u32, u32)> {
        let mut layers = Vec::new();
        if !self.windows_frame.enabled {
            return layers;
        }
        if !self.full_screen {
            let bar = self.windows_bar();
            let frame = &mut self.windows_frame;
            frame.first_tab = bar.layout.first;
            if frame.bar.as_ref().is_none_or(|(key, _)| key != &bar) {
                let surface = frame.painter.get_or_insert_with(Box::default).bar(&bar);
                frame.bar = surface
                    .and_then(|s| WindowSurface::new(s.width, s.height, s.rgba))
                    .map(|s| (bar, s));
            }
            if let Some((_, surface)) = &frame.bar {
                layers.push((surface.clone(), 0, 0));
            }
        }
        self.windows_dividers(&mut layers);
        if let Some(thumb) = self.windows_scroll_thumb() {
            layers.push(thumb);
        }
        if let Some(find) = self.windows_find_surface() {
            layers.push(find);
        } else {
            self.windows_frame.find_surface = None;
        }
        if let Some(dialog) = self.close_confirmation.as_ref() {
            let kind = WinMenu::Confirm(dialog.label());
            if self.windows_frame.menu.is_none_or(|m| m.kind != kind) {
                let anchor = (
                    self.frame_width
                        .saturating_sub(winbar::px(296, self.window_dpi))
                        / 2,
                    self.frame_height
                        .saturating_sub(winbar::px(80, self.window_dpi))
                        / 2,
                );
                self.windows_frame.menu = Some(WinMenuState {
                    kind,
                    anchor,
                    first: 0,
                    selected: Some(0),
                    pressed: None,
                });
            }
        } else if self
            .windows_frame
            .menu
            .is_some_and(|m| matches!(m.kind, WinMenu::Confirm(_)))
        {
            self.windows_frame.menu = None;
        }
        if let Some(menu) = self.windows_frame.menu {
            let entries = menu.kind.entries();
            let popup = self.windows_popup(menu, entries.len());
            let frame = &mut self.windows_frame;
            if frame
                .menu_surface
                .as_ref()
                .is_none_or(|(k, p, s, _)| (*k, *p, *s) != (menu.kind, popup, menu.selected))
            {
                let items: Vec<_> = entries.iter().map(|(item, _)| *item).collect();
                let surface = frame.painter.get_or_insert_with(Box::default).popup(
                    popup,
                    &items,
                    menu.selected,
                );
                frame.menu_surface = surface
                    .and_then(|s| WindowSurface::new(s.width, s.height, s.rgba))
                    .map(|s| (menu.kind, popup, menu.selected, s));
            }
            if let Some((_, _, _, surface)) = &frame.menu_surface {
                layers.push((surface.clone(), popup.rect.x, popup.rect.y));
            }
        }
        layers
    }
}
