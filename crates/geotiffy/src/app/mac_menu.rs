//! The menu bar on macOS. winit's own names the program by its file, "geotiffy", and has no Window menu, so Cmd+M, Cmd+W and
//! Ctrl+Cmd+F did nothing. Everything else is in the window, as on the other systems. The name in bold, first in the bar, is the
//! one that macOS registered the program by: that of the file, or of the application bundle; changing it later shows nothing.

use std::ffi::CString;

use objc2::runtime::{AnyObject, Sel};
use objc2::{class, msg_send, sel};

/// `NSEventModifierFlags`.
const CONTROL: usize = 1 << 18;
const OPTION: usize = 1 << 19;
const COMMAND: usize = 1 << 20;

/// Puts our menu bar in place of winit's. Call it in the main thread, once the application has started.
pub(super) fn set() {
    let app_menu = menu(
        "Geotiffy",
        &[
            item("Hide Geotiffy", Some(sel!(hide:)), "h", COMMAND),
            item(
                "Hide Others",
                Some(sel!(hideOtherApplications:)),
                "h",
                COMMAND | OPTION,
            ),
            item("Show All", Some(sel!(unhideAllApplications:)), "", 0),
            separator(),
            item("Quit Geotiffy", Some(sel!(terminate:)), "q", COMMAND),
        ],
    );
    let window_menu = menu(
        "Window",
        &[
            item("Minimize", Some(sel!(performMiniaturize:)), "m", COMMAND),
            item("Zoom", Some(sel!(performZoom:)), "", 0),
            item(
                "Enter Full Screen",
                Some(sel!(toggleFullScreen:)),
                "f",
                COMMAND | CONTROL,
            ),
            separator(),
            item("Close", Some(sel!(performClose:)), "w", COMMAND),
        ],
    );
    let bar = menu("", &[holding(app_menu), holding(window_menu)]);
    // SAFETY: messages that NSApplication answers, sent in the main thread with menus made there.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let () = msg_send![app, setMainMenu: bar];
        // macOS adds the list of windows to it, and names "Enter Full Screen" anew when the window is in full screen.
        let () = msg_send![app, setWindowsMenu: window_menu];
    }
}

/// The menus and their items live as long as the program, so what they hold is never given back.
fn text(text: &str) -> *mut AnyObject {
    let text = CString::new(text).expect("a text of our own, without a zero");
    // SAFETY: the bytes are UTF-8 and end with a zero, and NSString copies them.
    unsafe { msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()] }
}

fn menu(title: &str, items: &[*mut AnyObject]) -> *mut AnyObject {
    // SAFETY: a menu made and filled in the main thread, with items made there.
    unsafe {
        let menu: *mut AnyObject = msg_send![class!(NSMenu), alloc];
        let menu: *mut AnyObject = msg_send![menu, initWithTitle: text(title)];
        for item in items {
            let () = msg_send![menu, addItem: *item];
        }
        menu
    }
}

fn item(title: &str, action: Option<Sel>, key: &str, modifiers: usize) -> *mut AnyObject {
    // SAFETY: an item made in the main thread. The action goes to whichever window or application answers it.
    unsafe {
        let item: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
        let item: *mut AnyObject =
            msg_send![item, initWithTitle: text(title), action: action, keyEquivalent: text(key)];
        let () = msg_send![item, setKeyEquivalentModifierMask: modifiers];
        item
    }
}

fn separator() -> *mut AnyObject {
    // SAFETY: made in the main thread.
    unsafe { msg_send![class!(NSMenuItem), separatorItem] }
}

/// An item of the menu bar that opens this menu.
fn holding(menu: *mut AnyObject) -> *mut AnyObject {
    let item = item("", None, "", 0);
    // SAFETY: both made in the main thread.
    unsafe {
        let () = msg_send![item, setSubmenu: menu];
    }
    item
}
