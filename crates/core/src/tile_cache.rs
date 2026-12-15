//! Tiles kept on disk, for as long as their service allows, so that a view seen before is not downloaded again.
//!
//! Each tile is one file: a first line that names the format, a line of JSON with what the service said about it, then
//! its bytes as they came. A file is written whole under another name, then renamed, so that a reader never sees half
//! of one. The files are read as untrusted: a damaged one is downloaded again.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::basemap::TileNumber;

/// The first line of every file.
const FORMAT: &[u8] = b"geotiffy tile 1\n";

/// The most bytes of the line about a tile.
const LONGEST_HEADER: usize = 4096;

/// The most bytes of a tile.
pub(crate) const LARGEST_TILE: usize = 2 * 1024 * 1024;

/// When more is kept, the tiles used longest ago are deleted until this much is left.
pub(crate) const MOST_KEPT: u64 = 500 * 1024 * 1024;
const KEPT_AFTER_PRUNING: u64 = MOST_KEPT / 10 * 8;

/// What a service said about a tile, and the tile.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Kept {
    /// `None` when the service has no such tile.
    pub bytes: Option<Vec<u8>>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// Seconds since 1970. Until then it is used without asking the service.
    pub fresh_until: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    has_tile: bool,
    etag: Option<String>,
    last_modified: Option<String>,
    fresh_until: u64,
}

pub(crate) struct TileCache {
    folder: PathBuf,
}

pub(crate) fn now() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |since| since.as_secs())
}

impl TileCache {
    pub fn new(folder: PathBuf) -> TileCache {
        TileCache { folder }
    }

    /// Each service has a folder of its own, named after its address.
    fn file(&self, url: &str, tile: TileNumber) -> PathBuf {
        let mut file = self.folder.join(format!("{:016x}", fnv(url.as_bytes())));
        file.push(tile.level.to_string());
        file.push(tile.x.to_string());
        file.push(tile.y.to_string());
        file
    }

    /// The tile as it was kept, also when it is no longer fresh. `None` when none is kept, or the file is damaged.
    pub fn get(&self, url: &str, tile: TileNumber) -> Option<Kept> {
        let file = self.file(url, tile);
        let kept = read(&file)?;
        // Its time of change says when it was used last.
        let _ = File::options()
            .write(true)
            .open(&file)
            .and_then(|opened| opened.set_modified(SystemTime::now()));
        Some(kept)
    }

    pub fn put(&self, url: &str, tile: TileNumber, kept: &Kept) -> std::io::Result<()> {
        let file = self.file(url, tile);
        let folder = file.parent().unwrap_or(Path::new(""));
        fs::create_dir_all(folder)?;
        let header = Header {
            has_tile: kept.bytes.is_some(),
            etag: kept.etag.clone(),
            last_modified: kept.last_modified.clone(),
            fresh_until: kept.fresh_until,
        };
        let header = serde_json::to_vec(&header)?;
        let mut new = tempfile::NamedTempFile::new_in(folder)?;
        new.write_all(FORMAT)?;
        new.write_all(&header)?;
        new.write_all(b"\n")?;
        new.write_all(kept.bytes.as_deref().unwrap_or_default())?;
        new.persist(&file).map_err(|error| error.error)?;
        Ok(())
    }

    /// Deletes the tiles used longest ago while more than [`MOST_KEPT`] bytes are kept.
    pub fn prune(&self) {
        self.prune_to(MOST_KEPT, KEPT_AFTER_PRUNING);
    }

    fn prune_to(&self, most: u64, after: u64) {
        let mut files = Vec::new();
        // A folder for each service, level and column.
        collect(&self.folder, 3, &mut files);
        let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
        if total <= most {
            return;
        }
        files.sort_by_key(|(used, _, _)| *used);
        for (_, size, file) in files {
            if total <= after {
                break;
            }
            if fs::remove_file(&file).is_ok() {
                total -= size;
            }
        }
    }
}

/// The files below a folder, `depth` folders down, with when they were used last and their size.
fn collect(folder: &Path, depth: u32, files: &mut Vec<(SystemTime, u64, PathBuf)>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(about) = entry.metadata() else {
            continue;
        };
        if about.is_dir() && depth > 0 {
            collect(&entry.path(), depth - 1, files);
        } else if about.is_file() && depth == 0 {
            let used = about.modified().unwrap_or(UNIX_EPOCH);
            files.push((used, about.len(), entry.path()));
        }
    }
}

