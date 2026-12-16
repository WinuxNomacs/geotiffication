use std::ffi::{CString, OsString};
use std::fs::{self, OpenOptions};
use std::iter;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::error::{Error, Result};

/// Files GDAL keeps beside a GeoTIFF, by what they add to its name. They describe the pixels of that one file.
pub(crate) const COMPANIONS: [&str; 4] = [".aux.xml", ".msk", ".msk.ovr", ".ovr"];

/// The files that a Shapefile consists of beside the `.shp`, by what they have in place of that ending. Not every one is
/// always there: the last ones are made by other programs, and describe the lines of the file they lie beside.
pub(crate) const SHAPEFILE: [&str; 10] = [
    "shx", "dbf", "prj", "cpg", "qix", "sbn", "sbx", "qpj", "qmd", "shp.xml",
];

/// A file being written. It takes its final name only when [`NewFile::finish`] is called, so an interrupted or failed
/// write leaves whatever was there as it was.
pub(crate) struct NewFile {
    /// Lies beside the result, so that moving the file out needs no copying. Deleted with everything in it on drop. Only
    /// when the program is killed does it stay behind, so its name says what it is.
    folder: TempDir,
    unfinished: PathBuf,
    result: PathBuf,
    /// The endings of the files that belong to it, in place of its own.
    others: &'static [&'static str],
    overwrite: bool,
}

impl NewFile {
    /// `sources` are the files the result is made from: it can never replace one of them.
    pub(crate) fn create(result: &Path, sources: &[&Path], overwrite: bool) -> Result<Self> {
        NewFile::create_with(result, &[], sources, overwrite)
    }

    /// For a result of several files, which have these endings in place of its own.
    pub(crate) fn create_with(
        result: &Path,
        others: &'static [&'static str],
        sources: &[&Path],
        overwrite: bool,
    ) -> Result<Self> {
        let mut result = std::path::absolute(result).map_err(cannot)?;
        // Write to where a link points, rather than replace the link.
        if fs::symlink_metadata(&result).is_ok_and(|found| found.is_symlink()) {
            result = fs::canonicalize(&result).map_err(cannot)?;
        }
        if result.is_dir() {
            return Err(Error::new("it is a folder"));
        }
        let all = iter::once(result.clone())
            .chain(beside(&result, others))
            .chain(companions(&result));
        for file in all {
            let Ok(existing) = fs::canonicalize(&file) else {
                continue;
            };
            for source in sources {
                if fs::canonicalize(source).is_ok_and(|source| source == existing) {
                    return Err(Error::new(match file == result {
                        true => "it is the file being read".to_owned(),
                        false => format!(
                            "{} is being read, and would be taken for a part of it",
                            file.display()
                        ),
                    }));
                }
            }
        }
        refuse_existing(&result, others, overwrite)?;
        let (Some(parent), Some(name)) = (result.parent(), result.file_name()) else {
            return Err(Error::new("it has no file name"));
        };
        if !parent.is_dir() {
            return Err(Error::new(format!(
                "there is no folder {}",
                parent.display()
            )));
        }
        let folder = tempfile::Builder::new()
            .prefix("geotiffy-unfinished-")
            .tempdir_in(parent)
            .map_err(|error| {
                Error::new(format!("cannot write in {}: {}", parent.display(), error))
            })?;
        Ok(NewFile {
            unfinished: folder.path().join(name),
            folder,
            result,
            others,
            overwrite,
        })
    }

    /// Where to write for now. No file exists there yet.
    pub(crate) fn path(&self) -> &Path {
        &self.unfinished
    }

    /// The bytes free on the disk, if the system says.
    pub(crate) fn free_space(&self) -> Option<u64> {
        let folder = CString::new(self.folder.path().to_str()?).ok()?;
        // SAFETY: the name ends with a zero and outlives the call.
        let free = unsafe { gdal_sys::VSIGetDiskFreeSpace(folder.as_ptr()) };
        u64::try_from(free).ok()
    }

    /// Gives the file its name. It must be complete and closed.
    pub(crate) fn finish(self) -> Result<()> {
        // On the disk first, then renamed: otherwise a power cut could leave the new name on an empty file.
        let sides = || {
            let of = |file: &Path| beside(file, self.others).chain(companions(file));
            of(&self.unfinished).zip(of(&self.result))
        };
        let others = sides().map(|(new, _)| new).filter(|file| file.exists());
        for file in iter::once(self.unfinished.clone()).chain(others) {
            (OpenOptions::new().read(true).write(true).open(file))
                .and_then(|file| file.sync_all())
                .map_err(cannot)?;
        }
        refuse_existing(&self.result, self.others, self.overwrite)?;
        if let Err(failure) = self.swap_in(sides()) {
            let error = cannot(failure.error);
            if failure.is_undone {
                return Err(error);
            }
            let kept = self.folder.keep();
            return Err(Error::new(format!(
                "{error}. Some of the old files could not be put back: they are in {}",
                kept.display()
            )));
        }
        #[cfg(unix)]
        if let Some(parent) = self.result.parent() {
            // The new name itself. Some network disks refuse this, and the file is complete either way.
            let _ = fs::File::open(parent).and_then(|folder| folder.sync_all());
        }
        // A folder that cannot be removed is litter, not a failed write.
        let _ = self.folder.close();
        Ok(())
    }

    /// Gives the old file and those that belong to it a second name beside the first, and returns that. They keep it when
    /// the new file takes their place.
    pub(crate) fn keep_old(&self) -> Result<PathBuf> {
        let stem = self.result.file_stem().unwrap_or_default();
        let ending = self.result.extension();
        let names = (1..).map(|number| {
            let mut name = stem.to_owned();
            name.push(match number {
                1 => ".old".to_owned(),
                _ => format!(".old-{number}"),
            });
            if let Some(ending) = ending {
                name.push(".");
                name.push(ending);
            }
            self.result.with_file_name(name)
        });
        let is_free = |name: &PathBuf| {
            let mut all = iter::once(name.clone()).chain(companions(name));
            all.all(|file| fs::symlink_metadata(file).is_err())
        };
        let name = (names.take(1000).find(is_free))
            .ok_or_else(|| Error::new("there are too many old files beside it"))?;
        let mut made = Vec::new();
        let files = iter::once(self.result.clone()).chain(companions(&self.result));
        let kept = (files.zip(iter::once(name.clone()).chain(companions(&name))))
            .filter(|(from, _)| from.exists())
            .try_for_each(|(from, to)| {
                // Where the disk knows no second names, a copy does the same.
                fs::hard_link(&from, &to).or_else(|_| fs::copy(&from, &to).map(|_| ()))?;
                made.push(to);
                Ok(())
            });
        kept.map_err(|error: std::io::Error| {
            for file in made {
                let _ = fs::remove_file(file);
            }
            cannot(error).context("the old file cannot be kept")
        })?;
        Ok(name)
    }

    /// Puts the files that belong to the main one in the places of the old ones, which are kept until all have their names.
    /// The main file comes last, since a program that finds it looks for the others. It replaces the old one in one step.
    fn swap_in(
        &self,
        sides: impl Iterator<Item = (PathBuf, PathBuf)>,
    ) -> std::result::Result<(), Unswapped> {
        let mut old = Vec::new();
        let mut new = Vec::new();
        let swapped = sides.enumerate().try_for_each(|(index, (from, to))| {
            if to.exists() {
                let aside = self.folder.path().join(format!("old-{index}"));
                fs::rename(&to, &aside)?;
                old.push((aside, to.clone()));
            }
            if from.exists() {
                fs::rename(&from, &to)?;
                new.push(to);
            }
            Ok(())
        });
        let swapped = swapped.and_then(|()| fs::rename(&self.unfinished, &self.result));
        swapped.map_err(|error| {
            for file in new {
                let _ = fs::remove_file(file);
            }
            let outcomes: Vec<_> = (old.into_iter())
                .map(|(aside, to)| fs::rename(aside, to))
                .collect();
            Unswapped {
                error,
                is_undone: outcomes.iter().all(std::io::Result::is_ok),
            }
        })
    }
}

