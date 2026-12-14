//! Builds PROJ and GDAL from their official release archives, as static libraries. GDAL gets the GeoTIFF driver only, and
//! PROJ the datum grids.

use std::path::{Path, PathBuf};
use std::{env, fs};

mod border;
mod downloads;

use downloads::Download;

fn main() {
    let workspace = &Path::new(&required_env("CARGO_MANIFEST_DIR")).join("../..");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=downloads.rs");
    for border in ["border.rs", "border.sql", "border.txt"] {
        println!("cargo:rerun-if-changed={border}");
    }
    println!(
        "cargo:rerun-if-changed={}",
        workspace.join("cmake/toolchain.cmake").display()
    );

    // GDAL's build does not cope with leftovers of an earlier one.
    let out = PathBuf::from(required_env("OUT_DIR"));
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).expect("cannot create the build folder");
    for archive in [downloads::gdal(), downloads::proj()] {
        let bytes = read(workspace, &archive);
        tar::Archive::new(flate2::read::GzDecoder::new(bytes.as_slice()))
            .unpack(&out)
            .unwrap_or_else(|error| panic!("cannot unpack {}: {error}", archive.path));
    }
    let gdal = out.join(format!("gdal-{}", downloads::GDAL_VERSION));

    let system = required_env("CARGO_CFG_TARGET_OS");
    let msvc = required_env("CARGO_CFG_TARGET_ENV") == "msvc";
    let proj = build_proj(workspace, &out, &gdal, msvc);
    let proj_library = static_library(&proj, "proj");
    let zstd = PathBuf::from(required_env("DEP_ZSTD_ROOT"));
    let deflate = PathBuf::from(required_env("DEP_LIBDEFLATE_ROOT"));
    let zstd_include = required_env("DEP_ZSTD_INCLUDE");

    let mut config = cmake::Config::new(gdal);
    for (name, value) in [
        ("BUILD_SHARED_LIBS", "OFF"),
        ("BUILD_APPS", "OFF"),
        ("BUILD_DOCS", "OFF"),
        ("BUILD_TESTING", "OFF"),
        ("BUILD_PYTHON_BINDINGS", "OFF"),
        ("BUILD_JAVA_BINDINGS", "OFF"),
        ("BUILD_CSHARP_BINDINGS", "OFF"),
        // Nothing from the build machine gets in unless it is named below.
        ("GDAL_USE_EXTERNAL_LIBS", "OFF"),
        ("GDAL_USE_INTERNAL_LIBS", "ON"),
        ("GDAL_BUILD_OPTIONAL_DRIVERS", "OFF"),
        ("OGR_BUILD_OPTIONAL_DRIVERS", "OFF"),
        ("GDAL_ENABLE_DRIVER_GTIFF", "ON"),
        // Never load code from a folder on the user's machine.
        ("GDAL_AUTOLOAD_PLUGINS", "OFF"),
        ("GDAL_USE_ZSTD", "ON"),
        ("GDAL_USE_DEFLATE", "ON"),
        ("GDAL_FIND_PACKAGE_PROJ_MODE", "MODULE"),
        ("ACCEPT_MISSING_LINUX_FS_HEADER", "ON"),
    ] {
        config.define(name, value);
    }
    config
        .define("PROJ_INCLUDE_DIR", cmake_path(&proj.join("include")))
        .define("PROJ_LIBRARY", cmake_path(&proj_library))
        .define("Deflate_INCLUDE_DIR", cmake_path(&deflate.join("include")))
        .define(
            "Deflate_LIBRARY_RELEASE",
            cmake_path(&static_library(&deflate, "deflate")),
        )
        .define("ZSTD_INCLUDE_DIR", cmake_path(Path::new(&zstd_include)))
        .define("ZSTD_LIBRARY", cmake_path(&static_library(&zstd, "zstd")));
    if msvc {
        // Rust always links the release C++ runtime, also in debug builds.
        config.profile("Release");
        // PROJ's header otherwise declares its functions as imported from a DLL.
        config.cxxflag("-DPROJ_DLL=").cflag("-DPROJ_DLL=");
    }
    let installed = config.build();

    let library = static_library(&installed, "gdal");
    println!(
        "cargo:rustc-link-search=native={}",
        library.parent().expect("a file has a folder").display()
    );
    println!("cargo:rustc-link-lib=static=gdal");
    println!(
        "cargo:rustc-link-search=native={}",
        proj_library
            .parent()
            .expect("a file has a folder")
            .display()
    );
    println!("cargo:rustc-link-lib=static=proj");
    if system == "macos" {
        // Part of the system, so always there.
        println!("cargo:rustc-link-lib=c++");
    }
    if system == "windows" {
        for system_library in [
            "wbemuuid", "ole32", "oleaut32", "shell32", "ws2_32", "psapi",
        ] {
            println!("cargo:rustc-link-lib={system_library}");
        }
    }
}

