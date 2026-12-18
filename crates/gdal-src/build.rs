//! Builds PROJ and GDAL from their official release archives, as static libraries. GDAL gets the few formats that the
//! program opens and a newer libpng, and PROJ the datum grids.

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
    for archive in [downloads::gdal(), downloads::proj(), downloads::png()] {
        let bytes = read(workspace, &archive);
        unpack(&bytes, &out)
            .unwrap_or_else(|error| panic!("cannot unpack {}: {error}", archive.path));
    }
    let gdal = out.join(format!("gdal-{}", downloads::GDAL_VERSION));

    // For `lib.rs`. GDAL would build them in itself only with a compiler for C23.
    for part in ["header.dxf", "trailer.dxf"] {
        fs::copy(
            gdal.join("ogr/ogrsf_frmts/dxf/data").join(part),
            out.join(part),
        )
        .unwrap_or_else(|error| panic!("cannot copy {part}: {error}"));
    }

    renew_png(&out, &gdal);
    repair_readers(&gdal);
    refuse_named_files(&gdal);
    repair_threads(&gdal);
    repair_lerc(&gdal);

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
        // `raster.rs` in the core library lists them too.
        ("GDAL_ENABLE_DRIVER_GTIFF", "ON"),
        ("GDAL_ENABLE_DRIVER_PNG", "ON"),
        ("GDAL_ENABLE_DRIVER_JPEG", "ON"),
        ("GDAL_ENABLE_DRIVER_HFA", "ON"),
        ("GDAL_ENABLE_DRIVER_AAIGRID", "ON"),
        // For contour lines. GeoJSON and Shapefile are always there.
        ("OGR_ENABLE_DRIVER_DXF", "ON"),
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

/// Unpacks an archive without its `.md` and `.toml` files. rust-analyzer watches this folder for them: each one that appeared
/// or went made it check the workspace again and give up the check that was building GDAL, so that it never came to an end.
fn unpack(archive: &[u8], folder: &Path) -> std::io::Result<()> {
    for file in tar::Archive::new(flate2::read::GzDecoder::new(archive)).entries()? {
        let mut file = file?;
        let is_watched = (file.path()?.extension()).is_some_and(|it| it == "md" || it == "toml");
        if !is_watched {
            file.unpack_in(folder)?;
        }
    }
    Ok(())
}

