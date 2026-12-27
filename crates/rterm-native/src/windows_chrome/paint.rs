//! Small cached RGBA surfaces, rasterized at device resolution. Never render
//! captions with the terminal font, character grid or terminal ANSI attributes.
#![allow(
    clippy::many_single_char_names, // x, y, w, h, r and s in device-pixel geometry
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
use super::{Bar, Button, Entry, Find, FindButton, Popup, ShellIcon};
use cosmic_text::{
    Attrs, Buffer, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping,
    SwashCache, Weight, Wrap, fontdb,
};
use std::{path::PathBuf, sync::Arc};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

type Rgb = [u8; 3];
const WHITE: Rgb = [246, 246, 246];
const MUTED: Rgb = [190, 190, 190];
const ACCENT: Rgb = [103, 204, 255];

pub struct Surface {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

struct Canvas {
    image: Pixmap,
    scale: f32,
}

fn ink(rgb: Rgb) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(rgb[0], rgb[1], rgb[2], 255);
    p
}

impl Canvas {
    fn new(w: u32, h: u32, scale: f32) -> Option<Self> {
        if u64::from(w) * u64::from(h) > 4_194_304 {
            return None;
        }
        Some(Self {
            image: Pixmap::new(w, h)?,
            scale,
        })
    }
    fn finish(self) -> Surface {
        let width = self.image.width();
        let height = self.image.height();
        let mut bytes = self.image.take();
        for pixel in bytes.chunks_exact_mut(4) {
            let a = u32::from(pixel[3]);
            if a > 0 && a < 255 {
                for v in &mut pixel[..3] {
                    *v = ((u32::from(*v) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Surface {
            width,
            height,
            rgba: bytes.into(),
        }
    }
    fn fill(&mut self, p: PathBuilder, color: Rgb) {
        if let Some(path) = p.finish() {
            self.image.fill_path(
                &path,
                &ink(color),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgb) {
        if w <= 0. || h <= 0. {
            return;
        }
        let r = r.min(w / 2.).min(h / 2.);
        let mut p = PathBuilder::new();
        p.move_to(x + r, y);
        p.line_to(x + w - r, y);
        p.quad_to(x + w, y, x + w, y + r);
        p.line_to(x + w, y + h - r);
        p.quad_to(x + w, y + h, x + w - r, y + h);
        p.line_to(x + r, y + h);
        p.quad_to(x, y + h, x, y + h - r);
        p.line_to(x, y + r);
        p.quad_to(x, y, x + r, y);
        p.close();
        self.fill(p, color);
    }
    fn line(&mut self, points: &[(f32, f32)], weight: f32, color: Rgb) {
        let mut p = PathBuilder::new();
        p.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            p.line_to(x, y);
        }
        if let Some(path) = p.finish() {
            self.image.stroke_path(
                &path,
                &ink(color),
                &Stroke {
                    width: weight,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
        }
    }
    fn icon(&mut self, x: f32, y: f32, size: f32, kind: ShellIcon) {
        let u = size / 16.;
        let bg = match kind {
            ShellIcon::PowerShell => [30, 96, 177],
            ShellIcon::Remote => [11, 111, 112],
            ShellIcon::Linux => [109, 56, 122],
            ShellIcon::Console => [21, 22, 24],
        };
        self.rect(x, y + 1.5 * u, size, 13. * u, 2. * u, [160, 165, 169]);
        self.rect(x + u, y + 2.5 * u, 14. * u, 11. * u, u, bg);
        self.rect(x + u, y + 2.5 * u, 14. * u, 1.6 * u, 0., [128, 151, 197]);
        self.line(
            &[
                (x + 3. * u, y + 6. * u),
                (x + 6. * u, y + 8.5 * u),
                (x + 3. * u, y + 11. * u),
            ],
            1.15 * u,
            WHITE,
        );
        self.rect(x + 7. * u, y + 10. * u, 5. * u, u, 0., WHITE);
    }
    fn symbol(&mut self, b: Button, x: f32, y: f32, color: Rgb, maximized: bool) {
        let s = self.scale;
        let t = s.round().max(1.);
        let center = |v: f32| (v - t * 0.5).round() + t * 0.5;
        let (x, y) = (center(x), center(y));
        let r = (5. * s).round();
        match b {
            Button::Minimize => self.line(&[(x - r, y), (x + r, y)], t, color),
            Button::Maximize => {
                if maximized {
                    let a = (2. * s).round();
                    self.line(
                        &[
                            (x - r + a, y - r + a),
                            (x - r + a, y - r),
                            (x + r, y - r),
                            (x + r, y + r - a),
                            (x + r - a, y + r - a),
                        ],
                        t,
                        color,
                    );
                    self.line(
                        &[
                            (x - r, y - r + a),
                            (x + r - a, y - r + a),
                            (x + r - a, y + r),
                            (x - r, y + r),
                            (x - r, y - r + a),
                        ],
                        t,
                        color,
                    );
                } else {
                    self.line(
                        &[
                            (x - r, y - r),
                            (x + r, y - r),
                            (x + r, y + r),
                            (x - r, y + r),
                            (x - r, y - r),
                        ],
                        t,
                        color,
                    );
                }
            }
            Button::Close | Button::CloseTab(_) => {
                let d = if b == Button::Close {
                    r
                } else {
                    (4. * s).round()
                };
                self.line(&[(x - d, y - d), (x + d, y + d)], s, color);
                self.line(&[(x + d, y - d), (x - d, y + d)], s, color);
            }
            Button::NewTab => {
                self.line(&[(x - r, y), (x + r, y)], t, color);
                self.line(&[(x, y - r), (x, y + r)], t, color);
            }
            Button::Dropdown => self.line(
                &[
                    (x - 4. * s, y - 1.8 * s),
                    (x, y + 2.1 * s),
                    (x + 4. * s, y - 1.8 * s),
                ],
                s,
                color,
            ),
            Button::Next | Button::Previous => {
                let d = if b == Button::Next { 2. * s } else { -2. * s };
                self.line(
                    &[(x - d, y - 4. * s), (x + d, y), (x - d, y + 4. * s)],
                    s,
                    color,
                );
            }
            _ => (),
        }
    }
}

#[must_use]
pub fn app_icon(size: u32) -> Option<Vec<u8>> {
    let mut c = Canvas::new(size, size, 1.)?;
    c.icon(0., 0., size as f32, ShellIcon::Console);
    Some(c.finish().rgba.to_vec())
}

pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    font_dir: PathBuf,
    fallbacks_loaded: bool,
}

impl Default for Painter {
    fn default() -> Self {
        let dir = std::env::var_os("WINDIR")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
            .join("Fonts");
        let mut db = fontdb::Database::new();
        for file in ["segoeui.ttf", "seguisb.ttf", "segmdl2.ttf", "tahoma.ttf"] {
            let _ = db.load_font_file(dir.join(file));
        }
        db.set_sans_serif_family("Segoe UI");
        Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            font_dir: dir,
            fallbacks_loaded: false,
        }
    }
}

impl Painter {
    #[allow(clippy::too_many_arguments)]
    fn label(
        &mut self,
        c: &mut Canvas,
        text: &str,
        x: f32,
        cy: f32,
        w: f32,
        size: f32,
        color: Rgb,
        bold: bool,
        icon: bool,
    ) {
        self.draw_label(c, text, x, cy, w, size, color, bold, icon, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_label(
        &mut self,
        c: &mut Canvas,
        text: &str,
        x: f32,
        cy: f32,
        w: f32,
        size: f32,
        color: Rgb,
        bold: bool,
        icon: bool,
        show_tail: bool,
    ) -> f32 {
        if w < 4. || text.is_empty() {
            return 0.;
        }
        if !icon && !self.fallbacks_loaded && text.chars().any(|ch| u32::from(ch) > 0x2fff) {
            for file in ["msyh.ttc", "meiryo.ttc", "malgun.ttf", "seguiemj.ttf"] {
                let _ = self.fonts.db_mut().load_font_file(self.font_dir.join(file));
            }
            self.fallbacks_loaded = true;
        }
        let s = c.scale;
        let line = (size * 1.55 * s).round();
        let mut buf = Buffer::new_empty(Metrics::new(size * s, line));
        buf.set_size(Some(w), Some(line));
        buf.set_wrap(Wrap::None);
        let line_limit = EllipsizeHeightLimit::Lines(1);
        buf.set_ellipsize(if show_tail {
            Ellipsize::Start(line_limit)
        } else {
            Ellipsize::End(line_limit)
        });
        let attrs = Attrs::new()
            .family(if icon {
                Family::Name("Segoe MDL2 Assets")
            } else {
                Family::SansSerif
            })
            .weight(if bold {
                Weight::SEMIBOLD
            } else {
                Weight::NORMAL
            });
        buf.set_text(text, &attrs, Shaping::Advanced, None);
        let left = x.round() as i32;
        let top = (cy - line * 0.5).round() as i32;
        let width = i32::try_from(c.image.width()).unwrap_or(i32::MAX);
        let height = i32::try_from(c.image.height()).unwrap_or(i32::MAX);
        let data = c.image.data_mut();
        buf.draw(
            &mut self.fonts,
            &mut self.glyphs,
            cosmic_text::Color::rgb(color[0], color[1], color[2]),
            |dx, dy, pw, ph, pixel| {
                let [r, g, b, a] = pixel.as_rgba();
                let pw = i32::try_from(pw).unwrap_or(width);
                let ph = i32::try_from(ph).unwrap_or(height);
                for y in (top + dy).max(0)..(top + dy + ph).min(height) {
                    for x in (left + dx).max(left)..(left + dx + pw).min(width).min(left + w as i32)
                    {
                        let i = ((y * width + x) * 4) as usize;
                        let alpha = u32::from(a);
                        for (d, src) in data[i..i + 3].iter_mut().zip([r, g, b]) {
                            *d = ((u32::from(src) * alpha + u32::from(*d) * (255 - alpha) + 127)
                                / 255) as u8;
                        }
                    }
                }
            },
        );
        buf.layout_runs().next().map_or(0., |run| run.line_w.min(w))
    }

    /// The returned caret x is also the IME candidate anchor.
    #[must_use]
    pub fn find(&mut self, find: &Find) -> Option<(Surface, u32)> {
        let layout = find.layout;
        let s = layout.dpi as f32 / 96.;
        let mut c = Canvas::new(layout.rect.w, layout.rect.h, s)?;
        let (w, h) = (layout.rect.w as f32, layout.rect.h as f32);
        let cy = h / 2.;
        let x = layout.buttons_start() as f32;
        let size = layout.button as f32;
        let edge = layout.pad as f32;
        c.rect(0., 0., w, h, 9. * s, [76, 76, 76]);
        c.rect(1., 1., w - 2., h - 2., 8. * s, [39, 39, 39]);
        c.rect(
            edge,
            edge,
            x - 2. * edge,
            h - 2. * edge,
            4. * s,
            [26, 26, 26],
        );
        c.rect(
            edge,
            h - edge - 2. * s,
            x - 2. * edge,
            2. * s,
            s,
            [96, 205, 255],
        );
        let field = 18. * s;
        let status = if find.count.is_empty() {
            0.
        } else {
            (58. * s).min(x * 0.32)
        };
        let available = x - status - field - 20. * s;
        let offset = if find.text.is_empty() {
            self.label(
                &mut c,
                "Find",
                field + 3. * s,
                cy,
                available,
                13.,
                MUTED,
                false,
                false,
            );
            0.
        } else {
            self.draw_label(
                &mut c, &find.text, field, cy, available, 13., WHITE, false, false, true,
            )
        };
        let caret = (field + offset).round();
        c.rect(caret, cy - 8. * s, s, 16. * s, 0., WHITE);
        self.label(
            &mut c,
            &find.count,
            x - status - edge,
            cy,
            status - 4. * s,
            12.,
            MUTED,
            false,
            false,
        );
        for (i, (button, text)) in [
            (FindButton::MatchMode, find.mode),
            (FindButton::Previous, "\u{e70e}"),
            (FindButton::Next, "\u{e70d}"),
            (FindButton::Close, "\u{e711}"),
        ]
        .into_iter()
        .enumerate()
        {
            let left = x + i as f32 * size;
            if find.hover == Some(button) {
                c.rect(left, edge, size, h - 2. * edge, 4. * s, [65, 65, 65]);
            }
            let icon = i != 0;
            let inset = (size - if icon { 12. } else { 17. } * s) / 2.;
            self.label(
                &mut c,
                text,
                left + inset,
                cy,
                size - inset,
                if icon { 12. } else { 13. },
                if icon { WHITE } else { [96, 205, 255] },
                !icon,
                icon,
            );
        }
        Some((c.finish(), caret as u32))
    }

    #[must_use]
    pub fn bar(&mut self, bar: &Bar) -> Option<Surface> {
        let layout = &bar.layout;
        let s = layout.dpi as f32 / 96.;
        let mut c = Canvas::new(layout.width, layout.height, s)?;
        let base = if bar.focused {
            [45, 45, 45]
        } else {
            [40, 40, 40]
        };
        c.image
            .fill(tiny_skia::Color::from_rgba8(base[0], base[1], base[2], 255));
        for &(button, rect) in &layout.targets {
            let (x, y, w, h) = (rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32);
            let (cx, cy) = (x + w * 0.5, y + h * 0.5);
            let hovered = bar.hovered == Some(button);
            let pressed = bar.pressed == Some(button) && hovered;
            let fg = if bar.focused || hovered { WHITE } else { MUTED };
            if let Button::Tab(i) = button {
                let tab = bar.tabs.get(i.checked_sub(layout.first)?)?;
                let active = bar.active == i;
                if active || hovered || bar.hovered == Some(Button::CloseTab(i)) {
                    let r = (8. * s).min(w / 3.);
                    let mut p = PathBuilder::new();
                    p.move_to(x, y + h);
                    p.line_to(x, y + r);
                    p.quad_to(x, y, x + r, y);
                    p.line_to(x + w - r, y);
                    p.quad_to(x + w, y, x + w, y + r);
                    p.line_to(x + w, y + h);
                    p.close();
                    c.fill(p, if active { bar.background } else { [61, 61, 61] });
                } else if bar.active != i + 1 {
                    c.rect(x + w - 1., cy - 8. * s, 1., 16. * s, 0., [72, 72, 72]);
                }
                if w >= 32. * s {
                    c.icon(x + 9. * s, cy - 8. * s, 16. * s, tab.icon);
                    self.label(
                        &mut c,
                        &tab.title,
                        x + 34. * s,
                        cy,
                        w - 68. * s,
                        12.,
                        if active { fg } else { MUTED },
                        active,
                        false,
                    );
                }
                if tab.attention && !active {
                    c.rect(x + 10. * s, y + h - 3. * s, w - 20. * s, 2. * s, s, ACCENT);
                }
                if bar.drop_index == Some(i) && !active {
                    c.rect(
                        if i < bar.active { x } else { x + w - 2. * s },
                        y,
                        2. * s,
                        h,
                        0.,
                        ACCENT,
                    );
                }
                continue;
            }
            if button == Button::Dropdown {
                c.rect(x, cy - 10. * s, 1., 20. * s, 0., [62, 62, 62]);
            }
            if matches!(button, Button::Previous) && layout.first == 0
                || matches!(button, Button::Next) && layout.first + layout.visible == bar.tab_count
            {
                c.symbol(button, cx, cy, [102, 102, 102], false);
                continue;
            }
            if hovered {
                let bg = match (button, pressed) {
                    (Button::Close, true) => [166, 21, 31],
                    (Button::Close, false) => [196, 43, 28],
                    (_, true) => [85, 85, 85],
                    _ => [66, 66, 66],
                };
                if matches!(button, Button::Close | Button::Minimize | Button::Maximize) {
                    c.rect(x, y, w, h, 0., bg);
                } else {
                    let r = (12. * s).min(w * 0.5);
                    c.rect(cx - r, cy - r, r * 2., r * 2., 4. * s, bg);
                }
            }
            c.symbol(button, cx, cy, fg, bar.maximized);
        }
        Some(c.finish())
    }

    #[must_use]
    pub fn popup(
        &mut self,
        layout: Popup,
        entries: &[Entry],
        selected: Option<usize>,
    ) -> Option<Surface> {
        let s = layout.dpi as f32 / 96.;
        let mut c = Canvas::new(layout.rect.w, layout.rect.h, s)?;
        let (w, h) = (layout.rect.w as f32, layout.rect.h as f32);
        c.rect(0., 0., w, h, 9. * s, [72, 72, 72]);
        c.rect(1., 1., w - 2., h - 2., 8. * s, [40, 40, 40]);
        for (offset, entry) in entries
            .iter()
            .skip(layout.first)
            .take(layout.visible)
            .enumerate()
        {
            let y = layout.pad as f32 + (offset as f32) * layout.row as f32;
            let cy = y + layout.row as f32 / 2.;
            if entry.separator && offset > 0 {
                c.rect(10. * s, y - 1., w - 20. * s, 1., 0., [65, 65, 65]);
            }
            if Some(layout.first + offset) == selected {
                c.rect(
                    5. * s,
                    y + s,
                    w - 10. * s,
                    layout.row as f32 - 2. * s,
                    5. * s,
                    [61, 61, 61],
                );
            }
            self.label(
                &mut c,
                entry.icon,
                16. * s,
                cy,
                22. * s,
                14.,
                MUTED,
                false,
                true,
            );
            let key_space = if entry.shortcut.is_empty() || w < 260. * s {
                0.
            } else {
                101. * s
            };
            self.label(
                &mut c,
                entry.label,
                44. * s,
                cy,
                w - 54. * s - key_space,
                13.,
                WHITE,
                false,
                false,
            );
            if key_space > 0. {
                self.label(
                    &mut c,
                    entry.shortcut,
                    w - key_space,
                    cy,
                    key_space - 8. * s,
                    12.,
                    MUTED,
                    false,
                    false,
                );
            }
        }
        Some(c.finish())
    }
}
