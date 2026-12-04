//! Small `AppKit` operations on a live, borrowed native window.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSView, NSWindowButton};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Update system controls when switching between system and custom window chrome.
///
/// `AppKit` may recreate these controls after leaving fullscreen.
#[allow(unsafe_code)]
pub fn set_titlebar_buttons_hidden(window: &impl HasWindowHandle, hidden: bool) -> bool {
    let Some(_main_thread) = MainThreadMarker::new() else {
        return false;
    };
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return false;
    };
    // SAFETY: the borrowed AppKit handle guarantees a live NSView for the
    // duration of `handle`. The main-thread marker above ensures AppKit access
    // occurs on the UI thread, and the reference is not retained or returned.
    let view = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
    let Some(window) = view.window() else {
        return false;
    };
    for kind in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = window.standardWindowButton(kind)
            && button.isHidden() != hidden
        {
            button.setHidden(hidden);
        }
    }
    true
}