/// Repairs what GDAL's readers do with damaged files.
fn repair_readers(gdal: &Path) {
    // The reader of ASCII grids goes on after a line that it cannot read. The next one starts again at the damage, so that
    // each further line takes twice as long: a file cut short hangs the program.
    change(
        &gdal.join("frmts/aaigrid/aaigriddataset.cpp"),
        &[(
            "                IReadBlock(nBlockXOff, iPrevLine - 1, nullptr);",
            "                if (IReadBlock(nBlockXOff, iPrevLine - 1, nullptr) != CE_None)
                    return CE_Failure;",
        )],
    );
    // When the list of blocks of an ERDAS Imagine file cannot be read, the next block is read all the same, from a place in
    // the part of the list that was never filled. Now every block is an error then.
    change(
        &gdal.join("frmts/hfa/hfa_p.h"),
        &[(
            "    CPLErr LoadBlockInfo();",
            "    bool bBlockInfoIsBad = false;
    CPLErr ReadBlockInfo();
    CPLErr LoadBlockInfo();",
        )],
    );
    change(
        &gdal.join("frmts/hfa/hfaband.cpp"),
        &[
            (
                "CPLErr HFABand::LoadBlockInfo()
",
                "CPLErr HFABand::LoadBlockInfo()
{
    if (panBlockFlag != nullptr)
        return CE_None;
    if (!bBlockInfoIsBad && ReadBlockInfo() == CE_None)
        return CE_None;
    bBlockInfoIsBad = true;
    CPLFree(panBlockStart);
    CPLFree(panBlockSize);
    CPLFree(panBlockFlag);
    panBlockStart = nullptr;
    panBlockSize = nullptr;
    panBlockFlag = nullptr;
    CPLError(CE_Failure, CPLE_AppDefined, \"Cannot read the list of blocks\");
    return CE_Failure;
}

CPLErr HFABand::ReadBlockInfo()
",
            ),
            // A block beyond the end of the file is passed off as zeros, which suits only a file that is being written.
            (
                "    if (VSIFReadL(pData, static_cast<size_t>(nBlockSize), 1, fpData) != 1)
    {
",
                "    if (VSIFReadL(pData, static_cast<size_t>(nBlockSize), 1, fpData) != 1)
    {
        if (psInfo->eAccess != HFA_Update)
        {
            CPLError(CE_Failure, CPLE_FileIO, \"The file ends inside a block\");
            return CE_Failure;
        }
",
            ),
        ],
    );
    // The blocks of a drawing can hold each other, and each copy can be a grid of copies: a few lines ask for more than any
    // memory holds. Now a drawing with more than a million copies is an error.
    let dxf = gdal.join("ogr/ogrsf_frmts/dxf");
    change(
        &dxf.join("ogr_dxf.h"),
        &[(
            "    bool PushBlockInsertion(const CPLString &osBlockName);
",
            "    bool PushBlockInsertion(const CPLString &osBlockName);

    int nBlockCopies = 0;

    bool HasTooManyCopies() const
    {
        return nBlockCopies > 1000000;
    }

    bool CountBlockCopy()
    {
        if (HasTooManyCopies())
            return false;
        nBlockCopies++;
        if (HasTooManyCopies())
            CPLError(CE_Failure, CPLE_AppDefined,
                     \"the drawing asks for more than a million copies of its blocks\");
        return !HasTooManyCopies();
    }
",
        )],
    );
    change(
        &dxf.join("ogrdxflayer.cpp"),
        &[
            (
                "         iSubFeat++)
    {
        OGRDXFFeature *poSubFeature =
            poBlock->apoFeatures[iSubFeat]->CloneDXFFeature();
",
                "         iSubFeat++)
    {
        if (!poDS->CountBlockCopy())
            break;
        OGRDXFFeature *poSubFeature =
            poBlock->apoFeatures[iSubFeat]->CloneDXFFeature();
",
            ),
            (
                "            if (GenerateINSERTFeatures())
            {
                m_oInsertState.m_iCurCol++;
",
                "            if (!poDS->CountBlockCopy())
                return nullptr;
            if (GenerateINSERTFeatures())
            {
                m_oInsertState.m_iCurCol++;
",
            ),
        ],
    );
}

/// A raster can name any other file as its overviews, and GDAL opens that: on another computer, which then learns who the user
/// is, and for writing when the raster is edited. Overviews and masks are only ever those in the raster or beside it, and
/// they are GeoTIFF files. Others, such as VRT, name files of their own.
fn refuse_named_files(gdal: &Path) {
    change(
        &gdal.join("gcore/gdaldefaultoverviews.cpp"),
        &[
            (
                "            poODS = GDALDataset::Open(
                osOvrFilename,
                GDAL_OF_RASTER |
                    (poDS->GetAccess() == GA_Update ? GDAL_OF_UPDATE : 0),
                nullptr, nullptr, papszInitSiblingFiles);",
                "            const char *const apszOnlyTiff[] = {\"GTiff\", nullptr};
            poODS = GDALDataset::Open(
                osOvrFilename,
                GDAL_OF_RASTER |
                    (poDS->GetAccess() == GA_Update ? GDAL_OF_UPDATE : 0),
                apszOnlyTiff, nullptr, papszInitSiblingFiles);",
            ),
            (
                "        const char *pszProxyOvrFilename =
            poDS->GetMetadataItem(\"OVERVIEW_FILE\", \"OVERVIEWS\");",
                "        const char *pszProxyOvrFilename = nullptr;",
            ),
            (
                "    poMaskDS = GDALDataset::Open(
        osMskFilename,
        GDAL_OF_RASTER | (poDS->GetAccess() == GA_Update ? GDAL_OF_UPDATE : 0),
        nullptr, nullptr, papszInitSiblingFiles);",
                "    const char *const apszOnlyTiff[] = {\"GTiff\", nullptr};
    poMaskDS = GDALDataset::Open(
        osMskFilename,
        GDAL_OF_RASTER | (poDS->GetAccess() == GA_Update ? GDAL_OF_UPDATE : 0),
        apszOnlyTiff, nullptr, papszInitSiblingFiles);",
            ),
        ],
    );
}

/// All files that are being written share GDAL's threads, and a finished job woke only one of those waiting for a job. When that
/// was another file than the one whose job it was, and no job followed, the right one waited forever. Now all of them look.
fn repair_threads(gdal: &Path) {
    change(
        &gdal.join("port/cpl_worker_thread_pool.cpp"),
        &[(
            "    nPendingJobs--;
    m_cv.notify_one();",
            "    nPendingJobs--;
    m_cv.notify_all();",
        )],
    );
    // All files share the threads of one pool. A forked process gets the pool without its threads, and would wait for them
    // forever. It leaves that one alone, also when it ends, and makes its own. Python forks for `multiprocessing` on Linux.
    change(
        &gdal.join("gcore/gdal_thread_pool.cpp"),
        &[
            (
                "#include <algorithm>\n",
                "#include <algorithm>\n#ifndef _WIN32\n#include <unistd.h>\n#endif\n",
            ),
            (
                "CPLWorkerThreadPool *GDALGetGlobalThreadPool(int nThreads)
{
    std::lock_guard oGuard(GetMutexThreadPool());
",
                "static void ForgetThreadPoolOfParent()
{
#ifndef _WIN32
    static pid_t nOwner = 0;
    const pid_t nProcess = getpid();
    if (nOwner != nProcess)
        gpoCompressThreadPool = nullptr;
    nOwner = nProcess;
#endif
}

CPLWorkerThreadPool *GDALGetGlobalThreadPool(int nThreads)
{
    std::lock_guard oGuard(GetMutexThreadPool());
    ForgetThreadPoolOfParent();
",
            ),
            (
                "void GDALDestroyGlobalThreadPool()
{
    std::lock_guard oGuard(GetMutexThreadPool());
",
                "void GDALDestroyGlobalThreadPool()
{
    std::lock_guard oGuard(GetMutexThreadPool());
    ForgetThreadPoolOfParent();
",
            ),
        ],
    );
}

/// LERC stores the lowest value of each block of 8 x 8 pixels in the smallest type that holds it, and tested that by casting
/// to the type and back. A cast to a type that cannot hold the value is undefined in C++, and Apple's clang on ARM took
/// 258 for a byte: it stored 2, and those 64 pixels came back 256 too low. Now each type is asked whether the value fits
/// before the cast.
fn repair_lerc(gdal: &Path) {
    change(
        &gdal.join("third_party/LercLib/Lerc2.h"),
        &[
            (
                "template<class T>
int Lerc2::TypeCode(T z, DataType& dtUsed) const
{
  Byte b = (Byte)z;",
                "template<class I, class T>
static inline I NarrowOrZero(T z)
{
  const double d = (double)z;
  return d >= (double)std::numeric_limits<I>::lowest() && d <= (double)std::numeric_limits<I>::max() ? (I)z : (I)0;
}

template<class T>
int Lerc2::TypeCode(T z, DataType& dtUsed) const
{
  Byte b = NarrowOrZero<Byte>(z);",
            ),
            (
                "      signed char c = (signed char)z;
      int tc = (T)c == z",
                "      signed char c = NarrowOrZero<signed char>(z);
      int tc = (T)c == z",
            ),
            (
                "      short s = (short)z;
      unsigned short us = (unsigned short)z;
      int tc = (T)b == z ? 3",
                "      short s = NarrowOrZero<short>(z);
      unsigned short us = NarrowOrZero<unsigned short>(z);
      int tc = (T)b == z ? 3",
            ),
            (
                "      unsigned short us = (unsigned short)z;
      int tc = (T)b == z ? 2",
                "      unsigned short us = NarrowOrZero<unsigned short>(z);
      int tc = (T)b == z ? 2",
            ),
            (
                "      short s = (short)z;
      int tc = (T)b == z ? 2 : (T)s == z ? 1 : 0;",
                "      short s = NarrowOrZero<short>(z);
      int tc = (T)b == z ? 2 : (T)s == z ? 1 : 0;",
            ),
            (
                "      short s = (short)z;
      int l = (int)z;
      float f = (float)z;",
                "      short s = NarrowOrZero<short>(z);
      int l = NarrowOrZero<int>(z);
      float f = NarrowOrZero<float>(z);",
            ),
        ],
    );
}

/// After a fork, PROJ opens its database again in the new process. It did so by the name the open database has, which for the
/// database inside the program names a part of memory that was closed just before: the open failed, and the next question to
/// the database read through a null pointer. A process forked by Python's `multiprocessing` crashed when it calculated.
/// GDAL asks only one thread to close its database after a fork, so the others take this way. Now PROJ opens again by the
/// name it was given.
fn reopen_after_fork(proj: &Path) {
    change(
        &proj.join("src/iso19111/factory.cpp"),
        &[
            (
                "    std::string databasePath_{};\n",
                "    std::string databasePath_{};\n    std::string openedPath_{};\n",
            ),
            (
                "        closeDB();\n        open(databasePath_, pjCtxt_);",
                "        closeDB();\n        open(openedPath_, pjCtxt_);",
            ),
            (
                "    sqlite_handle_ = SQLiteHandleCache::get().getHandle(path, ctx);\n",
                "    sqlite_handle_ = SQLiteHandleCache::get().getHandle(path, ctx);\n    openedPath_ = path;\n",
            ),
        ],
    );
}

/// Replaces text in a file of GDAL or PROJ, which must hold each of the old ones once.
fn change(file: &Path, changes: &[(&str, &str)]) {
    let name = file.display();
    let mut code =
        fs::read_to_string(file).unwrap_or_else(|error| panic!("cannot read {name}: {error}"));
    for (old, new) in changes {
        assert_eq!(
            code.matches(old).count(),
            1,
            "{name} has changed: see whether it still needs to be repaired"
        );
        code = code.replace(old, new);
    }
    fs::write(file, code).unwrap_or_else(|error| panic!("cannot change {name}: {error}"));
}

/// Puts the files of a newer libpng in the place of those that GDAL brings.
fn renew_png(out: &Path, gdal: &Path) {
    let new = out.join(format!("libpng-{}", downloads::PNG_VERSION));
    let old = gdal.join("frmts/png/libpng");
    let mut renewed = 0;
    for entry in fs::read_dir(&old).expect("GDAL has a folder for libpng") {
        let path = entry.expect("cannot read a folder").path();
        let is_code = path.extension().is_some_and(|it| it == "c" || it == "h");
        let name = path.file_name().expect("a file has a name");
        // GDAL's own, and the settings that follow below.
        if !is_code || name == "gdal_libpng_symbol_rename.h" || name == "pnglibconf.h" {
            continue;
        }
        fs::copy(new.join(name), &path)
            .unwrap_or_else(|error| panic!("cannot copy {}: {error}", name.display()));
        renewed += 1;
    }
    assert!(renewed > 0, "GDAL has no libpng in {}", old.display());

    let settings = fs::read_to_string(new.join("scripts/pnglibconf.h.prebuilt"))
        .expect("cannot read the settings of libpng");
    let end = settings
        .rfind("#endif")
        .expect("the settings end with #endif");
    // What GDAL adds to them.
    let settings = format!(
        "{}#undef PNG_READ_INT_FUNCTIONS_SUPPORTED\n\
         #ifdef RENAME_INTERNAL_PNG_SYMBOLS\n\
         #include \"gdal_libpng_symbol_rename.h\"\n\
         #endif\n{}",
        &settings[..end],
        &settings[end..]
    );
    fs::write(old.join("pnglibconf.h"), settings).expect("cannot write the settings of libpng");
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
    // `unpack` leaves them out.
    change(
        &source.join("CMakeLists.txt"),
        &[(
            "set(docfiles COPYING NEWS.md AUTHORS.md)",
            "set(docfiles COPYING)",
        )],
    );
    reopen_after_fork(&source);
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
        // So that a coordinate system cannot name a grid on the disk or on another computer.
        ("USE_ONLY_EMBEDDED_RESOURCE_FILES", "ON"),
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
