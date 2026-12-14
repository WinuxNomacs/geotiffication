use std::error::Error;
use std::path::Path;

use geotiffication_core::Raster;

use crate::progress::Progress;

pub fn run(file: &Path, replace: bool) -> Result<(), Box<dyn Error>> {
    let raster = Raster::open(file)?;
    let overviews = {
        let mut progress = Progress::new("Building overviews");
        raster.build_overviews(replace, &mut |done| progress.update(done))?
    };
    // Those that are there can only be replaced once nothing reads them.
    drop(raster);
    match overviews.install()? {
        None => Ok(()),
        // The window can use them for as long as it is open. Here they would be gone at once.
        Some(temporary) => Err(format!(
            "cannot keep the overviews of {}: {}",
            file.display(),
            temporary.reason
        )
        .into()),
    }
}
