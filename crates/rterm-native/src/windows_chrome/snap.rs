//! Expose the custom maximize button to Windows 11 Snap Layouts. The window
//! procedure keeps only the DPI value, never a reference to app state.
#![allow(unsafe_code)]
use super::{caption_width, height, px};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClientRect, HTMAXBUTTON, IsZoomed, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
            WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE,
        },
    },
};

const SUBCLASS: usize = 0x5254_4341;

/// Call on the winit event thread at creation, DPI and fullscreen changes.
/// Unsupported window handles keep the normal client-area mouse handler.
pub fn set_snap_caption(window: &impl HasWindowHandle, dpi: Option<u32>) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return;
    };
    let hwnd = win.hwnd.get();
    // SAFETY: the borrowed handle is valid for this call. The callback and
    // numeric subclass ID are static, and refdata carries no owned pointer.
    unsafe {
        if let Some(dpi) = dpi {
            SetWindowSubclass(hwnd, Some(caption_proc), SUBCLASS, dpi as usize);
        } else {
            RemoveWindowSubclass(hwnd, Some(caption_proc), SUBCLASS);
        }
    }
}

fn on_maximize(width: u32, dpi: u32, maximized: bool, x: i32, y: i32) -> bool {
    let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
        return false;
    };
    let w = caption_width(width, dpi);
    (width - 2 * w..width - w).contains(&x) && y < height(dpi) && (maximized || y >= px(5, dpi))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
unsafe extern "system" fn caption_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    dpi: usize,
) -> LRESULT {
    // SAFETY: comctl32 calls this only for the registered live HWND on its
    // owner thread. All Win32 output pointers refer to initialized stack
    // values. LPARAM contains packed signed screen coordinates, not pointers.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(caption_proc), id);
        } else if msg == WM_NCHITTEST
            || (wp == HTMAXBUTTON as usize
                && matches!(msg, WM_NCMOUSEMOVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONUP))
        {
            let mut p = POINT {
                x: i32::from(lp as i16),
                y: i32::from((lp >> 16) as i16),
            };
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if ScreenToClient(hwnd, &raw mut p) != 0
                && GetClientRect(hwnd, &raw mut r) != 0
                && on_maximize(
                    u32::try_from(r.right).unwrap_or_default(),
                    dpi as u32,
                    IsZoomed(hwnd) != 0,
                    p.x,
                    p.y,
                )
            {
                if msg == WM_NCHITTEST {
                    return HTMAXBUTTON as LRESULT;
                }
                let coords = ((p.y as isize) << 16) | (p.x as isize & 0xffff);
                // Keep hover/press/release in the same winit reducer as the
                // other captions. The OS still sees the non-client hover.
                DefSubclassProc(hwnd, WM_MOUSEMOVE, 0, coords);
                if msg == WM_NCLBUTTONDOWN {
                    return DefSubclassProc(hwnd, WM_LBUTTONDOWN, 1, coords);
                }
                if msg == WM_NCLBUTTONUP {
                    return DefSubclassProc(hwnd, WM_LBUTTONUP, 0, coords);
                }
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Button, Layout};
    use super::*;

    #[test]
    fn snap_only_claims_the_drawn_maximize_button_and_preserves_resize_edge() {
        for dpi in [96, 120, 144, 192] {
            let w = px(1113, dpi);
            let layout = Layout::new(w, dpi, 3, 1, 0);
            for x in 0..w {
                let drawn = layout.hit(f64::from(x), 20.) == Some(Button::Maximize);
                let x = i32::try_from(x).unwrap();
                assert_eq!(on_maximize(w, dpi, false, x, 20), drawn);
                assert_eq!(on_maximize(w, dpi, true, x, 0), drawn);
                assert!(!on_maximize(w, dpi, false, x, 0));
                assert!(!on_maximize(
                    w,
                    dpi,
                    false,
                    x,
                    i32::try_from(height(dpi)).unwrap()
                ));
            }
            assert!(!on_maximize(w, dpi, true, -1, -1));
        }
    }
}
