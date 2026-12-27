//! Physical-pixel Windows title strip. The painter and input router consume the
//! same rectangles, even at fractional scale and when the tab strip overflows.
mod paint;
mod snap;
pub use snap::set_snap_caption;

pub use paint::{Painter, Surface, app_icon};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    Dropdown,
    Previous,
    Next,
    Minimize,
    Maximize,
    Close,
    Drag,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindButton {
    Field,
    MatchMode,
    Previous,
    Next,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FindLayout {
    pub rect: Rect,
    pub dpi: u32,
    pub button: u32,
    pub pad: u32,
}

impl FindLayout {
    #[must_use]
    pub fn new(width: u32, height: u32, top: u32, dpi: u32) -> Self {
        let pad = px(8, dpi);
        let w = px(444, dpi).min(width.saturating_sub(2 * pad));
        let h = px(48, dpi).min(height.saturating_sub(top));
        let x = width.saturating_sub(w + pad);
        let y = (top + pad).min(height.saturating_sub(h));
        Self {
            rect: Rect { x, y, w, h },
            dpi,
            button: px(32, dpi).min(w / 6).max(1),
            pad,
        }
    }

    #[must_use]
    pub fn buttons_start(self) -> u32 {
        self.rect.w.saturating_sub(self.pad + 4 * self.button)
    }

    #[must_use]
    pub fn at(self, x: f64, y: f64) -> Option<FindButton> {
        if !self.rect.contains(x, y) {
            return None;
        }
        let dx = x - f64::from(self.rect.x + self.buttons_start());
        let dy = y - f64::from(self.rect.y);
        let size = f64::from(self.button);
        Some(
            if dy < f64::from(self.pad)
                || dy >= f64::from(self.rect.h.saturating_sub(self.pad))
                || dx < 0.
            {
                FindButton::Field
            } else if dx < size {
                FindButton::MatchMode
            } else if dx < 2. * size {
                FindButton::Previous
            } else if dx < 3. * size {
                FindButton::Next
            } else if dx < 4. * size {
                FindButton::Close
            } else {
                FindButton::Field
            },
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Find {
    pub layout: FindLayout,
    pub text: String,
    pub count: String,
    pub mode: &'static str,
    pub hover: Option<FindButton>,
}

impl Rect {
    #[must_use]
    pub fn contains(self, x: f64, y: f64) -> bool {
        x >= f64::from(self.x)
            && x < f64::from(self.x + self.w)
            && y >= f64::from(self.y)
            && y < f64::from(self.y + self.h)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub width: u32,
    pub dpi: u32,
    pub height: u32,
    pub first: usize,
    pub visible: usize,
    pub targets: Vec<(Button, Rect)>,
}

#[must_use]
pub fn px(dip: u32, dpi: u32) -> u32 {
    (dip.saturating_mul(dpi.clamp(48, 768)) + 48) / 96
}

#[must_use]
pub fn height(dpi: u32) -> u32 {
    px(40, dpi)
}

impl Layout {
    #[must_use]
    pub fn new(width: u32, dpi: u32, count: usize, active: usize, first: usize) -> Self {
        let height = height(dpi);
        let mut targets = Vec::new();
        let pad = px(8, dpi);
        let caption = caption_width(width, dpi);
        let right = width - 3 * caption;
        let area = right.saturating_sub(pad + px(72, dpi));
        let overflow = area / px(104, dpi) < u32::try_from(count).unwrap_or(u32::MAX);
        let arrow = if overflow && count > 1 && area >= px(110, dpi) {
            px(24, dpi)
        } else {
            0
        };
        let space = area - arrow * 2;
        let visible = count.min((space / px(104, dpi)).max(1) as usize);
        let first = first
            .min(count - visible)
            .min(active)
            .max(active.saturating_add(1).min(count).saturating_sub(visible));
        let tab_width = px(240, dpi).min(space / u32::try_from(visible).unwrap_or(1).max(1));
        let mut x = pad.min(right);
        let mut add = |kind, x: u32, w: u32, top: u32| {
            if w > 0 && x < width {
                targets.push((
                    kind,
                    Rect {
                        x,
                        y: top,
                        w: w.min(width - x),
                        h: height - top,
                    },
                ));
            }
        };
        add(Button::Previous, x, arrow, pad);
        x += arrow;
        for index in first..first + visible {
            add(Button::Tab(index), x, tab_width, pad);
            if tab_width >= px(72, dpi) {
                let close_width = px(32, dpi);
                add(
                    Button::CloseTab(index),
                    x + tab_width - close_width,
                    close_width,
                    pad,
                );
            }
            x += tab_width;
        }
        add(Button::Next, x, arrow, pad);
        x += arrow;
        let plus = px(36, dpi).min(right.saturating_sub(x) / 2);
        add(Button::NewTab, x, plus, pad);
        add(
            Button::Dropdown,
            x + plus,
            px(28, dpi).min(right.saturating_sub(x + plus)),
            pad,
        );
        for (i, button) in [Button::Minimize, Button::Maximize, Button::Close]
            .into_iter()
            .enumerate()
        {
            add(
                button,
                right + u32::try_from(i).unwrap_or_default() * caption,
                caption,
                0,
            );
        }
        Self {
            width,
            dpi,
            height,
            first,
            visible,
            targets,
        }
    }

    #[must_use]
    pub fn hit(&self, x: f64, y: f64) -> Option<Button> {
        if !(0.0..f64::from(self.width)).contains(&x) || !(0.0..f64::from(self.height)).contains(&y)
        {
            return None;
        }
        Some(
            self.targets
                .iter()
                .rev()
                .find(|(_, rect)| rect.contains(x, y))
                .map_or(Button::Drag, |(button, _)| *button),
        )
    }

    #[must_use]
    pub fn rect(&self, button: Button) -> Option<Rect> {
        self.targets
            .iter()
            .find(|(b, _)| *b == button)
            .map(|(_, r)| *r)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellIcon {
    Console,
    PowerShell,
    Linux,
    Remote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub title: String,
    pub icon: ShellIcon,
    pub attention: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bar {
    pub layout: Layout,
    /// Only visible titles, beginning at layout.first.
    pub tabs: Vec<Tab>,
    pub tab_count: usize,
    pub active: usize,
    pub focused: bool,
    pub maximized: bool,
    pub hovered: Option<Button>,
    pub pressed: Option<Button>,
    pub drop_index: Option<usize>,
    pub background: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub label: &'static str,
    pub shortcut: &'static str,
    pub separator: bool,
    pub icon: &'static str,
}

/// A popup is anchored to a button or mouse position. Short windows scroll
/// the list rather than leaving keyboard-only items outside the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Popup {
    pub rect: Rect,
    pub dpi: u32,
    pub row: u32,
    pub pad: u32,
    pub first: usize,
    pub visible: usize,
}

impl Popup {
    #[must_use]
    pub fn new(
        width: u32,
        height: u32,
        dpi: u32,
        anchor: (u32, u32),
        count: usize,
        first: usize,
    ) -> Self {
        let pad = px(6, dpi);
        let row = px(34, dpi);
        let w = px(296, dpi).min(width);
        let available = height.saturating_sub(anchor.1);
        let room = if available < 4 * row {
            height
        } else {
            available
        };
        let visible = count.min((room.saturating_sub(pad * 2) / row).max(1) as usize);
        let h = (row * u32::try_from(visible).unwrap_or(1) + 2 * pad).min(height);
        let rect = Rect {
            x: anchor.0.min(width - w),
            y: anchor.1.min(height - h),
            w,
            h,
        };
        Self {
            rect,
            dpi,
            row,
            pad,
            first: first.min(count - visible),
            visible,
        }
    }

    #[must_use]
    pub fn at(self, x: f64, y: f64) -> Option<usize> {
        if !self.rect.contains(x, y) {
            return None;
        }
        let top = f64::from(self.rect.y + self.pad);
        (0..self.visible)
            .find(|&i| {
                let start = top + f64::from(u32::try_from(i).unwrap_or_default() * self.row);
                y >= start && y < start + f64::from(self.row)
            })
            .map(|i| self.first + i)
    }
}

fn caption_width(width: u32, dpi: u32) -> u32 {
    px(46, dpi).min(width / 4)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strip_geometry_matches_caption_tabs_and_buttons_at_each_dpi() {
        for dpi in [96, 120, 144, 192] {
            let bar = Layout::new(px(1113, dpi), dpi, 1, 0, 0);
            for (x, y, hit) in [
                (12, 20, Button::Tab(0)),
                (226, 24, Button::CloseTab(0)),
                (265, 21, Button::NewTab),
                (300, 22, Button::Dropdown),
                (470, 20, Button::Drag),
                (998, 20, Button::Minimize),
                (1044, 20, Button::Maximize),
                (1090, 20, Button::Close),
            ] {
                assert_eq!(bar.hit(px(x, dpi).into(), px(y, dpi).into()), Some(hit));
            }
            assert_eq!(bar.hit(45.0, bar.height.into()), None);
        }
    }
    #[test]
    fn shrinking_and_overflow_keep_the_active_tab_reachable() {
        for count in [1, 3, 11, 80] {
            for width in [0, 1, 232, 360, 620, 1113, 2048] {
                for active in 0..count {
                    let bar = Layout::new(width, 96, count, active, 8);
                    assert!(bar.targets.iter().all(|(_, r)| r.x + r.w <= width));
                    if width >= 360 {
                        assert!(bar.rect(Button::Tab(active)).is_some());
                        assert!(bar.rect(Button::NewTab).is_some());
                        assert!(bar.rect(Button::Dropdown).is_some());
                    }
                }
            }
        }
    }
    #[test]
    fn popup_clamps_to_screen_and_picks_only_visible_rows() {
        let p = Popup::new(380, 200, 96, (350, 40), 12, 9);
        assert_eq!(p.rect.x + p.rect.w, 380);
        assert_eq!(p.at(355., 41.), None);
        assert_eq!(p.at(355., 58.), Some(p.first));
        assert_eq!(p.first + p.visible, 12);
        assert_eq!(p.at(355., 205.), None);
    }
}
