use super::*;

fn desktop(dpi: u32) -> Box<NativeWindowApp> {
    let mut app = NativeWindowApp::new_with_workspace_class_position_and_osc52_policy(
        None,
        Osc52Policy::default(),
        PtyCommand::new("cmd.exe"),
        None,
        None,
        None,
    );
    app.apply_config_overrides_silently(NativeConfigSnapshot::default());
    app.configure_windows_frame(true);
    assert!(app.windows_frame.enabled);
    app.apply_window_scale_factor(f64::from(dpi) / 96.);
    let size = app.initial_frame_size();
    app.frame_width = size.width;
    app.frame_height = size.height;
    app.window_focused = true;
    app.runtime.resize(TerminalSize::new(120, 30));
    app.refresh_snapshot();
    app
}

#[test]
fn windows_native_frame_inverts_dpi_grid_and_keeps_custom_settings() {
    for dpi in [96, 120, 144, 192] {
        let mut app = desktop(dpi);
        let grid = TerminalSize::new(120, 30);
        assert_eq!(
            app.terminal_grid_for_frame(app.frame_width, app.frame_height),
            grid
        );
        assert_eq!(app.terminal_frame_row_offset(), 0);
        let place = app.frame_content_placement();
        assert_eq!(place.y, winbar::px(48, dpi));
        assert_eq!(
            app.window_mouse_cell(PhysicalPosition::new(place.x.into(), place.y.into())),
            Some((0, 0))
        );
        assert_eq!(
            app.window_mouse_cell(PhysicalPosition::new(
                place.x.into(),
                f64::from(place.y) - 1.
            )),
            None
        );
        if dpi == 96 {
            assert_eq!((app.frame_width, app.frame_height), (1113, 626));
        }
        app.font_size_scale = 1.5;
        assert_eq!(app.windows_caption_height(), winbar::height(dpi));
        let size = app.frame_size_for_terminal_size(grid);
        assert_eq!(app.terminal_grid_for_frame(size.width, size.height), grid);
        app.full_screen = true;
        assert_eq!(app.windows_caption_height(), 0);
        assert!(app.windows_surfaces().is_empty());
        assert_eq!(
            app.frame_size_for_terminal_size(grid).height + winbar::height(dpi),
            size.height
        );
    }
    let mut app = desktop(96);
    let mut cfg = NativeConfigSnapshot::default();
    cfg.initial_cols = Some(97);
    cfg.initial_rows = Some(25);
    cfg.background_color = Some(Color::Rgb(19, 20, 21));
    cfg.font_size = Some(NativeFontSize::from_millipoints(18_000));
    app.apply_config_overrides_silently(cfg);
    app.configure_windows_frame(true);
    let size = app.initial_frame_size();
    assert_eq!(
        app.terminal_grid_for_frame(size.width, size.height),
        TerminalSize::new(97, 25)
    );
    assert_eq!(app.background_color, Color::Rgb(19, 20, 21));
    assert_eq!(app.font_size.millipoints, 18_000);
    let saved = |w: u32| {
        serde_json::from_value::<native_window_geometry::Geometry>(
            serde_json::json!({"x":392,"y":293,"width":w,"height":587,"scale":1}),
        )
        .unwrap()
    };
    let upgraded = serde_json::to_value(saved(828).upgrade_legacy_default()).unwrap();
    assert_eq!(upgraded["width"].as_f64(), Some(1113.0));
    assert_eq!(upgraded["height"].as_f64(), Some(626.0));
    assert_eq!(upgraded["x"].as_f64(), Some(392.0));
    assert_eq!(saved(829).upgrade_legacy_default(), saved(829));
}

fn mouse(app: &mut NativeWindowApp, x: f64, y: f64, state: ElementState, button: MouseButton) {
    app.handle_cursor_moved(PhysicalPosition::new(x, y))
        .unwrap();
    assert!(app.handle_mouse_input(state, button).unwrap());
}
fn click(app: &mut NativeWindowApp, x: f64, y: f64, button: MouseButton) {
    mouse(app, x, y, ElementState::Pressed, button);
    mouse(app, x, y, ElementState::Released, button);
}

