//! AppKit controls attached to a single native terminal surface.
#![allow(unsafe_code)]

use objc2::MainThreadMarker;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    ffi::{CStr, c_char, c_void},
    marker::PhantomData,
    ptr::NonNull,
    rc::Rc,
};

unsafe extern "C" {
    fn rt_workspace_create(view: *mut c_void) -> *mut c_void;
    fn rt_workspace_destroy(workspace: *mut c_void);
    fn rt_workspace_layout(workspace: *mut c_void, left: f64, top: f64, bottom: f64);
    fn rt_workspace_update(workspace: *mut c_void, data: *const u8, len: usize);
    fn rt_workspace_search_open(workspace: *mut c_void) -> bool;
    fn rt_workspace_next(workspace: *mut c_void, id: *mut u64, text: *mut *const c_char) -> i32;
}

/// User input from window-owned AppKit controls.
#[derive(Debug)]
pub enum Action {
    NewTab,
    Select(u64),
    Close(u64),
    OpenSearch(u64),
    SearchQuery(u64, String),
    PreviousMatch(u64),
    NextMatch(u64),
    CloseSearch(u64),
    SplitRight,
    SplitDown,
    SplitThree,
    DecreaseFont,
    IncreaseFont,
    NewWindow,
    FullScreen,
    Run(String),
}

/// Owns an AppKit overlay on the main thread. The terminal view retains keyboard
/// focus except while the user edits the command field.
pub struct Workspace {
    handle: NonNull<c_void>,
    _main_thread: PhantomData<Rc<()>>,
}

impl Workspace {
    /// Attach to the live winit content view, on the AppKit thread.
    pub fn install(window: &impl HasWindowHandle) -> Option<Self> {
        MainThreadMarker::new()?;
        let RawWindowHandle::AppKit(appkit) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: the borrowed window handle owns a live NSView. The bridge
        // returns a retained controller and only weakly references that view.
        let handle = NonNull::new(unsafe { rt_workspace_create(appkit.ns_view.as_ptr()) })?;
        Some(Self {
            handle,
            _main_thread: PhantomData,
        })
    }
    /// Position the controls in logical screen points.
    pub fn layout(&self, left: f64, top: f64, bottom: f64) {
        // SAFETY: this !Send handle is retained until Drop.
        unsafe { rt_workspace_layout(self.handle.as_ptr(), left, top, bottom) }
    }
    /// Refresh labels, tab identities and connection state from a UTF-8 JSON snapshot.
    pub fn update(&self, data: &[u8]) {
        // SAFETY: AppKit consumes the borrowed bytes before returning.
        unsafe { rt_workspace_update(self.handle.as_ptr(), data.as_ptr(), data.len()) }
    }
    /// True while the AppKit search editor is showing results for this window.
    pub fn search_open(&self) -> bool {
        // SAFETY: the controller is owned by this main-thread handle.
        unsafe { rt_workspace_search_open(self.handle.as_ptr()) }
    }

    /// Drain the next action for this window only.
    pub fn next_action(&self) -> Option<Action> {
        let mut id = 0;
        let mut text = std::ptr::null();
        // SAFETY: both output pointers remain valid for the synchronous call.
        let tag = unsafe { rt_workspace_next(self.handle.as_ptr(), &raw mut id, &raw mut text) };
        match tag {
            1 => Some(Action::NewTab),
            2 => Some(Action::Select(id)),
            3 => Some(Action::Close(id)),
            4 => Some(Action::OpenSearch(id)),
            5 => Some(Action::SplitRight),
            6 => Some(Action::SplitDown),
            7 => Some(Action::SplitThree),
            9 | 10 if !text.is_null() => {
                // SAFETY: UTF8String belongs to the controller until the next dequeue.
                let value = unsafe { CStr::from_ptr(text) }
                    .to_string_lossy()
                    .into_owned();
                Some(if tag == 9 {
                    Action::Run(value)
                } else {
                    Action::SearchQuery(id, value)
                })
            }
            11 => Some(Action::PreviousMatch(id)),
            12 => Some(Action::NextMatch(id)),
            13 => Some(Action::CloseSearch(id)),
            14 => Some(Action::DecreaseFont),
            15 => Some(Action::IncreaseFont),
            16 => Some(Action::NewWindow),
            17 => Some(Action::FullScreen),
            _ => None,
        }
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        // SAFETY: uniquely balances the retained result of rt_workspace_create.
        unsafe { rt_workspace_destroy(self.handle.as_ptr()) }
    }
}
