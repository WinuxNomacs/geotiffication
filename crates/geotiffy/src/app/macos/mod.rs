//! What the program does on macOS beyond winit: its menu bar, and the files that the Finder gives it. Quitting is in `shutdown`.

use std::ffi::{CStr, CString};

use objc2::ffi::{class_addMethod, object_getClass};
use objc2::runtime::{AnyObject, ClassBuilder, Imp, NSObject, Sel};
use objc2::{ClassType, class, msg_send, sel};

pub(super) mod files;
pub(super) mod menu;

/// Prepares the delegate of the application before it starts. Call it in the main thread, before the window is opened.
///
/// A file that the Finder opens with the program, when that starts it, comes before eframe hands over: after
/// `applicationWillFinishLaunching`, which winit makes known as a notification only. So the program listens for that.
pub(in crate::app) fn prepare() {
    let Some(mut builder) = ClassBuilder::new(c"GeotiffyLaunching", NSObject::class()) else {
        return;
    };
    let launching: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) = launching;
    // SAFETY: the function has the types of a method that takes one object and returns nothing.
    unsafe { builder.add_method(sel!(launching:), launching) };
    let class = builder.register();
    // SAFETY: messages that these classes answer, sent in the main thread. The listener is never given back, so it lives as long
    // as the notification centre holds it.
    unsafe {
        let listener: *mut AnyObject = msg_send![class, new];
        let centre: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
        let name = text("NSApplicationWillFinishLaunchingNotification");
        let none: *mut AnyObject = std::ptr::null_mut();
        let () = msg_send![centre, addObserver: listener, selector: sel!(launching:), name: name, object: none];
    }
}

extern "C-unwind" fn launching(
    _listener: *mut AnyObject,
    _selector: Sel,
    _notification: *mut AnyObject,
) {
    files::teach();
    crate::app::shutdown::teach();
}

/// Teaches the delegate of the application, which winit makes, to answer one more message. When it answers it already, it keeps
/// its own answer. Call it in the main thread, once winit has made the delegate.
///
/// # Safety
///
/// `answer` is a function of the receiver, the selector and the arguments of the message, with the types that `types` describes.
pub(in crate::app) unsafe fn teach_delegate(selector: Sel, answer: Imp, types: &CStr) {
    // SAFETY: messages that NSApplication answers, sent in the main thread. The caller vouches for the method.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        if delegate.is_null() {
            return;
        }
        let _ = class_addMethod(
            object_getClass(delegate).cast_mut(),
            selector,
            answer,
            types.as_ptr(),
        );
    }
}

/// An NSString. Those made here live as long as the program: they are few, and made once.
fn text(text: &str) -> *mut AnyObject {
    let text = CString::new(text).expect("a text of our own, without a zero");
    // SAFETY: the bytes are UTF-8 and end with a zero, and NSString copies them.
    unsafe { msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()] }
}