#[test]
fn windows_native_frame_buttons_menu_and_drag_dispatch_real_actions() {
    let mut app = desktop(96);
    let left = MouseButton::Left;
    let size = PhysicalSize::new(app.frame_width, app.frame_height);
    assert_eq!(
        windows_resize_edge(size, 96, PhysicalPosition::new(1., 1.)),
        Some(WinResize::NorthWest)
    );
    assert_eq!(
        windows_resize_edge(size, 96, PhysicalPosition::new(1112., 625.)),
        Some(WinResize::SouthEast)
    );
    assert_eq!(
        windows_resize_edge(size, 96, PhysicalPosition::new(100., 200.)),
        None
    );
    let first = app.app_shell.active_tab_id();
    click(&mut app, 265., 22., left);
    assert_eq!(app.app_shell.active_workspace().tabs().len(), 2);
    let second = app.app_shell.active_tab_id();
    assert_ne!(first, second);
    mouse(&mut app, 72., 25., ElementState::Pressed, left);
    mouse(&mut app, 300., 23., ElementState::Released, left);
    assert_eq!(app.app_shell.active_workspace().tabs()[1].id(), first);
    click(&mut app, 80., 22., MouseButton::Right);
    assert!(matches!(app.windows_frame.menu.unwrap().kind,WinMenu::Tab(t) if t==second));
    app.windows_menu_key(&Key::Named(NamedKey::Escape));
    assert!(app.windows_frame.menu.is_none());
    click(&mut app, 536., 24., left);
    assert!(matches!(
        app.windows_frame.menu.unwrap().kind,
        WinMenu::Launch
    ));
    click(&mut app, 900., 190., left);
    assert!(app.windows_frame.menu.is_none());
    app.windows_show_launch_menu(true);
    app.windows_menu_key(&Key::Named(NamedKey::End));
    app.windows_menu_key(&Key::Named(NamedKey::ArrowUp));
    app.windows_menu_key(&Key::Named(NamedKey::Enter));
    assert!(matches!(
        app.windows_frame.menu.unwrap().kind,
        WinMenu::Settings
    ));
    let scale = app.font_size_scale;
    app.windows_menu_key(&Key::Named(NamedKey::Enter));
    assert!(app.font_size_scale > scale);
    assert_eq!(
        (app.frame_width, app.frame_height),
        (size.width, size.height)
    );
    click(&mut app, 1044., 20., left);
    assert!(app.window_maximized);
    click(&mut app, 1044., 20., left);
    assert!(!app.window_maximized);
    mouse(&mut app, 1090., 19., ElementState::Pressed, left);
    mouse(&mut app, 990., 19., ElementState::Released, left);
    assert!(!app.window_close_requested);
    app.window_close_confirmation = NativeWindowCloseConfirmation::NeverPrompt;
    click(&mut app, 77., 24., MouseButton::Middle);
    assert_eq!(app.app_shell.active_workspace().tabs().len(), 1);
    click(&mut app, 1090., 18., left);
    assert!(app.window_close_requested);
}

