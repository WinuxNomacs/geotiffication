use std::error::Error;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use clap::Args;
use geotiffy_core::{
    Features, LayerContent, MapPicture, PlacedRaster, Project, ProjectLayer, Raster, Service,
    VectorStyle, Web,
};

use crate::output;

#[derive(Args)]
pub struct Arguments {
    /// The file or the project to draw. It is only read
    file: PathBuf,
    /// The PNG file to write
    result: PathBuf,
    /// A style saved by the window. Without it, the one kept beside the file is used, or else the first look
    #[arg(long)]
    style: Option<PathBuf>,
    /// The longer side of the picture in pixels. It is never finer than the file itself
    #[arg(long, default_value_t = 2000, value_parser = clap::value_parser!(u32).range(1..=10_000))]
    size: u32,
    /// A basemap under everything, whose tiles are downloaded: openstreetmap, sentinel-2-cloudless, or the address
    /// of another service with {z}, {x} and {y} where the level, column and row of a tile go
    #[arg(long, value_name = "SERVICE")]
    basemap: Option<String>,
    /// Open the files of a project that lie on other computers, which Windows offers your login. Only for a project
    /// you trust
    #[arg(long)]
    other_computers: bool,
    /// Replace the result if it exists
    #[arg(long)]
    overwrite: bool,
}

pub fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let basemap = arguments.basemap.as_deref().map(service).transpose()?;
    let own: Vec<Service> = basemap
        .iter()
        .filter(|service| service.key.is_none())
        .cloned()
        .collect();
    let size = arguments.size as usize;
    let below = |service: Service| ProjectLayer {
        name: service.name.clone(),
        is_visible: true,
        opacity: 1.0,
        content: LayerContent::Basemap(service),
    };
    let (picture, layers) = if Project::is_project(&arguments.file) {
        if arguments.style.is_some() {
            return Err(
                "a project has the styles of its layers, so --style is for a file only".into(),
            );
        }
        let mut project = Project::load(&arguments.file)?;
        let computers = project.other_computers(&std::path::absolute(&arguments.file)?);
        if !computers.is_empty() && !arguments.other_computers {
            return Err(format!(
                "the project {} names files on other computers: {}. If you trust it, give --other-computers",
                arguments.file.display(),
                computers.join(", ")
            )
            .into());
        }
        project.layers.extend(basemap.map(below));
        let picture = project.draw(size, &web(), &own, &mut |_| ControlFlow::Continue(()))?;
        let files = project.layers.iter().filter_map(ProjectLayer::file);
        (picture, files.map(Path::to_path_buf).collect())
    } else if Features::is_named_so(&arguments.file) {
        if arguments.style.is_some() {
            return Err(
                "points, lines and polygons have no style file, so --style is for a raster only"
                    .into(),
            );
        }
        // A map of this one layer, which sets its coordinate system. The engine reads the file whole, within its limits.
        let file = ProjectLayer {
            name: String::new(),
            is_visible: true,
            opacity: 1.0,
            content: LayerContent::Vector {
                file: std::path::absolute(&arguments.file)?,
                style: VectorStyle::nth(0),
                assumed: None,
            },
        };
        let project = Project {
            crs: None,
            view: None,
            layers: [file].into_iter().chain(basemap.map(below)).collect(),
        };
        let go_on = &mut |_| ControlFlow::Continue(());
        (project.draw(size, &web(), &own, go_on)?, Vec::new())
    } else {
        let raster = Raster::open(&arguments.file)?;
        let style = raster.style(arguments.style.as_deref())?;
        match basemap {
            None => {
                let raster = PlacedRaster::new(raster, None)?;
                let picture = MapPicture {
                    drawing: raster.draw_whole(&style, size)?,
                    credits: Vec::new(),
                    notes: Vec::new(),
                };
                (picture, Vec::new())
            }
            Some(service) => {
                let Some(crs) = raster.info().crs.clone() else {
                    return Err(format!(
                        "cannot draw a basemap under {}: it has no coordinate system",
                        arguments.file.display()
                    )
                    .into());
                };
                let file = ProjectLayer {
                    name: String::new(),
                    is_visible: true,
                    opacity: 1.0,
                    content: LayerContent::File {
                        file: std::path::absolute(&arguments.file)?,
                        style,
                    },
                };
                drop(raster);
                let project = Project {
                    crs: Some(crs),
                    view: None,
                    layers: vec![file, below(service)],
                };
                let go_on = &mut |_| ControlFlow::Continue(());
                (project.draw(size, &web(), &own, go_on)?, Vec::new())
            }
        }
    };
    let sources: Vec<_> = [Some(&arguments.file), arguments.style.as_ref()]
        .into_iter()
        .flatten()
        .chain(&layers)
        .map(PathBuf::as_path)
        .collect();
    let drawing = &picture.drawing;
    (drawing.picture).save_png_credited(
        &arguments.result,
        &sources,
        arguments.overwrite,
        &picture.credits,
    )?;
    for note in &picture.notes {
        output::note(note);
    }
    if !picture.credits.is_empty() {
        output::note(format_args!(
            "the picture shows map tiles: credit \"{}\" wherever it is shown",
            picture.credits.join("; ")
        ));
    }
    if drawing.is_rough {
        output::note(
            "drawn roughly, from samples, since a file is large and has no overviews. `geotiffy overviews` builds them",
        );
    }
    Ok(())
}

/// A listed service by its word, or another by its address.
fn service(text: &str) -> Result<Service, Box<dyn Error>> {
    if let Some(service) = Service::find(text) {
        return Ok(service);
    }
    if !text.contains("://") {
        let listed: Vec<String> = (Service::listed().into_iter())
            .filter_map(|service| service.key)
            .collect();
        return Err(format!(
            "there is no basemap {text}: choose {}, or give the address of a service",
            listed.join(" or ")
        )
        .into());
    }
    Ok(Service::own("the service given", text, 19, "")?)
}

/// Tiles are kept where the window keeps them, so that each is downloaded once.
fn web() -> Web {
    Web::new(Web::usual_cache())
}
