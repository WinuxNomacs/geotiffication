//! What is built into the program from elsewhere. Shared by build.rs, which checks and unpacks it, and by
//! `cargo xtask fetch`, which downloads it.

#![allow(dead_code)] // Neither of the two uses everything.

/// A file to download, and the checksum that it must have.
pub struct Download {
    /// Where it is kept, relative to the workspace root.
    pub path: String,
    pub url: String,
    pub sha256: &'static str,
}

/// To update GDAL, PROJ or libpng, change both values. The release page of GDAL and PROJ lists the digest. That of libpng
/// is of the file that SourceForge has, whose contents are compared with the tag on GitHub.
pub const GDAL_VERSION: &str = "3.13.4";
const GDAL_SHA256: &str = "5322358853bffd5d62f1123cfffb54197cfef71fb750fc5b5d549ad795f005ca";
pub const PROJ_VERSION: &str = "9.9.0";
const PROJ_SHA256: &str = "791a0610547eeabb17006cfd49cdbd2034f3240f47ed5e88a1031811f4e2bcf3";
/// Takes the place of the copy inside GDAL, which is 1.6.43 and has known security holes. Leave it out once GDAL has this
/// version or a later one.
pub const PNG_VERSION: &str = "1.6.59";
const PNG_SHA256: &str = "86a3e4b501f7f50e392c4e456ea158893e9a595b1c63eb88c7bb9f6cf8772dad";

/// The datum grids, from the commit of the release 1.25.0 of OSGeo/PROJ-data. Their licences are in NOTICES.md.
const GRIDS_COMMIT: &str = "cdab44864a36a9f3c3e90a36637c5d8a86e624c6";
pub const GRIDS_FOLDER: &str = "third_party/grids";
const GRIDS: &[(&str, &str)] = &[
    (
        "au_icsm_A66_National_13_09_01.tif",
        "3734a647f24ae6424ffd55253d6b28df9035c04e530b54f66011d1abd2e924ca",
    ),
    (
        "ca_nrc_ntv2_0.tif",
        "1c71996385fc51b4bcfb0d9119ebf4f14d632987cb116127c2110840cdbc0897",
    ),
    (
        "de_adv_BETA2007.tif",
        "46e681fcc7d022dde1db1f9d0a3426a9bfb1d4a151af69a81b3c30104c9388e2",
    ),
    (
        "es_ign_SPED2ETV2.tif",
        "61896f5d74bdc7c1d5850839ae743b08e19f9a627e8febb4ac93353ded835961",
    ),
    (
        "fr_ign_gr3df97a.tif",
        "63a13d7a38f9e0fc1edcbff8fc2248cc4e1a80a8df5fe3b43a0c11a6393c5544",
    ),
    (
        "fr_ign_ntf_r93.tif",
        "0aa738b3e00fd2d64f8e3cd0e76034d4792374624fa0e133922433c9491bbf2a",
    ),
    (
        "nz_linz_nzgd2kgrid0005.tif",
        "d4d9649bfbc55bbbeb7636fa26f300045123d97a3ab01dec3bf2982eae86cbb2",
    ),
    (
        "uk_os_OSTN15_NTv2_OSGBtoETRS.tif",
        "5d6ed64d2119952c4c559fa1fccbc594b6520fc3ec3ef2fc10be13202c4384fa",
    ),
    (
        "us_noaa_hawaii.tif",
        "9b6ea84f0d1e8cbf619aec5eb361bb735b95bf42c5f5085c3342d2e53d2bbfe6",
    ),
    (
        "us_noaa_nadcon5_nad27_nad83_1986_alaska.tif",
        "5a71a9bcd73ad0011561d72288e100917bfe6295673e524008b295acbef2447c",
    ),
    (
        "us_noaa_nadcon5_nad27_nad83_1986_conus.tif",
        "c7d587e0d0b39b9f46c7de850b9a6a468c17b7139f82a313aa43aa4a64d94fa8",
    ),
    (
        "us_noaa_nadcon5_ohd_nad83_1986_hawaii.tif",
        "2f1679167e4343f0585448e9f1afb29f53f2fe6534c1be2075c5482fcba7c33d",
    ),
    (
        "us_noaa_nadcon5_pr40_nad83_1986_prvi.tif",
        "91a00353598a30ffc24d3d00e3295da0a95ee378cc3dbcc1d149c6c75ace3931",
    ),
    (
        "us_noaa_prvi.tif",
        "b2d96872b2600324eb1df8edd2af61cac747f4732e10bbde0152bb0857a657e2",
    ),
    (
        "us_noaa_stgeorge.tif",
        "8d34c59a8f0d700b1b723b146c6a24ca6634fc6773beede4219e4ddd7c92f07b",
    ),
    (
        "us_noaa_stlrnc.tif",
        "f4d4ea213072b7c02bd463ee2a1305479a60c7eba2615f008df65a3b29ace749",
    ),
    (
        "us_noaa_stpaul.tif",
        "c293a6c1ac33d3cfe41dd911c1c0ea813c429c29e0d56574048318c5392b58df",
    ),
];

pub fn gdal() -> Download {
    Download {
        path: format!("third_party/gdal-{GDAL_VERSION}.tar.gz"),
        url: format!(
            "https://github.com/OSGeo/gdal/releases/download/v{GDAL_VERSION}/gdal-{GDAL_VERSION}.tar.gz"
        ),
        sha256: GDAL_SHA256,
    }
}

pub fn proj() -> Download {
    Download {
        path: format!("third_party/proj-{PROJ_VERSION}.tar.gz"),
        url: format!(
            "https://github.com/OSGeo/PROJ/releases/download/{PROJ_VERSION}/proj-{PROJ_VERSION}.tar.gz"
        ),
        sha256: PROJ_SHA256,
    }
}

pub fn png() -> Download {
    Download {
        path: format!("third_party/libpng-{PNG_VERSION}.tar.gz"),
        url: format!(
            "https://downloads.sourceforge.net/project/libpng/libpng16/{PNG_VERSION}/libpng-{PNG_VERSION}.tar.gz"
        ),
        sha256: PNG_SHA256,
    }
}

pub fn grids() -> impl Iterator<Item = Download> {
    GRIDS.iter().map(|(name, sha256)| {
        // Such as "us_noaa", the country and the agency, which is also the folder it is in.
        let agency: Vec<&str> = name.splitn(3, '_').take(2).collect();
        Download {
            path: format!("{GRIDS_FOLDER}/{name}"),
            url: format!(
                "https://raw.githubusercontent.com/OSGeo/PROJ-data/{GRIDS_COMMIT}/{}/{name}",
                agency.join("_")
            ),
            sha256,
        }
    })
}

impl Download {
    /// Whether these are the bytes it must have.
    pub fn is_genuine(&self, bytes: &[u8]) -> bool {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(bytes);
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        digest == self.sha256
    }
}