#[test]
fn windows_native_frame_clipboard_scroll_and_popup_do_not_steal_pty_input() {
    let mut app = desktop(96);
    let copies = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&copies);
    app.clipboard_writer = Box::new(move |s| {
        sink.lock().unwrap().push(s.to_owned());
        true
    });
    app.primary_selection_writer = Box::new(|_| true);
    app.handle_pty_output(b"hello world").unwrap();
    mouse(&mut app, 9., 51., ElementState::Pressed, MouseButton::Left);
    mouse(
        &mut app,
        48.,
        51.,
        ElementState::Released,
        MouseButton::Left,
    );
    assert_eq!(app.selected_text().as_deref(), Some("hello"));
    app.modifiers = ModifiersState::CONTROL;
    app.handle_keyboard_input_event(
        &Key::Character("c".into()),
        PhysicalKey::Code(WinitKeyCode::KeyC),
        Some("\x03"),
        ElementState::Pressed,
        KittyKeyEventKind::Press,
    )
    .unwrap();
    assert!(app.selected_text().is_none());
    assert_eq!(copies.lock().unwrap().last().unwrap(), "hello");
    app.modifiers = ModifiersState::empty();
    app.handle_pty_output(&b"sample\r\n".repeat(80)).unwrap();
    assert!(app.scrollback_scrollbar().is_some());
    assert!(app.grid_scrollbar().is_none());
    assert!(!app.scrollbar_hit_test(PhysicalPosition::new(1084., 80.)));
    assert!(app.scrollbar_hit_test(PhysicalPosition::new(1101., 80.)));
    click(&mut app, 1101., 80., MouseButton::Left);
    assert!(app.current_scrollback_offset() > 0);
    assert!(app.windows_scroll_thumb().is_some());
    app.enter_close_confirmation_mode(WindowCloseTarget::Window);
    assert!(app.windows_surfaces().len() >= 2);
    app.windows_menu_key(&Key::Named(NamedKey::Escape));
    assert!(app.close_confirmation.is_none());
    assert!(!app.window_close_requested);
}

#[test]
fn windows_native_frame_find_tracks_ime_and_avoids_selected_text() {
    for dpi in [96, 120, 144, 192] {
        let mut app = desktop(dpi);
        app.use_ime = true;
        app.handle_pty_output("\x1b[1;101H示例\x1b[16;22H示例".as_bytes())
            .unwrap();
        app.enter_search_mode();
        app.handle_ime_preedit("示");
        app.windows_surfaces();
        let (find, _, caret) = app.windows_frame.find_surface.as_ref().unwrap();
        assert_eq!(find.text, "示");
        assert!(*caret > winbar::px(18, dpi));
        app.handle_ime_commit("示例").unwrap();
        assert_eq!(app.active_ui.search().unwrap().query, "示例");
        let first = app.active_ui.search().unwrap().current.unwrap();
        assert_eq!(
            app.active_ui
                .cached_search_matches(app.runtime.terminal())
                .unwrap()
                .len(),
            2
        );
        let hit = |app: &mut NativeWindowApp, i: u32| {
            let f = app.windows_find_layout().unwrap();
            click(
                app,
                f64::from(f.rect.x + f.buttons_start() + f.button * i + f.button / 2),
                f64::from(f.rect.y + f.rect.h / 2),
                MouseButton::Left,
            );
        };
        hit(&mut app, 1);
        let second = app.active_ui.search().unwrap().current.unwrap();
        assert_ne!(first, second);
        assert!(app.windows_find_layout().unwrap().rect.y > app.frame_height / 2);
        hit(&mut app, 2);
        assert_eq!(app.active_ui.search().unwrap().current, Some(first));
        hit(&mut app, 0);
        assert_eq!(
            app.active_ui.search().unwrap().match_type,
            WindowSearchMatchType::CaseInsensitive
        );
        hit(&mut app, 3);
        assert!(app.active_ui.search().is_none());
        assert_eq!(app.runtime.terminal().cursor(), (15, 25));
    }
}

