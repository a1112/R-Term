//! One-shot AppKit display timing, tied to one live native view.
#![allow(unsafe_code)]

use objc2::MainThreadMarker;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{ffi::c_void, marker::PhantomData, ptr::NonNull, rc::Rc};

unsafe extern "C" {
    fn rt_display_link_create(
        view: *mut c_void,
        context: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, f64),
        pulse_budget: u32,
    ) -> *mut c_void;
    fn rt_display_link_arm(link: *mut c_void, fps: f64) -> bool;
    fn rt_display_link_clock(
        link: *mut c_void,
        now: *mut f64,
        previous: *mut f64,
        target: *mut f64,
    ) -> bool;
    fn rt_display_link_pause(link: *mut c_void);
    fn rt_display_link_destroy(link: *mut c_void);
}

/// A paused-until-needed display link which cannot leave the AppKit thread.
pub struct DisplayLink {
    handle: NonNull<c_void>,
    callback: Box<Box<dyn Fn(f64)>>,
    _main_thread: PhantomData<Rc<()>>,
}

impl DisplayLink {
    /// Bind the clock to the live view. Returns None when unsupported.
    pub fn install(
        window: &impl HasWindowHandle,
        pulse_budget: u32,
        callback: impl Fn(f64) + 'static,
    ) -> Option<Self> {
        MainThreadMarker::new()?;
        let RawWindowHandle::AppKit(appkit) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let mut callback: Box<Box<dyn Fn(f64)>> = Box::new(Box::new(callback));
        let context = std::ptr::from_mut(callback.as_mut()).cast::<c_void>();
        // SAFETY: the callback box stays allocated until the main-thread Drop,
        // which invalidates the display link before releasing the box.
        let handle = NonNull::new(unsafe {
            rt_display_link_create(
                appkit.ns_view.as_ptr(),
                context,
                display_link_callback,
                pulse_budget.max(1),
            )
        })?;
        Some(Self {
            handle,
            callback,
            _main_thread: PhantomData,
        })
    }

    /// Request one callback if the view can currently appear on a display.
    pub fn arm(&self, fps: usize) -> bool {
        #[allow(clippy::cast_precision_loss)]
        let fps = fps as f64;
        // SAFETY: the retained handle is only accessible on the AppKit thread.
        unsafe { rt_display_link_arm(self.handle.as_ptr(), fps) }
    }

    /// Return the current and most recent display-link times in one clock domain.
    pub fn clock(&self) -> Option<(f64, f64, f64)> {
        let mut now = 0.0;
        let mut previous = 0.0;
        let mut target = 0.0;
        // SAFETY: the handle is main-thread-bound and all output pointers are valid.
        unsafe {
            rt_display_link_clock(
                self.handle.as_ptr(),
                &raw mut now,
                &raw mut previous,
                &raw mut target,
            )
        }
        .then_some((now, previous, target))
    }

    /// Cancel a pending callback when the view becomes hidden.
    pub fn pause(&self) {
        // SAFETY: the retained handle is only accessed on the AppKit thread.
        unsafe { rt_display_link_pause(self.handle.as_ptr()) }
    }
}

unsafe extern "C" fn display_link_callback(context: *mut c_void, timestamp: f64) {
    // SAFETY: AppKit invokes this on the main thread while the owner retains
    // the callback box. Drop invalidates the link before freeing the context.
    let callback = unsafe { &*context.cast::<Box<dyn Fn(f64)>>() };
    callback(timestamp);
}

impl Drop for DisplayLink {
    fn drop(&mut self) {
        // SAFETY: uniquely balances the retained controller and disconnects its callback.
        unsafe { rt_display_link_destroy(self.handle.as_ptr()) }
        // Keep the callback alive through invalidation.
        let _ = &self.callback;
    }
}
