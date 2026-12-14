//! Links GDAL, built by this crate's build script, and the libraries it uses.

/// What GDAL writes before and after the lines of a drawing. It would look for them in files on the user's machine, so they
/// are to be given to it.
pub const DXF_HEADER: &str = include_str!(concat!(env!("OUT_DIR"), "/header.dxf"));
pub const DXF_TRAILER: &str = include_str!(concat!(env!("OUT_DIR"), "/trailer.dxf"));

// Named so that the linker keeps them.
extern crate libdeflate_sys;
extern crate libsqlite3_sys;
extern crate link_cplusplus;
extern crate zstd_sys;