#[test]
fn windows_native_frame_split_zoom_and_stale_tab_close() {
    let mut app = desktop(96);
    let first = app.app_shell.active_pane_id();
    let press = |app: &mut NativeWindowApp, key: Key, code: WinitKeyCode, mods: ModifiersState| {
        app.modifiers = mods;
        let code = PhysicalKey::Code(code);
        app.handle_keyboard_input_event(
            &key,
            code,
            None,
            ElementState::Pressed,
            KittyKeyEventKind::Press,
        )
        .unwrap();
        app.handle_keyboard_input_event(
            &key,
            code,
            None,
            ElementState::Released,
            KittyKeyEventKind::Release,
        )
        .unwrap();
        app.modifiers = ModifiersState::empty();
    };
    press(
        &mut app,
        Key::Character("+".into()),
        WinitKeyCode::Equal,
        ModifiersState::ALT | ModifiersState::SHIFT,
    );
    assert_eq!(app.app_shell.active_tab().panes().len(), 2);
    assert_ne!(app.app_shell.active_pane_id(), first);
    press(
        &mut app,
        Key::Named(NamedKey::ArrowLeft),
        WinitKeyCode::ArrowLeft,
        ModifiersState::ALT,
    );
    assert_eq!(app.app_shell.active_pane_id(), first);
    app.window_close_confirmation = NativeWindowCloseConfirmation::NeverPrompt;
    press(
        &mut app,
        Key::Character("W".into()),
        WinitKeyCode::KeyW,
        ModifiersState::CONTROL | ModifiersState::SHIFT,
    );
    assert_eq!(app.app_shell.active_tab().panes().len(), 1);
    assert!(!app.window_close_requested);
    app.modifiers = ModifiersState::CONTROL;
    app.handle_cursor_moved(PhysicalPosition::new(180., 110.))
        .unwrap();
    app.handle_window_mouse_wheel(MouseScrollDelta::LineDelta(0., 1.))
        .unwrap();
    assert!(app.font_size_scale > 1.);
    assert_eq!(app.windows_caption_height(), 40);
    press(
        &mut app,
        Key::Character("0".into()),
        WinitKeyCode::Digit0,
        ModifiersState::CONTROL,
    );
    assert!((app.font_size_scale - 1.).abs() < f64::EPSILON);
    let old_tab = app.app_shell.active_tab_id();
    app.dispatch_app_action(AppAction::NewTab { launch: None })
        .unwrap();
    let new_tab = app.app_shell.active_tab_id();
    mouse(
        &mut app,
        232.,
        23.,
        ElementState::Pressed,
        MouseButton::Left,
    );
    app.windows_close_tab(old_tab);
    mouse(
        &mut app,
        232.,
        23.,
        ElementState::Released,
        MouseButton::Left,
    );
    assert_eq!(app.app_shell.active_tab_id(), new_tab);
    assert!(!app.window_close_requested);
    press(
        &mut app,
        Key::Named(NamedKey::F11),
        WinitKeyCode::F11,
        ModifiersState::empty(),
    );
    assert!(app.full_screen);
    assert_eq!(app.windows_caption_height(), 0);
    assert_eq!(app.frame_content_placement().y, 8);
    assert!(app.windows_surfaces().is_empty());
    press(
        &mut app,
        Key::Named(NamedKey::F11),
        WinitKeyCode::F11,
        ModifiersState::empty(),
    );
    assert_eq!(app.frame_content_placement().y, 48);
    press(
        &mut app,
        Key::Character("T".into()),
        WinitKeyCode::KeyT,
        ModifiersState::CONTROL | ModifiersState::SHIFT,
    );
    assert_eq!(app.app_shell.active_workspace().tabs().len(), 2);
}

