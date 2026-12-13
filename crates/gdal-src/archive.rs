// The GDAL release this project builds. Shared by build.rs, which checks and unpacks it, and by `cargo xtask fetch`,
// which downloads it. To update: change both values; the release page on GitHub lists the digest.

pub const VERSION: &str = "3.13.4";
pub const SHA256: &str = "5322358853bffd5d62f1123cfffb54197cfef71fb750fc5b5d549ad795f005ca";

/// Where the archive is kept, relative to the workspace root.
pub fn path() -> String {
    format!("third_party/gdal-{VERSION}.tar.gz")
}

/// Whether these are the bytes of the release named above.
pub fn is_genuine(bytes: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    digest == SHA256
}
