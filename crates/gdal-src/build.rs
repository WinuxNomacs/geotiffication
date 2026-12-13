//! Builds GDAL from its official release archive, as a static library with the GeoTIFF driver only.

use std::path::{Path, PathBuf};
use std::{env, fs};

mod archive {
    include!("archive.rs");
}

fn main() {
    let workspace = Path::new(&required_env("CARGO_MANIFEST_DIR")).join("../..");
    let archive_path = workspace.join(archive::path());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=archive.rs");
    println!(
        "cargo:rerun-if-changed={}",
        workspace.join("cmake/toolchain.cmake").display()
    );
    println!("cargo:rerun-if-changed={}", archive_path.display());

    let bytes = fs::read(&archive_path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nRun `cargo xtask fetch` to download it.",
            archive_path.display()
        )
    });
    assert!(
        archive::is_genuine(&bytes),
        "{} is damaged or not the expected release.\nRun `cargo xtask fetch` to download it again.",
        archive_path.display()
    );

    // GDAL's build does not cope with leftovers of an earlier one.
    let out = PathBuf::from(required_env("OUT_DIR"));
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).expect("cannot create the build folder");
    tar::Archive::new(flate2::read::GzDecoder::new(bytes.as_slice()))
        .unpack(&out)
        .expect("cannot unpack the GDAL archive");

    let system = required_env("CARGO_CFG_TARGET_OS");
    let msvc = required_env("CARGO_CFG_TARGET_ENV") == "msvc";
    let proj = PathBuf::from(required_env("DEP_PROJ_ROOT"));
    let zstd = PathBuf::from(required_env("DEP_ZSTD_ROOT"));
    let deflate = PathBuf::from(required_env("DEP_LIBDEFLATE_ROOT"));
    let zstd_include = required_env("DEP_ZSTD_INCLUDE");

    let mut config = cmake::Config::new(out.join(format!("gdal-{}", archive::VERSION)));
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
        .define("PROJ_LIBRARY", cmake_path(&static_library(&proj, "proj")))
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