#[test]
fn windows_native_frame_gpu_and_cpu_share_the_caption_surface() {
    use crate::platform_fonts::{PlatformFontRepository, production_font_catalog_mode};
    use crate::window_gpu::{bundled_emergency_font_config, prepare_gpu_text_frame};
    use rterm_render_wgpu::gpu::{GpuContext, GpuContextOptions, GpuLayerRenderer, GpuTextConfig};
    let mut app = desktop(96);
    app.handle_pty_output(concat!(
        "\x1b]0;devbox\x07\x1b[2;3H\x1b[1m>_ OpenAI Codex \x1b[22;2m(v0.177.3)\x1b[0m",
        "\x1b[3;3H\x1b[2m ~\x1b[0m",
        "\x1b[4;3H\x1b[2mworkspace:\x1b[0m \x1b[95mR-Term\x1b[0m",
        "\x1b[27;1H\x1b[33m›\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m",
        "\x1b[29;3H\x1b[38;2;39;169;255mRust workspace\x1b[0m · \x1b[92m~\x1b[0m",
        "\x1b[30;3Hctrl+c \x1b[2mcopy · \x1b[0menter \x1b[2mcopy & follow · \x1b[0mesc \x1b[2mclear\x1b[0m\x1b[27;3H"
    ).as_bytes()).unwrap();
    let context =
        pollster::block_on(GpuContext::new_headless(GpuContextOptions::default())).unwrap();
    let mut repository = PlatformFontRepository::production_index();
    let catalog = repository
        .build_catalog(production_font_catalog_mode())
        .unwrap();
    let mut renderer = GpuLayerRenderer::new_headless(&context, 4 * 1024 * 1024).unwrap();
    renderer
        .enable_text(
            catalog,
            bundled_emergency_font_config(),
            GpuTextConfig::new(
                4 * 1024 * 1024,
                rterm_fonts::RasterCacheConfig::new(4 * 1024 * 1024),
            ),
        )
        .unwrap();
    for name in [
        "single",
        "selection",
        "menu",
        "find",
        "confirm",
        "tabs",
        "split",
        "editor",
        "zoom",
        "compact",
        "hidpi",
    ] {
        match name {
            "selection" => {
                app.clipboard_writer = Box::new(|_| true);
                app.primary_selection_writer = Box::new(|_| true);
                mouse(&mut app, 27., 73., ElementState::Pressed, MouseButton::Left);
                mouse(
                    &mut app,
                    180.,
                    113.,
                    ElementState::Released,
                    MouseButton::Left,
                );
                assert!(app.selected_text().unwrap().contains("OpenAI"));
            }
            "menu" => {
                app.clear_selection();
                app.windows_show_launch_menu(true);
            }
            "find" => {
                app.windows_menu_dismiss();
                app.enter_search_mode();
                app.update_search_query("Codex");
                assert!(app.search_overlay_cells().is_empty());
            }
            "confirm" => {
                app.exit_search_mode();
                app.enter_close_confirmation_mode(WindowCloseTarget::Window);
            }
            "tabs" => {
                app.windows_menu_dismiss();
                app.dispatch_app_action(AppAction::NewTab {
                    launch: Some(PaneLaunch::local("powershell.exe")),
                })
                .unwrap();
                app.handle_pty_output(
                    "\x1b]0;PowerShell · 本地会话\x07PS C:\\Users\\developer> ".as_bytes(),
                )
                .unwrap();
            }
            "split" => {
                app.command_palette_apply_command(WindowCommand::SplitRight)
                    .unwrap();
                app.handle_pty_output(b"C:\\Users\\developer> ").unwrap();
            }
            "editor" => {
                app.enter_command_line();
                app.insert_prompt_text("cargo test --locked");
            }
            "zoom" => {
                app.handle_prompt_input_line_key(
                    &Key::Named(NamedKey::Escape),
                    ModifiersState::empty(),
                );
                app.command_palette_apply_command(WindowCommand::IncreaseFontSize)
                    .unwrap();
            }
            "compact" => {
                app.handle_window_resize(PhysicalSize::new(480, 300))
                    .unwrap();
                for index in 3..=7 {
                    app.dispatch_app_action(AppAction::NewTab { launch: None })
                        .unwrap();
                    let line = format!("\x1b]0;本地终端 {index}\x07C:\\Users\\developer> ");
                    app.handle_pty_output(line.as_bytes()).unwrap();
                }
                let bar = app.windows_bar();
                assert!(bar.layout.first > 0);
                assert_eq!(bar.tabs.len(), bar.layout.visible);
                assert!(bar.layout.rect(WinButton::Tab(bar.active)).is_some());
            }
            "hidpi" => {
                app = desktop(120);
                app.handle_pty_output("\x1b]0;R-Term · 本地会话\x07\x1b[2;3H\x1b[1mR-Term\x1b[0m  ·  Windows  \x1b[2m125%\x1b[0m\x1b[4;3H中文输入与终端输出\x1b[6;3HC:\\Users\\developer> ".as_bytes()).unwrap();
                assert_eq!(app.windows_caption_height(), 50);
            }
            _ => (),
        }
        let snapshot = app.render_snapshot();
        let geo = app.frame_render_geometry(app.render_geometry(), app.frame_content_placement());
        if name == "tabs" {
            assert!(
                snapshot.iter_cells().all(|c| c.row == 0 || c.ch == ' '),
                "old tab text leaked into a fresh session"
            );
        }
        let mut graph = app.renderer.prepare_gpu_frame(
            &snapshot,
            geo,
            app.grid_scrollbar(),
            app.terminal_frame_row_offset(),
        );
        let layers = app.windows_surfaces();
        assert_eq!(
            layers.len(),
            if matches!(name, "single" | "selection" | "tabs" | "compact" | "hidpi") {
                1
            } else {
                2
            },
            "layers: {name}"
        );
        let mut cpu = vec![0; (geo.target_width * geo.target_height * 4) as usize];
        for (surface, x, y) in layers {
            graph.push_window_surface(&surface, x, y);
            surface.paint(&mut cpu, geo.target_width, x, y);
        }
        prepare_gpu_text_frame(
            &mut repository,
            &mut renderer,
            &snapshot,
            geo,
            &[],
            &app.renderer.text_paint_config(),
            app.gpu_dpi_scale(),
            1.,
        )
        .unwrap();
        let pixels = renderer
            .render_headless_rgba8(&graph, Duration::from_secs(5))
            .unwrap();
        if let Some(dir) = std::env::var_os("RTERM_WINDOWS_FRAME_OUTPUT") {
            image::save_buffer(
                Path::new(&dir).join(format!("{name}.png")),
                &pixels,
                geo.target_width,
                geo.target_height,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        let strip_bytes = (geo.target_width * app.windows_caption_height() * 4) as usize;
        assert!(
            cpu[..strip_bytes]
                .iter()
                .zip(&pixels)
                .all(|(a, b)| a.abs_diff(*b) <= 1),
            "CPU/GPU strip mismatch ({name})"
        );
        assert_eq!(&pixels[..4], &[45, 45, 45, 255]);
        if name == "find" {
            let body = &pixels[strip_bytes..];
            assert!(
                body.chunks_exact(4).any(|c| c == [94, 75, 30, 255]),
                "secondary match"
            );
            assert!(
                body.chunks_exact(4).any(|c| c == [204, 204, 204, 255]),
                "active match"
            );
        }
        if name == "selection" {
            let gap = (71 * 1113 + 48) * 4;
            assert_eq!(
                &pixels[gap..gap + 4],
                &[204, 204, 204, 255],
                "space between selected words"
            );
        }
        if name == "split" {
            assert!(!app.pane_render_layout().desktop_headers);
            assert!(app.pane_render_layout().panes.iter().all(|r| r.rows == 30));
            let rule = (48 * 1113 + 543) * 4;
            assert_eq!(&pixels[rule..rule + 4], &[79, 79, 79, 255]);
        }
        assert!(pixels[strip_bytes..].chunks_exact(4).any(|c| c[0] > 150));
        if name == "single" {
            let dim_row = &pixels[(48 + 3 * 19) * 1113 * 4..(48 + 4 * 19) * 1113 * 4];
            let max_grey = dim_row
                .chunks_exact(4)
                .filter(|c| c[0] == c[1] && c[1] == c[2])
                .map(|c| c[0])
                .max()
                .unwrap();
            assert!(
                (92..=104).contains(&max_grey),
                "dim text must not be converted to linear RGB twice, got {max_grey}"
            );
        }
    }
}
