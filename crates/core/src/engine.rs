use std::sync::Once;

/// Prepares GDAL. Every public function that reaches GDAL calls this first.
pub(crate) fn start() {
    static START: Once = Once::new();
    START.call_once(|| {
        // GDAL would print its errors to the console. They reach the caller as `Error` instead.
        // SAFETY: the handler is GDAL's own, and lives as long as the program.
        unsafe { gdal_sys::CPLSetErrorHandler(Some(gdal_sys::CPLQuietErrorHandler)) };
        gdal::DriverManager::register_all();
    });
}

/// The version of the raster engine linked into this build, such as `3.13.4`.
pub fn engine_version() -> String {
    gdal::version::version_info("RELEASE_NAME")
}
