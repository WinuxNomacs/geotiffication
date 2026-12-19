//! Files that the Finder gives the program: a double-click on one, "Open With", or one dropped on its icon in the Dock. macOS sends
//! them to the delegate of the application as `application:openURLs:`, which winit does not answer.

use std::ffi::CStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use eframe::egui;
use objc2::runtime::{AnyObject, Bool, Imp, Sel};
use objc2::{msg_send, sel};

static CONTEXT: OnceLock<egui::Context> = OnceLock::new();
static GIVEN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// `application:openURLs:`, as a function.
type Answer = extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject);

/// Draws the window again when files come. They are kept until then.
pub(in crate::app) fn watch(context: &egui::Context) {
    let _ = CONTEXT.set(context.clone());
}

/// Takes the files from now on. Call it in the main thread, once winit has made the delegate of the application.
pub(super) fn teach() {
    let answer: Answer = opened;
    // SAFETY: the function takes the receiver, the selector and two objects, and returns nothing, as described.
    unsafe {
        let answer = std::mem::transmute::<Answer, Imp>(answer);
        super::teach_delegate(sel!(application:openURLs:), answer, c"v@:@@");
    }
}

/// The files given since this was asked last.
pub(in crate::app) fn take() -> Vec<PathBuf> {
    std::mem::take(&mut GIVEN.lock().unwrap_or_else(PoisonError::into_inner))
}

extern "C-unwind" fn opened(
    _delegate: *mut AnyObject,
    _selector: Sel,
    _app: *mut AnyObject,
    urls: *mut AnyObject,
) {
    let mut files = Vec::new();
    // SAFETY: AppKit gives an NSArray of NSURL, in the main thread. The bytes of a path live as long as the URL.
    unsafe {
        let count: usize = msg_send![urls, count];
        for index in 0..count {
            let url: *mut AnyObject = msg_send![urls, objectAtIndex: index];
            let is_file: Bool = msg_send![url, isFileURL];
            if !is_file.as_bool() {
                continue;
            }
            let path: *mut AnyObject = msg_send![url, path];
            let bytes: *const std::ffi::c_char = msg_send![path, UTF8String];
            if !bytes.is_null() {
                files.push(
                    Path::new(std::ffi::OsStr::from_bytes(
                        CStr::from_ptr(bytes).to_bytes(),
                    ))
                    .to_owned(),
                );
            }
        }
    }
    // A URL decomposes accented letters, and the disk gives them back as they were written, as other programs know them.
    let files = files
        .into_iter()
        .map(|file| std::fs::canonicalize(&file).unwrap_or(file));
    GIVEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .extend(files);
    if let Some(context) = CONTEXT.get() {
        context.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use objc2::class;

    use super::*;
    use crate::app::macos::text;

    #[test]
    fn the_files_that_the_finder_gives_are_taken_by_their_names_on_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        // Composed, as typed: "\u{e0}" is one letter.
        let file = std::fs::canonicalize(folder.path())
            .unwrap()
            .join("carte \u{e0} 5 m.tif");
        std::fs::write(&file, b"").unwrap();
        // SAFETY: Foundation's classes answer these messages in any thread, and the objects outlive the call.
        unsafe {
            let given: *mut AnyObject =
                msg_send![class!(NSURL), fileURLWithPath: text(file.to_str().unwrap())];
            let web: *mut AnyObject =
                msg_send![class!(NSURL), URLWithString: text("https://example.com/a.tif")];
            let urls: *mut AnyObject = msg_send![class!(NSMutableArray), array];
            let () = msg_send![urls, addObject: web];
            let () = msg_send![urls, addObject: given];
            let none = std::ptr::null_mut();
            opened(none, sel!(application:openURLs:), none, urls);
        }
        assert_eq!(take(), [file]);
        assert!(take().is_empty());
    }
}