/// Why files could not take the places of others, and whether those are back where they were.
struct Unswapped {
    error: std::io::Error,
    is_undone: bool,
}

/// The files that GDAL would keep beside this one.
fn companions(file: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let file = file.to_owned();
    (COMPANIONS.iter()).map(move |suffix| with_suffix(&file, suffix))
}

/// Files that belong to one, with these endings in place of its own.
fn beside(file: &Path, endings: &'static [&'static str]) -> impl Iterator<Item = PathBuf> + use<> {
    let file = file.to_owned();
    endings
        .iter()
        .map(move |ending| file.with_extension(ending))
}

fn refuse_existing(result: &Path, others: &'static [&'static str], overwrite: bool) -> Result<()> {
    if overwrite {
        return Ok(());
    }
    if result.exists() {
        return Err(Error::new("it exists already"));
    }
    for file in companions(result).chain(beside(result, others)) {
        if file.exists() {
            return Err(Error::new(format!(
                "{} exists already, and would be taken for a part of it",
                file.display()
            )));
        }
    }
    Ok(())
}

pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

fn cannot(error: std::io::Error) -> Error {
    Error::new(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_that_is_not_finished_leaves_no_trace() {
        let folder = tempfile::tempdir().unwrap();
        let result = folder.path().join("map.tif");
        fs::write(&result, "old").unwrap();
        let new = NewFile::create(&result, &[], true).unwrap();
        fs::write(new.path(), "half").unwrap();
        drop(new);
        assert_eq!(names(folder.path()), ["map.tif"]);
        assert_eq!(fs::read(&result).unwrap(), b"old");
    }

    #[test]
    fn a_finished_file_replaces_the_old_one_and_what_described_it() {
        let folder = tempfile::tempdir().unwrap();
        let result = folder.path().join("map.tif");
        for name in ["map.tif", "map.tif.ovr", "map.tif.aux.xml"] {
            fs::write(folder.path().join(name), "old").unwrap();
        }
        let new = NewFile::create(&result, &[], true).unwrap();
        fs::write(new.path(), "new").unwrap();
        fs::write(with_suffix(new.path(), ".aux.xml"), "new").unwrap();
        new.finish().unwrap();
        assert_eq!(names(folder.path()), ["map.tif", "map.tif.aux.xml"]);
        for name in names(folder.path()) {
            assert_eq!(fs::read(folder.path().join(name)).unwrap(), b"new");
        }
    }

    const SIDES: &[&str] = &["shx", "dbf", "qix"];

    fn write_all(file: &Path, endings: &[&str], text: &str) {
        for ending in endings {
            fs::write(file.with_extension(ending), text).unwrap();
        }
    }

    #[test]
    fn several_files_take_the_places_of_the_old_ones_together() {
        let folder = tempfile::tempdir().unwrap();
        let result = folder.path().join("lines.shp");
        write_all(&result, &["shp", "dbf", "qix", "txt"], "old");
        let new = NewFile::create_with(&result, SIDES, &[], true).unwrap();
        write_all(new.path(), &["shp", "shx", "dbf"], "new");
        new.finish().unwrap();
        // The index was about the old lines. A file that is none of them stays.
        let found = names(folder.path());
        assert_eq!(found, ["lines.dbf", "lines.shp", "lines.shx", "lines.txt"]);
        for name in &found[..3] {
            assert_eq!(fs::read(folder.path().join(name)).unwrap(), b"new");
        }
    }

    #[test]
    fn when_one_of_several_files_cannot_be_replaced_all_old_ones_stay() {
        let folder = tempfile::tempdir().unwrap();
        let result = folder.path().join("lines.shp");
        write_all(&result, &["shp", "dbf"], "old");
        let new = NewFile::create_with(&result, SIDES, &[], true).unwrap();
        write_all(new.path(), &["shp", "shx", "dbf"], "new");
        fs::write(result.with_extension("qix"), "old").unwrap();
        // No file can take the place of a folder that holds something.
        let in_the_way = new.folder.path().join("old-2");
        fs::create_dir(&in_the_way).unwrap();
        fs::write(in_the_way.join("file"), "").unwrap();
        assert!(new.finish().is_err());
        assert_eq!(
            names(folder.path()),
            ["lines.dbf", "lines.qix", "lines.shp"]
        );
        for ending in ["shp", "dbf", "qix"] {
            assert_eq!(fs::read(result.with_extension(ending)).unwrap(), b"old");
        }
    }

    #[test]
    fn no_file_of_several_replaces_one_without_permission_or_is_a_source() {
        let folder = tempfile::tempdir().unwrap();
        let result = folder.path().join("lines.shp");
        let table = result.with_extension("dbf");
        let new = NewFile::create_with(&result, SIDES, &[], false).unwrap();
        write_all(new.path(), &["shp", "dbf"], "new");
        fs::write(&table, "old").unwrap();
        assert!(new.finish().is_err());
        assert!(NewFile::create_with(&result, SIDES, &[], false).is_err());
        assert!(NewFile::create_with(&result, SIDES, &[&table], true).is_err());
        assert_eq!(names(folder.path()), ["lines.dbf"]);
    }

    #[test]
    fn nothing_is_replaced_without_permission() {
        let folder = tempfile::tempdir().unwrap();
        let result = folder.path().join("map.tif");
        let companion = folder.path().join("map.tif.ovr");
        for existing in [&result, &companion] {
            // Also when it appears while the new file is being written.
            let new = NewFile::create(&result, &[], false).unwrap();
            fs::write(new.path(), "new").unwrap();
            fs::write(existing, "old").unwrap();
            assert!(NewFile::create(&result, &[], false).is_err());
            assert!(new.finish().is_err());
            assert_eq!(fs::read(existing).unwrap(), b"old");
            fs::remove_file(existing).unwrap();
        }
        assert!(names(folder.path()).is_empty());
    }

    #[test]
    fn a_result_is_never_one_of_its_sources() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("map.tif");
        fs::write(&source, "source").unwrap();
        fs::create_dir(folder.path().join("sub")).unwrap();
        let roundabout = folder.path().join("sub").join("..").join("map.tif");
        for result in [&source, &roundabout] {
            assert!(NewFile::create(result, &[&source], true).is_err());
        }
        assert_eq!(fs::read(&source).unwrap(), b"source");
    }

    #[test]
    fn a_source_that_would_belong_to_the_result_is_never_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let result = folder.path().join("map.tif");
        for suffix in COMPANIONS {
            let source = with_suffix(&result, suffix);
            fs::write(&source, "source").unwrap();
            assert!(NewFile::create(&result, &[&source], true).is_err());
            fs::remove_file(&source).unwrap();
        }
    }
}