fn read(file: &Path) -> Option<Kept> {
    let opened = File::open(file).ok()?;
    let most = (FORMAT.len() + LONGEST_HEADER + 1 + LARGEST_TILE) as u64;
    let mut content = Vec::new();
    opened.take(most + 1).read_to_end(&mut content).ok()?;
    if content.len() as u64 > most {
        return None;
    }
    let rest = content.strip_prefix(FORMAT)?;
    let end = rest
        .iter()
        .take(LONGEST_HEADER + 1)
        .position(|&byte| byte == b'\n')?;
    let header: Header = serde_json::from_slice(&rest[..end]).ok()?;
    let bytes = &rest[end + 1..];
    if bytes.len() > LARGEST_TILE || (!header.has_tile && !bytes.is_empty()) {
        return None;
    }
    Some(Kept {
        bytes: header.has_tile.then(|| bytes.to_vec()),
        etag: header.etag,
        last_modified: header.last_modified,
        fresh_until: header.fresh_until,
    })
}

/// FNV-1a: a short, stable name for the folder of a service. It need not resist anyone.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://tiles.example.org/{z}/{x}/{y}.png";
    const TILE: TileNumber = TileNumber {
        level: 3,
        x: 4,
        y: 5,
    };

    fn kept(bytes: Option<&[u8]>) -> Kept {
        Kept {
            bytes: bytes.map(<[u8]>::to_vec),
            etag: Some("\"abc\"".into()),
            last_modified: None,
            fresh_until: 1_000,
        }
    }

    #[test]
    fn a_kept_tile_is_read_back_and_a_damaged_file_is_not_used() {
        let folder = tempfile::tempdir().unwrap();
        let cache = TileCache::new(folder.path().into());
        assert_eq!(cache.get(URL, TILE), None);
        cache.put(URL, TILE, &kept(Some(b"tile\nbytes"))).unwrap();
        assert_eq!(cache.get(URL, TILE), Some(kept(Some(b"tile\nbytes"))));
        cache.put(URL, TILE, &kept(None)).unwrap();
        assert_eq!(cache.get(URL, TILE), Some(kept(None)));
        let other = TileNumber { y: 6, ..TILE };
        assert_eq!(cache.get(URL, other), None);
        assert_eq!(
            cache.get("https://other.example.org/{z}/{x}/{y}.png", TILE),
            None
        );

        let file = cache.file(URL, TILE);
        for damaged in [
            b"".to_vec(),
            b"geotiffy tile 1\n".to_vec(),
            b"geotiffy tile 9\n{}\n".to_vec(),
            b"geotiffy tile 1\n{\"has_tile\":true}\nbytes".to_vec(),
            b"geotiffy tile 1\n{\"has_tile\":false,\"etag\":null,\"last_modified\":null,\"fresh_until\":1}\nbytes"
                .to_vec(),
            [FORMAT, &[b' '; LONGEST_HEADER + 10]].concat(),
            [FORMAT, b"{\"has_tile\":true,\"etag\":null,\"last_modified\":null,\"fresh_until\":1}\n"]
                .concat()
                .into_iter()
                .chain(std::iter::repeat_n(0, LARGEST_TILE + 1))
                .collect(),
        ] {
            fs::write(&file, &damaged).unwrap();
            assert!(cache.get(URL, TILE).is_none(), "{:?}", &damaged[..damaged.len().min(80)]);
        }
    }

    #[test]
    fn pruning_deletes_the_tiles_used_longest_ago() {
        let folder = tempfile::tempdir().unwrap();
        let cache = TileCache::new(folder.path().into());
        let tiles: Vec<TileNumber> = (0..6).map(|x| TileNumber { x, ..TILE }).collect();
        let long_ago = SystemTime::now() - std::time::Duration::from_secs(3600);
        for (index, &tile) in tiles.iter().enumerate() {
            cache.put(URL, tile, &kept(Some(&[0; 1000]))).unwrap();
            let file = File::options()
                .write(true)
                .open(cache.file(URL, tile))
                .unwrap();
            file.set_modified(long_ago + std::time::Duration::from_secs(index as u64))
                .unwrap();
        }
        // Reading the first one makes it the one used last.
        assert!(cache.get(URL, tiles[0]).is_some());
        let size = fs::metadata(cache.file(URL, tiles[0])).unwrap().len();
        cache.prune_to(6 * size, 3 * size);
        // Looked at without reading, which would make them used.
        assert!(
            tiles.iter().all(|&tile| cache.file(URL, tile).exists()),
            "nothing is over"
        );
        cache.prune_to(5 * size, 3 * size);
        let left: Vec<u32> = (tiles.iter())
            .filter(|&&tile| cache.file(URL, tile).exists())
            .map(|tile| tile.x)
            .collect();
        assert_eq!(left, [0, 4, 5]);
    }
}
