use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use eframe::egui;
use geotiffication_core::{Picture, Raster, RasterInfo};

/// The longer side, in pixels, of the picture shown. Small enough for the textures of any graphics system.
const PICTURE_SIDE: usize = 1024;

/// Opens the window, with a file or empty, and returns when it is closed.
pub fn run(file: Option<PathBuf>) -> Result<(), Box<dyn Error>> {
    if let Some(file) = &file {
        // A mistyped name is reported in the terminal, rather than by a window.
        Raster::open(file)?;
    }
    crate::console::close_if_ours();
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("geotiffication")
            .with_inner_size([960.0, 720.0])
            .with_min_inner_size([320.0, 240.0]),
        ..Default::default()
    };
    choose_graphics(&mut options);
    eframe::run_native(
        "geotiffication",
        options,
        Box::new(|context| {
            let mut app = App::default();
            if let Some(file) = file {
                app.open(file, &context.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| format!("cannot open a window: {error}").into())
}

/// By default every graphics system is started, to pick the best. On Windows that can crash inside a graphics driver (seen
/// with AMD's OpenGL driver on a laptop with two graphics cards), so only DirectX 12 is: every supported version of
/// Windows has it, with a software version for machines without a suitable card. WGPU_BACKEND overrides this.
fn choose_graphics(options: &mut eframe::NativeOptions) {
    use eframe::{egui_wgpu::WgpuSetup, wgpu::Backends};

    if cfg!(windows)
        && let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup
    {
        setup.instance_descriptor.backends = Backends::DX12.with_env();
    }
}

#[derive(Default)]
struct App {
    state: State,
}

#[derive(Default)]
enum State {
    #[default]
    Empty,
    /// The file is read on its own thread, so that the window keeps responding.
    Loading {
        file: PathBuf,
        result: Receiver<Result<Loaded, String>>,
    },
    Shown {
        info: Box<RasterInfo>,
        texture: egui::TextureHandle,
    },
    Failed(String),
}

struct Loaded {
    info: RasterInfo,
    picture: Picture,
}

fn load(file: &Path) -> Result<Loaded, String> {
    let raster = Raster::open(file).map_err(|error| error.to_string())?;
    let picture = raster
        .picture(PICTURE_SIDE)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    Ok(Loaded {
        info: raster.info().clone(),
        picture,
    })
}

impl App {
    /// Starts reading a file. One that was still being read is forgotten.
    fn open(&mut self, file: PathBuf, context: &egui::Context) {
        let (sender, result) = channel();
        let (path, context) = (file.clone(), context.clone());
        thread::spawn(move || {
            // Fails only when another file was opened meanwhile, so nobody waits for this one.
            let _ = sender.send(load(&path));
            context.request_repaint();
        });
        self.state = State::Loading { file, result };
    }

    fn receive(&mut self, context: &egui::Context) {
        let State::Loading { file, result } = &self.state else {
            return;
        };
        self.state = match result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                State::Failed(format!("reading {} stopped unexpectedly", file.display()))
            }
            Ok(Err(message)) => State::Failed(message),
            Ok(Ok(Loaded { info, picture })) => {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [picture.width, picture.height],
                    &picture.rgba,
                );
                // Enlarged pixels stay sharp: each one is a measurement.
                let options = egui::TextureOptions {
                    magnification: egui::TextureFilter::Nearest,
                    ..egui::TextureOptions::LINEAR
                };
                State::Shown {
                    info: Box::new(info),
                    texture: context.load_texture("raster", image, options),
                }
            }
        };
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        let context = ui.ctx().clone();
        let dropped = context.input(|input| {
            input
                .raw
                .dropped_files
                .first()
                .map(|file| file.path().to_owned())
        });
        if let Some(file) = dropped {
            self.open(file, &context);
        }
        self.receive(&context);

        if let State::Shown { info, .. } = &self.state {
            egui::Panel::bottom("status").show(ui, |ui| ui.label(summary(info)));
        }
        egui::CentralPanel::default().show(ui, |ui| match &self.state {
            State::Empty => centred(ui, "Drop a GeoTIFF file here"),
            State::Loading { file, .. } => centred(ui, &format!("Opening {}...", file.display())),
            State::Failed(message) => {
                centred(ui, &format!("{message}\n\nDrop another file to try again"))
            }
            State::Shown { texture, .. } => {
                ui.centered_and_justified(|ui| {
                    let size = fit(texture.resolution_vec2(), ui.available_size());
                    ui.add(egui::Image::new((texture.id(), size)).alt_text("The raster"));
                });
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

fn centred(ui: &mut egui::Ui, text: &str) {
    ui.centered_and_justified(|ui| ui.label(text));
}

/// The largest size with the proportions of `picture` that fits in `space`.
fn fit(picture: egui::Vec2, space: egui::Vec2) -> egui::Vec2 {
    picture * (space.x / picture.x).min(space.y / picture.y)
}

fn summary(info: &RasterInfo) -> String {
    let name = info.path.file_name().unwrap_or_default().to_string_lossy();
    let crs = match &info.crs {
        Some(crs) => crs.name.as_str(),
        None => "no coordinate system",
    };
    let bands = match info.bands.len() {
        1 => "1 band".into(),
        count => format!("{count} bands"),
    };
    format!(
        "{name}   {} x {} pixels   {bands}   {crs}",
        info.width, info.height
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    fn window(app: App) -> Harness<'static, App> {
        Harness::builder()
            .with_size([800.0, 600.0])
            .build_ui_state(|ui, app: &mut App| app.show(ui), app)
    }

    fn open(file: &Path) -> Harness<'static, App> {
        let mut harness = window(App::default());
        let context = harness.ctx.clone();
        harness.state_mut().open(file.to_owned(), &context);
        wait(&mut harness);
        harness
    }

    fn wait(harness: &mut Harness<'static, App>) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while matches!(harness.state().state, State::Loading { .. }) {
            assert!(Instant::now() < deadline, "the file is still loading");
            thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        harness.run();
    }

    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            Err("the app reads files by their path".into())
        }
    }

    #[test]
    fn a_dropped_file_replaces_what_was_shown() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("dropped.tif");
        test_files::write(&file, "ZSTD");
        let mut harness = open(Path::new("missing.tif"));
        harness.get_by_label_contains("cannot open missing.tif");
        harness
            .input_mut()
            .dropped_files
            .push(Arc::new(Dropped(file)));
        harness.step();
        wait(&mut harness);
        harness.get_by_label("The raster");
        harness.get_by_label_contains("dropped.tif");
    }

    #[test]
    fn an_empty_window_says_what_to_do() {
        let harness = window(App::default());
        harness.get_by_label("Drop a GeoTIFF file here");
    }

    #[test]
    fn an_opened_file_is_shown_with_its_description() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("sample.tif");
        test_files::write(&file, "ZSTD");
        let harness = open(&file);
        harness.get_by_label("The raster");
        harness.get_by_label("sample.tif   300 x 200 pixels   1 band   WGS 84 / UTM zone 31N");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_explained_and_leaves_the_window_usable() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("notes.tif");
        std::fs::write(&file, "just some text").unwrap();
        let harness = open(&file);
        harness.get_by_label_contains("not a GeoTIFF file");
        harness.get_by_label_contains("Drop another file to try again");
    }

    #[test]
    fn a_reader_that_dies_is_reported_instead_of_loading_for_ever() {
        let (_, result) = channel();
        let mut harness = window(App {
            state: State::Loading {
                file: "lost.tif".into(),
                result,
            },
        });
        harness.run();
        harness.get_by_label_contains("stopped unexpectedly");
    }

    #[test]
    fn a_picture_fills_the_window_and_keeps_its_proportions() {
        let size = fit(egui::vec2(300.0, 200.0), egui::vec2(600.0, 1000.0));
        assert_eq!(size, egui::vec2(600.0, 400.0));
    }
}