/// Builds PROJ with the datum grids inside, and returns the folder it is installed in. The grids are TIFF files, which it
/// reads with the copy of libtiff that is part of GDAL.
fn build_proj(workspace: &Path, out: &Path, gdal: &Path, msvc: bool) -> PathBuf {
    let grids = out.join("grids");
    fs::create_dir_all(&grids).expect("cannot create the folder for the grids");
    for grid in downloads::grids() {
        let name = grid.path.rsplit('/').next().expect("a grid has a name");
        let bytes = border::without_canada(name, read(workspace, &grid));
        fs::write(grids.join(name), bytes).expect("cannot write a grid");
    }

    // GDAL gives the functions of its libtiff other names, and takes the sizes of numbers from its own configuration, which
    // does not exist yet.
    let tiff = out.join("tiff");
    fs::create_dir_all(&tiff).expect("cannot create the folder for the headers of libtiff");
    for header in [
        "tiff.h",
        "tiffio.h",
        "tiffvers.h",
        "gdal_libtiff_symbol_rename.h",
    ] {
        fs::copy(
            gdal.join("frmts/gtiff/libtiff").join(header),
            tiff.join(header),
        )
        .unwrap_or_else(|error| panic!("cannot copy {header}: {error}"));
    }
    fs::write(tiff.join("tiffconf.h"), TIFF_NUMBERS).expect("cannot write a header");

    let source = out.join(format!("proj-{}", downloads::PROJ_VERSION));
    let database = source.join("data/sql");
    let changes = database.join("customizations.sql");
    let mut sql = fs::read_to_string(&changes).expect("cannot read the changes to PROJ's database");
    sql.push_str(border::SQL);
    fs::write(&changes, sql).expect("cannot change PROJ's database");
    fs::write(
        database.join("proj.db.sql.expected.md5"),
        format!("{}\n", border::SQL_MD5),
    )
    .expect("cannot change the checksum of PROJ's database");

    let mut config = cmake::Config::new(source);
    config.out_dir(out.join("proj"));
    for (name, value) in [
        ("BUILD_SHARED_LIBS", "OFF"),
        ("BUILD_TESTING", "OFF"),
        ("BUILD_APPS", "OFF"),
        ("ENABLE_CURL", "OFF"),
        ("ENABLE_TIFF", "ON"),
        ("NLOHMANN_JSON_ORIGIN", "internal"),
        ("EMBED_RESOURCE_FILES", "ON"),
    ] {
        config.define(name, value);
    }
    let sqlite = PathBuf::from(required_env("DEP_SQLITE3_LIB_DIR"));
    config
        .define("EMBED_RESOURCE_DIRECTORY", cmake_path(&grids))
        .define("TIFF_INCLUDE_DIR", cmake_path(&tiff))
        // A static library is not linked with others, so any file that exists will do.
        .define("TIFF_LIBRARY", cmake_path(&tiff.join("tiffio.h")))
        .define(
            "SQLite3_INCLUDE_DIR",
            cmake_path(Path::new(&required_env("DEP_SQLITE3_INCLUDE"))),
        )
        .define(
            "SQLite3_LIBRARY",
            cmake_path(&static_library(&sqlite, "sqlite3")),
        );
    if msvc {
        // Rust always links the release C++ runtime, also in debug builds.
        config.profile("Release");
    }
    config.build()
}

/// The types that the headers of libtiff ask for, as in GDAL's `tif_config.h`.
const TIFF_NUMBERS: &str = "\
#include <stddef.h>
#include <stdint.h>
#define TIFF_INT8_T signed char
#define TIFF_UINT8_T uint8_t
#define TIFF_INT16_T int16_t
#define TIFF_UINT16_T uint16_t
#define TIFF_INT32_T int32_t
#define TIFF_UINT32_T uint32_t
#define TIFF_INT64_T int64_t
#define TIFF_UINT64_T uint64_t
#ifdef _WIN64
#define TIFF_SSIZE_T long long
#else
#define TIFF_SSIZE_T signed long
#endif
#include \"gdal_libtiff_symbol_rename.h\"
";

/// Reads a file that `cargo xtask fetch` has downloaded.
fn read(workspace: &Path, download: &Download) -> Vec<u8> {
    let path = workspace.join(&download.path);
    println!("cargo:rerun-if-changed={}", path.display());
    let bytes = fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nRun `cargo xtask fetch` to download it.",
            path.display()
        )
    });
    assert!(
        download.is_genuine(&bytes),
        "{} is damaged or not what is expected.\nRun `cargo xtask fetch` to download it again.",
        path.display()
    );
    bytes
}

/// Finds a static library below `root`, whose folder and name differ between systems and distributions.
fn static_library(root: &Path, name: &str) -> PathBuf {
    let files = [format!("lib{name}.a"), format!("{name}.lib")];
    ["lib", "lib64", ""]
        .iter()
        .flat_map(|folder| files.iter().map(move |file| root.join(folder).join(file)))
        .find(|path| path.exists())
        .unwrap_or_else(|| panic!("no static {name} library in {}", root.display()))
}

/// CMake reads a backslash as an escape character.
fn cmake_path(path: &Path) -> String {
    path.to_str()
        .expect("the build path must be valid Unicode")
        .replace('\\', "/")
}

fn required_env(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}
