use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;
use std::sync::Once;

use crate::error::{Error, printable};

/// The memory GDAL keeps decoded blocks in, for all files together. Its own choice, a part of the machine's memory, made
/// building overviews twice as slow on a machine with much of it.
const CACHE_BYTES: i64 = 512 * 1024 * 1024;

/// Prepares GDAL. Every public function that reaches GDAL calls this first.
pub(crate) fn start() {
    static START: Once = Once::new();
    START.call_once(|| {
        // GDAL would print its errors to the console. They reach the caller as `Error` instead.
        // SAFETY: the handler is GDAL's own, and lives as long as the program.
        unsafe { gdal_sys::CPLSetErrorHandler(Some(gdal_sys::CPLQuietErrorHandler)) };
        // SAFETY: the handler has the signature libtiff asks for, and lives as long as the program.
        unsafe {
            gdal_TIFFSetErrorHandler(Some(keep_system_error));
            gdal_TIFFSetWarningHandler(None);
        }
        // SAFETY: only sets a number.
        unsafe { gdal_sys::GDALSetCacheMax64(CACHE_BYTES) };
        // SAFETY: only sets a flag. Curves then come as lines with many corners, which is what all of this program knows.
        unsafe { OGRSetNonLinearGeometriesEnabledFlag(0) };
        gdal::DriverManager::register_all();
    });
}

type TiffHandler = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void);

// The libtiff inside GDAL, whose names GDAL puts its own in front of.
unsafe extern "C" {
    fn gdal_TIFFSetErrorHandler(handler: Option<TiffHandler>) -> Option<TiffHandler>;
    fn gdal_TIFFSetWarningHandler(handler: Option<TiffHandler>) -> Option<TiffHandler>;
    fn OGRSetNonLinearGeometriesEnabledFlag(is_enabled: c_int);
    fn CPLvsnprintf(
        text: *mut c_char,
        size: usize,
        format: *const c_char,
        arguments: *mut c_void,
    ) -> c_int;
}

/// A setting of GDAL that holds on this thread until this is dropped.
pub(crate) struct Setting(&'static CStr);

impl Setting {
    pub(crate) fn set(name: &'static CStr, value: &str) -> Self {
        let value = CString::new(value).expect("no setting holds a zero");
        // SAFETY: GDAL copies both texts.
        unsafe { gdal_sys::CPLSetThreadLocalConfigOption(name.as_ptr(), value.as_ptr()) };
        Setting(name)
    }
}

impl Drop for Setting {
    fn drop(&mut self) {
        // SAFETY: null takes the setting away.
        unsafe { gdal_sys::CPLSetThreadLocalConfigOption(self.0.as_ptr(), ptr::null()) };
    }
}

thread_local! {
    /// What the system said when the job on this thread could not write or read, such as that the disk is full.
    static SYSTEM_ERROR: Cell<Option<String>> = const { Cell::new(None) };
}

/// GDAL's file access reports here, past GDAL's own messages. Those only say what went wrong as a result.
///
/// The last parameter is a C `va_list`. On every system this is built for it arrives as one pointer, and is handed on
/// as it came.
unsafe extern "C" fn keep_system_error(
    module: *const c_char,
    format: *const c_char,
    arguments: *mut c_void,
) {
    // SAFETY: the name is null or a text that ends with a zero.
    let from_file_access = !module.is_null()
        && unsafe { CStr::from_ptr(module) }
            .to_bytes()
            .starts_with(b"_tiff");
    if !from_file_access {
        return;
    }
    let mut text: [c_char; 256] = [0; 256];
    // SAFETY: the buffer is as long as the call is told, and ends with a zero afterwards. The format and its arguments
    // belong together, as libtiff passed them.
    let text = unsafe {
        CPLvsnprintf(text.as_mut_ptr(), text.len(), format, arguments);
        CStr::from_ptr(text.as_ptr())
    };
    let text = printable(&text.to_string_lossy());
    // The first one is the cause of the others.
    let first = SYSTEM_ERROR.take().unwrap_or(text);
    SYSTEM_ERROR.set(Some(first));
}

/// Call before a GDAL function whose failure is read with [`last_error`], so that an older message is not taken for it.
pub(crate) fn forget_error() {
    SYSTEM_ERROR.set(None);
    // SAFETY: only clears this thread's message.
    unsafe { gdal_sys::CPLErrorReset() };
}

/// What went wrong with the disk since [`forget_error`]. GDAL can report success all the same: it did for a copy that met
/// the limit on the size of a file halfway.
pub(crate) fn system_error() -> Option<Error> {
    let message = SYSTEM_ERROR.take()?;
    Some(Error::new(match message.is_empty() {
        true => "the system refused to read or write".into(),
        false => message,
    }))
}

/// Why the GDAL function just called failed.
pub(crate) fn last_error() -> Error {
    if let Some(error) = system_error() {
        return error;
    }
    // SAFETY: GDAL returns a text that ends with a zero and stays valid until the next error on this thread.
    let message = unsafe { CStr::from_ptr(gdal_sys::CPLGetLastErrorMsg()) }.to_string_lossy();
    match printable(&message) {
        message if message.is_empty() => Error::new("GDAL failed without saying why"),
        message => Error::new(message),
    }
}

/// The version of the raster engine linked into this build, such as `3.13.4`.
pub fn engine_version() -> String {
    gdal::version::version_info("RELEASE_NAME")
}

/// The version of the library for coordinate systems linked into this build, such as `9.9.0`.
pub fn proj_version() -> String {
    let (mut major, mut minor, mut patch) = (0, 0, 0);
    // SAFETY: only writes the three numbers.
    unsafe { gdal_sys::OSRGetPROJVersion(&mut major, &mut minor, &mut patch) };
    format!("{major}.{minor}.{patch}")
}

/// What GDAL has reported as an error since [`forget_error`], also when the function that met it went on.
pub(crate) fn failure() -> Option<Error> {
    // SAFETY: only reads this thread's last error.
    let kind = unsafe { gdal_sys::CPLGetLastErrorType() };
    (kind == gdal_sys::CPLErr::CE_Failure).then(last_error)
}
