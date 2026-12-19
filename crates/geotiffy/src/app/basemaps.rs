//! Basemaps in the window: which services may be shown, their tiles on the map, the credit they ask for, and the window to
//! add another service in.
//!
//! Nothing is asked of a service before the user has chosen it, here or in an answer to what a project asks for.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Id, Mesh, Rect, Shape, TextureHandle, Ui, pos2, vec2};
use geotiffy_core::{
    Area, Basemap, BasemapLayer, Crs, FINEST_LEVEL, LayerContent, LayerData, LayerId, Map, Piece,
    Project, Service, TileNumber,
};
use serde::{Deserialize, Serialize};

use super::App;
use super::downloads::{Arrived, Asked, Downloads, SharedWeb};
use super::layers::{Action, note, warning};
use super::panels::{name, name_field};
use super::view::View;

/// Tiles of one layer kept in the memory of the graphics card, of a quarter of a MB each. Those in view always are.
const MOST_KEPT: usize = 600;

/// Tiles handed to the graphics card in one frame. More would make the window stutter.
const MOST_TAKEN_AT_ONCE: usize = 24;

/// How many levels up to look for a coarser tile, and down for finer ones, while a tile has not arrived.
const COARSER: u8 = 8;
const FINER: u8 = 2;

/// How long to wait before a tile that failed is asked for again. Each further failure doubles it.
const FIRST_WAIT: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(480);

/// The most services of the user that are kept.
const MOST_SERVICES: usize = 50;

/// A service that the user added, as the settings keep it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeptService {
    pub name: String,
    pub address: String,
    pub finest_level: u8,
    pub credit: String,
}

pub struct Basemaps {
    /// The services that the program offers.
    pub listed: Vec<Service>,
    /// Those that the user added.
    pub own: Vec<Service>,
    /// The words of the listed services that the user has chosen before, so that a project may show them at once.
    pub agreed: BTreeSet<String>,
    pub web: SharedWeb,
    downloads: Downloads,
    placed: HashMap<LayerId, Placed>,
    /// What the window to add another service in holds, while it is open.
    form: Option<Form>,
    /// The words of listed services that a project shows and the user has not chosen before.
    question: BTreeSet<String>,
}

/// A basemap on the map as it is now.
struct Placed {
    service: Arc<Service>,
    map: Crs,
    basemap: Result<Basemap, String>,
    tiles: HashMap<TileNumber, Tile>,
    seen: Option<Seen>,
    frame: u64,
}

/// What a view shows, kept while the view stays.
struct Seen {
    view: View,
    window: Rect,
    level: u8,
    pieces: Vec<Piece>,
}

struct Tile {
    content: Content,
    last_seen: u64,
}

enum Content {
    Picture(TextureHandle),
    /// The service has no such tile.
    Empty,
    Failed {
        reason: String,
        again_at: Instant,
        wait: Duration,
    },
}

/// Why a basemap is not shown.
#[derive(Debug, Clone, PartialEq)]
pub enum Hidden {
    /// The user has not chosen the service yet.
    NotAgreed,
    /// A project names a service that a user added, and this computer does not know it.
    Unknown,
    NoSystem,
    Failed(String),
}

struct Form {
    name: String,
    address: String,
    finest_level: u8,
    credit: String,
    problem: Option<String>,
    /// The layer that waits for the service. Without one, a new layer is added.
    layer: Option<LayerId>,
}

/// The system of a map that holds nothing but basemaps.
pub fn mercator() -> Option<&'static Crs> {
    static MERCATOR: OnceLock<Option<Crs>> = OnceLock::new();
    MERCATOR.get_or_init(|| Crs::from_epsg(3857).ok()).as_ref()
}

/// Whether a map holds basemaps and nothing else. Its first raster sets the coordinate system.
pub fn is_bare(map: &Map) -> bool {
    !map.layers().is_empty()
        && (map.layers().iter()).all(|layer| matches!(layer.data, LayerData::Basemap(_)))
}

impl Basemaps {
    pub fn new() -> Self {
        Basemaps {
            listed: Service::listed(),
            own: Vec::new(),
            agreed: BTreeSet::new(),
            web: SharedWeb::default(),
            downloads: Downloads::new(),
            placed: HashMap::new(),
            form: None,
            question: BTreeSet::new(),
        }
    }

    /// The service to get the tiles of a layer from, if the user has chosen it.
    fn usable(&self, service: &Service) -> Result<&Service, Hidden> {
        match &service.key {
            Some(key) if !self.agreed.contains(key) => Err(Hidden::NotAgreed),
            Some(_) => (self.listed.iter())
                .find(|known| known.key == service.key)
                .ok_or(Hidden::Unknown),
            None => (self.own.iter())
                .find(|known| known.is_same(service))
                .ok_or(Hidden::Unknown),
        }
    }

    /// Why a layer is not shown, if it is not.
    pub fn hidden(&self, layer: LayerId, service: &Service, map: Option<&Crs>) -> Option<Hidden> {
        if let Err(hidden) = self.usable(service) {
            return Some(hidden);
        }
        if map.is_none() {
            return Some(Hidden::NoSystem);
        }
        let failed = self.placed.get(&layer)?.basemap.as_ref().err()?;
        Some(Hidden::Failed(failed.clone()))
    }

    /// Why a tile in view is missing, if one is.
    pub fn problem(&self, layer: LayerId) -> Option<&str> {
        let placed = self.placed.get(&layer)?;
        let mut pieces = placed.seen.as_ref()?.pieces.iter();
        pieces.find_map(|piece| match &placed.tiles.get(&piece.tile)?.content {
            Content::Failed { reason, .. } => Some(reason.as_str()),
            _ => None,
        })
    }

    /// Asks for the tiles that failed again, now.
    pub fn try_again(&mut self, layer: LayerId) {
        if let Some(placed) = self.placed.get_mut(&layer) {
            let has_failed = |tile: &Tile| matches!(tile.content, Content::Failed { .. });
            placed.tiles.retain(|_, tile| !has_failed(tile));
        }
    }

    pub fn forget(&mut self, layer: LayerId) {
        self.placed.remove(&layer);
        if (self.form.as_ref()).is_some_and(|form| form.layer == Some(layer)) {
            self.form = None;
        }
    }

    /// The project that the question is about is gone.
    pub fn forget_question(&mut self) {
        self.question.clear();
    }

    /// The service of a layer that is shown, and the level of its tiles in view.
    pub fn in_view(&self, layer: LayerId) -> Option<(Service, u8)> {
        let placed = self.placed.get(&layer)?;
        Some((placed.service.as_ref().clone(), placed.seen.as_ref()?.level))
    }

    /// Takes in the tiles that have arrived.
    pub fn receive(&mut self, context: &egui::Context) {
        for _ in 0..MOST_TAKEN_AT_ONCE {
            let Some(arrived) = self.downloads.next() else {
                return;
            };
            self.take(arrived, context);
        }
        context.request_repaint();
    }

    fn take(&mut self, Arrived { asked, result }: Arrived, context: &egui::Context) {
        let placed = self.placed.get_mut(&asked.layer);
        // The layer may have gone, or have another service by now.
        let Some(placed) = placed.filter(|placed| placed.service == asked.service) else {
            return;
        };
        let content = match result {
            Ok(Some(picture)) => {
                let size = [picture.width, picture.height];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
                let options = egui::TextureOptions::LINEAR;
                Content::Picture(context.load_texture("basemap", image, options))
            }
            Ok(None) => Content::Empty,
            Err(reason) => {
                let wait = match placed.tiles.get(&asked.tile).map(|tile| &tile.content) {
                    Some(Content::Failed { wait, .. }) => (*wait * 2).min(LONGEST_WAIT),
                    _ => FIRST_WAIT,
                };
                Content::Failed {
                    reason,
                    again_at: Instant::now() + wait,
                    wait,
                }
            }
        };
        let last_seen = placed.frame;
        (placed.tiles).insert(asked.tile, Tile { content, last_seen });
    }

    /// Draws a layer on the part of the map in the window. `None` when it is not shown.
    pub fn draw(
        &mut self,
        layer: LayerId,
        service: &Service,
        opacity: f32,
        map: Option<&Crs>,
        (window, view): (Rect, View),
    ) -> Option<Shape> {
        let service = self.usable(service).ok()?.clone();
        let map = map?;
        let is_same = |placed: &Placed| *placed.service == service && placed.map == *map;
        if !self.placed.get(&layer).is_some_and(is_same) {
            // The tiles of a service are the same on every map.
            let old = self.placed.remove(&layer);
            let old = old.filter(|old| *old.service == service);
            let placed = Placed {
                basemap: Basemap::new(service.clone(), map).map_err(|error| error.to_string()),
                service: Arc::new(service),
                map: map.clone(),
                tiles: old.map(|old| old.tiles).unwrap_or_default(),
                seen: None,
                frame: 0,
            };
            self.placed.insert(layer, placed);
        }
        let tint = Color32::from_white_alpha((opacity * 255.0).round() as u8);
        self.placed.get_mut(&layer)?.draw(window, view, tint)
    }

    /// Asks for the tiles in view that are missing, of the layers that are shown. What was asked for before is no longer
    /// waited for.
    pub fn want(&mut self, layers: &[LayerId], context: &egui::Context) {
        let mut wanted = Vec::new();
        let now = Instant::now();
        for &layer in layers {
            let Some(placed) = self.placed.get(&layer) else {
                continue;
            };
            for tile in placed.in_view() {
                match placed.tiles.get(&tile).map(|tile| &tile.content) {
                    Some(Content::Picture(_) | Content::Empty) => {}
                    Some(Content::Failed { again_at, .. }) if *again_at > now => {
                        context.request_repaint_after(*again_at - now);
                    }
                    _ => wanted.push(Asked {
                        layer,
                        service: placed.service.clone(),
                        tile,
                    }),
                }
            }
        }
        self.downloads.want(wanted, &self.web, context);
    }

    /// The services that the user added, as the settings keep them.
    pub fn kept_services(&self) -> Vec<KeptService> {
        let keep = |service: &Service| KeptService {
            name: service.name.clone(),
            address: service.url.clone(),
            finest_level: service.finest_level,
            credit: service.credit.clone(),
        };
        self.own.iter().map(keep).collect()
    }

    /// Takes over what the settings keep. What makes no sense is left out: the file may have been changed by hand.
    pub fn use_settings(&mut self, agreed: Vec<String>, services: &[KeptService]) {
        let is_listed = |key: &String| (self.listed.iter()).any(|it| it.key.as_ref() == Some(key));
        self.agreed = agreed.into_iter().filter(is_listed).collect();
        self.own = services
            .iter()
            .filter_map(|it| Service::own(&it.name, &it.address, it.finest_level, &it.credit).ok())
            .take(MOST_SERVICES)
            .collect();
    }

    /// Opens the window to add another service in, filled in with what a project says about that of a layer.
    fn open_form(&mut self, for_layer: Option<(LayerId, &Service)>) {
        let (layer, service) = for_layer.unzip();
        let text = |of: fn(&Service) -> &String| service.map(of).cloned().unwrap_or_default();
        self.form = Some(Form {
            name: text(|it| &it.name),
            address: text(|it| &it.url),
            finest_level: service.map_or(19, |it| it.finest_level),
            credit: text(|it| &it.credit),
            problem: None,
            layer,
        });
    }

    /// Keeps a service that the user typed in, in place of one with the same name and address. Returns it with the layer
    /// that waits for it. `None` when something in it is wrong, which the form then says.
    fn add_typed(&mut self) -> Option<(Service, Option<LayerId>)> {
        let form = self.form.as_mut()?;
        let address = form.address.trim();
        let service = match Service::own(&form.name, address, form.finest_level, &form.credit) {
            Ok(service) => service,
            Err(error) => {
                form.problem = Some(error.to_string());
                return None;
            }
        };
        self.own.retain(|known| !known.is_same(&service));
        if self.own.len() >= MOST_SERVICES {
            form.problem = Some(format!(
                "there are {MOST_SERVICES} services already: remove one first"
            ));
            return None;
        }
        self.own.push(service.clone());
        let layer = form.layer;
        self.form = None;
        Some((service, layer))
    }

    /// Nothing is being downloaded.
    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.downloads.is_idle()
    }

    /// How many of the tiles in view have arrived as pictures, and how many there are.
    #[cfg(test)]
    pub fn count(&self, layer: LayerId) -> (usize, usize) {
        let Some(placed) = self.placed.get(&layer) else {
            return (0, 0);
        };
        let in_view = placed.in_view();
        let is_picture = |tile: &&TileNumber| {
            let tile = placed.tiles.get(tile);
            tile.is_some_and(|tile| matches!(tile.content, Content::Picture(_)))
        };
        (in_view.iter().filter(is_picture).count(), in_view.len())
    }
}

impl Placed {
    fn draw(&mut self, window: Rect, view: View, tint: Color32) -> Option<Shape> {
        let basemap = self.basemap.as_ref().ok()?;
        self.frame += 1;
        // The core library counts whole points, so what it places may end a little beyond the window.
        let size = window.size().ceil().max(vec2(1.0, 1.0));
        let (width, height) = (size.x as usize, size.y as usize);
        let (west, north) = view.to_map(window, window.min);
        let area = Area {
            west,
            north,
            east: west + f64::from(size.x) * view.scale,
            south: north - f64::from(size.y) * view.scale,
        };
        let is_known = |seen: &Seen| seen.view == view && seen.window == window;
        if !self.seen.as_ref().is_some_and(is_known) {
            let level = basemap.screen_level(area, width, height);
            self.seen = level.map(|level| Seen {
                view,
                window,
                level,
                pieces: basemap.pieces(area, width, height, level),
            });
        }
        let seen = self.seen.as_ref()?;

        let mut meshes = HashMap::new();
        let mut missing = HashSet::new();
        for piece in &seen.pieces {
            let has_content = |up: &u8| {
                let tile = self.tiles.get(&piece.tile.above(*up));
                tile.is_some_and(|tile| !matches!(tile.content, Content::Failed { .. }))
            };
            let Some(up) = (0..=COARSER.min(piece.tile.level)).find(has_content) else {
                missing.insert(piece.tile);
                continue;
            };
            if let Some(tile) = self.tiles.get_mut(&piece.tile.above(up)) {
                tile.last_seen = self.frame;
                tile.draw(piece, up, window, tint, &mut meshes);
            }
        }
        // After zooming out, the finer tiles of the view before are still there.
        for down in 1..=FINER {
            let level = seen.level + down;
            if missing.is_empty() || !self.tiles.keys().any(|tile| tile.level == level) {
                continue;
            }
            let mut found = HashSet::new();
            for piece in basemap.pieces(area, width, height, level) {
                let above = piece.tile.above(down);
                if missing.contains(&above)
                    && let Some(tile) = self.tiles.get_mut(&piece.tile)
                    && matches!(tile.content, Content::Picture(_))
                {
                    tile.last_seen = self.frame;
                    tile.draw(&piece, 0, window, tint, &mut meshes);
                    found.insert(above);
                }
            }
            // Never two over each other, which would show when the layer is half see-through.
            missing.retain(|tile| !found.contains(tile));
        }
        self.forget_oldest();
        let meshes = meshes.into_values();
        let shapes = meshes.map(|mesh: Mesh| Shape::Mesh(Arc::new(mesh)));
        Some(Shape::Vec(shapes.collect()))
    }

    /// The tiles in view, from the middle outwards.
    fn in_view(&self) -> Vec<TileNumber> {
        let Some(seen) = &self.seen else {
            return Vec::new();
        };
        let size = seen.window.size();
        let (right, bottom) = (f64::from(size.x), f64::from(size.y));
        let mut nearest: HashMap<TileNumber, f64> = HashMap::new();
        for piece in &seen.pieces {
            let at = piece.corners.map(|corner| corner.at);
            // The pieces reach over the right and the lower side of the window.
            let is_beyond =
                at.iter().all(|(x, _)| *x >= right) || at.iter().all(|(_, y)| *y >= bottom);
            if is_beyond {
                continue;
            }
            let from_middle = |(x, y): (f64, f64)| (x - right / 2.0).hypot(y - bottom / 2.0);
            let distance = at
                .map(from_middle)
                .into_iter()
                .fold(f64::INFINITY, f64::min);
            let known = nearest.entry(piece.tile).or_insert(distance);
            *known = known.min(distance);
        }
        let mut tiles: Vec<_> = nearest.into_iter().collect();
        tiles.sort_by(|one, other| one.1.total_cmp(&other.1).then(one.0.cmp(&other.0)));
        tiles.into_iter().map(|(tile, _)| tile).collect()
    }

    fn forget_oldest(&mut self) {
        if self.tiles.len() <= MOST_KEPT {
            return;
        }
        let mut seen: Vec<u64> = self.tiles.values().map(|tile| tile.last_seen).collect();
        let too_many = seen.len() - MOST_KEPT;
        let oldest_kept = (*seen.select_nth_unstable(too_many).1).min(self.frame);
        self.tiles.retain(|_, tile| tile.last_seen >= oldest_kept);
    }
}

impl Tile {
    /// Adds a triangle of the tile, or of one that is `up` levels finer and lies in it, to what is drawn with its
    /// picture.
    fn draw(
        &self,
        piece: &Piece,
        up: u8,
        window: Rect,
        tint: Color32,
        meshes: &mut HashMap<egui::TextureId, Mesh>,
    ) {
        let Content::Picture(texture) = &self.content else {
            return;
        };
        let mesh = (meshes.entry(texture.id())).or_insert_with(|| Mesh::with_texture(texture.id()));
        let first = mesh.vertices.len() as u32;
        let across = 1_u32 << up;
        let inside =
            |index: u32, part: f64| ((f64::from(index % across) + part) / f64::from(across)) as f32;
        for corner in piece.corners {
            let uv = pos2(
                inside(piece.tile.x, corner.in_tile.0),
                inside(piece.tile.y, corner.in_tile.1),
            );
            mesh.vertices.push(egui::epaint::Vertex {
                pos: window.min + vec2(corner.at.0 as f32, corner.at.1 as f32),
                uv,
                color: tint,
            });
        }
        mesh.add_triangle(first, first + 1, first + 2);
    }
}

/// What the row of a basemap says, below its opacity.
pub fn show_row(
    ui: &mut Ui,
    layer: LayerId,
    service: &Service,
    basemaps: &Basemaps,
    map: Option<&Crs>,
    actions: &mut Vec<Action>,
) {
    let address = service.address();
    let computer = address.split("://").nth(1).unwrap_or(address);
    let computer = computer.split('/').next().unwrap_or(computer);
    let mut text = format!("Map tiles of {computer}");
    if let Some(terms) = &service.terms {
        text = format!("{text}, {terms}");
    }
    let text = egui::RichText::new(text).weak().small();
    ui.add(egui::Label::new(text).wrap()).on_hover_text(address);
    match basemaps.hidden(layer, service, map) {
        Some(Hidden::NotAgreed) => {
            let name = &service.name;
            let text = format!("Not shown yet: {name} would see which area you look at.");
            note(ui, &text);
            if ui.small_button("Show it").clicked() {
                actions.extend(service.key.clone().map(Action::AgreeToBasemap));
            }
        }
        Some(Hidden::Unknown) => {
            warning(
                ui,
                "Not shown: it is a service that a user added, and this computer does not know it.",
            );
            if ui.small_button("Add this service").clicked() {
                actions.push(Action::AddService(layer));
            }
        }
        Some(Hidden::NoSystem) => warning(
            ui,
            "Not shown: the map has no coordinate system, so its place on the earth is not known.",
        ),
        Some(Hidden::Failed(reason)) => warning(ui, &format!("Not shown: {reason}")),
        None => {
            if let Some(problem) = basemaps.problem(layer) {
                warning(ui, &format!("Part of it is missing: {problem}"));
                if ui.small_button("Try again").clicked() {
                    actions.push(Action::TryBasemapAgain(layer));
                }
            }
        }
    }
}

impl App {
    /// The coordinate system that the map is shown in: its own, or that of web maps while it holds only basemaps.
    pub(super) fn shown_crs(&self) -> Option<&Crs> {
        match self.map.crs() {
            Some(crs) => Some(crs),
            None if is_bare(&self.map) => mercator(),
            None => None,
        }
    }

    /// What the menu of the panel "Layers" offers: each service, with the limits on its use, and a new one.
    pub(super) fn basemap_choices(&self) -> Vec<String> {
        let text = |service: &Service| match &service.terms {
            Some(terms) => format!("{}, {terms}", service.name),
            None => service.name.clone(),
        };
        let services = self.basemaps.listed.iter().chain(&self.basemaps.own);
        let mut choices: Vec<String> = services.map(text).collect();
        choices.push("Another service...".into());
        choices
    }

    /// Does what the user chose from them.
    pub(super) fn choose_basemap(&mut self, index: usize) {
        let mut services = self.basemaps.listed.iter().chain(&self.basemaps.own);
        match services.nth(index).cloned() {
            Some(service) => {
                self.basemaps.agreed.extend(service.key.clone());
                self.add_basemap(service);
            }
            None => self.basemaps.open_form(None),
        }
    }

    /// Adds a basemap below all other layers.
    fn add_basemap(&mut self, service: Service) {
        let name = service.name.clone();
        let data = LayerData::Basemap(Box::new(BasemapLayer { service }));
        let layer = self.map.add(name, data);
        self.map.move_to(layer, self.map.layers().len());
    }

    /// Opens the window to add the service in that a layer waits for.
    pub(super) fn add_service_of(&mut self, layer: LayerId) {
        if let Some(LayerData::Basemap(basemap)) = self.map.layer(layer).map(|it| &it.data) {
            self.basemaps.open_form(Some((layer, &basemap.service)));
        }
    }

    /// Has the user asked about the listed services that a project shows, if they have not chosen them before.
    pub(super) fn ask_about_basemaps_of(&mut self, project: &Project) {
        let shown = project.layers.iter().filter(|layer| layer.is_visible);
        let keys = shown.filter_map(|layer| match &layer.content {
            LayerContent::Basemap(service) => service.key.clone(),
            LayerContent::File { .. } | LayerContent::Vector { .. } => None,
        });
        let agreed = &self.basemaps.agreed;
        self.basemaps.question = keys.filter(|key| !agreed.contains(key)).collect();
    }

    /// The question about the basemaps of a project, and the window to add a service in.
    pub(super) fn show_basemap_windows(&mut self, context: &egui::Context) {
        if !self.basemaps.question.is_empty() {
            self.ask_about_basemaps(context);
        }
        let Some(form) = &mut self.basemaps.form else {
            return;
        };
        let (is_open, is_added) = form.show(context, &mut self.basemaps.own);
        if is_added {
            if let Some((service, layer)) = self.basemaps.add_typed() {
                let waiting = layer.and_then(|layer| self.map.layer_mut(layer));
                match waiting.map(|layer| &mut layer.data) {
                    Some(LayerData::Basemap(basemap)) => basemap.service = service,
                    _ => self.add_basemap(service),
                }
            }
            context.request_repaint();
        } else if !is_open {
            self.basemaps.form = None;
        }
    }

    fn ask_about_basemaps(&mut self, context: &egui::Context) {
        let asked = &self.basemaps.question;
        let is_asked = |service: &&Service| {
            let key = service.key.as_ref();
            key.is_some_and(|key| asked.contains(key))
        };
        let services = self.basemaps.listed.iter().filter(is_asked);
        let names: Vec<&str> = services.map(|service| service.name.as_str()).collect();
        let text = format!(
            "This project shows a basemap of {}. The service will see which area you look at.",
            names.join(" and of ")
        );
        let modal = egui::Modal::new(Id::unique("basemap of a project")).show(context, |ui| {
            ui.set_width(360.0);
            ui.add(egui::Label::new(text).wrap());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Show the basemap").clicked() {
                    Some(true)
                } else if ui.button("Leave it out").clicked() {
                    Some(false)
                } else {
                    None
                }
            })
            .inner
        });
        // As if the user chose to leave it out: nothing connects without a yes.
        let closed = modal.should_close().then_some(false);
        if let Some(is_agreed) = modal.inner.or(closed) {
            let keys = std::mem::take(&mut self.basemaps.question);
            if is_agreed {
                self.basemaps.agreed.extend(keys);
            }
            context.request_repaint();
        }
    }

    /// The credit of each service that is shown, always in sight, as the services ask for. Returns how much of the lower
    /// side of the window must be left to it.
    pub(super) fn show_credits(&self, context: &egui::Context, window: Rect) -> f32 {
        let mut credits: Vec<(&str, Option<&str>)> = Vec::new();
        for layer in self.map.layers() {
            let LayerData::Basemap(basemap) = &layer.data else {
                continue;
            };
            let service = &basemap.service;
            let hidden = (self.basemaps).hidden(layer.id(), service, self.shown_crs());
            let is_shown = layer.is_visible && layer.opacity > 0.0 && hidden.is_none();
            let credit = (service.credit.as_str(), service.link.as_deref());
            if is_shown && !credit.0.is_empty() && !credits.contains(&credit) {
                credits.push(credit);
            }
        }
        if credits.is_empty() {
            return 0.0;
        }
        let area = egui::Area::new(Id::unique("credits"))
            .fixed_pos(window.right_bottom() - vec2(4.0, 4.0))
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .show(context, |ui| {
                ui.set_max_width((window.width() * 0.6).max(120.0));
                egui::Frame::NONE
                    .fill(ui.visuals().window_fill.gamma_multiply(0.8))
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .corner_radius(2.0)
                    .show(ui, |ui| {
                        for (credit, link) in credits {
                            let text = egui::RichText::new(credit).small();
                            match link {
                                Some(link) => ui.hyperlink_to(text, link),
                                None => ui.add(egui::Label::new(text).wrap()),
                            };
                        }
                    });
            });
        area.response.rect.height() + 4.0
    }
}

impl Form {
    /// Whether the window stays open, and whether the service is to be added. `known` are those added before.
    fn show(&mut self, context: &egui::Context, known: &mut Vec<Service>) -> (bool, bool) {
        let mut is_open = true;
        let mut is_added = false;
        egui::Window::new("Another service")
            .open(&mut is_open)
            .collapsible(false)
            .resizable(false)
            .default_width(430.0)
            .show(context, |ui| {
                note(
                    ui,
                    "A service of map tiles as web maps use them (XYZ, Web Mercator). Write {z}, {x} and {y} where the \
                     level, the column and the row of a tile go.",
                );
                egui::Grid::new("service").num_columns(2).show(ui, |ui| {
                    let field = |ui: &mut Ui, label: &str, text: &mut String, hint: &str| {
                        ui.label(label);
                        let edit = egui::TextEdit::singleline(text)
                            .desired_width(320.0)
                            .hint_text(hint);
                        let response = ui.add(edit);
                        name_field(&response, label, text);
                        ui.end_row();
                    };
                    let example = "https://tiles.example.com/{z}/{x}/{y}.png";
                    field(ui, "Name:", &mut self.name, "Town map");
                    field(ui, "Address:", &mut self.address, example);
                    field(ui, "Credit:", &mut self.credit, "© Example town");
                    let label = ui.label("Finest level:");
                    let level = egui::DragValue::new(&mut self.finest_level).range(0..=FINEST_LEVEL);
                    ui.add(level).labelled_by(label.id).on_hover_text(
                        "The largest {z} that the service has. Closer up, its tiles are enlarged.",
                    );
                    ui.end_row();
                });
                note(
                    ui,
                    "The service sees which area you look at. The address is kept in the settings on this computer. \
                     Projects keep it without what follows \"?\", so a key there does not go with them.",
                );
                if let Some(problem) = &self.problem {
                    warning(ui, &format!("Not added: {problem}."));
                }
                is_added = ui.button("Add the basemap").clicked();
                if known.is_empty() {
                    return;
                }
                ui.separator();
                ui.label("Added before:");
                known.retain(|service| {
                    let remove = ui.horizontal(|ui| {
                        let remove = ui.small_button("Remove");
                        name(&remove, &format!("Remove {}", service.name));
                        let label = egui::Label::new(&service.name).truncate();
                        ui.add(label).on_hover_text(service.address());
                        remove.clicked()
                    });
                    !remove.inner
                });
            });
        (is_open, is_added)
    }
}

#[cfg(test)]
mod tests {
    use geotiffy_core::convert_points;

    use super::*;

    const WINDOW: Rect = Rect {
        min: pos2(40.0, 30.0),
        max: pos2(740.5, 530.5),
    };

    /// A basemap over a map in UTM, with a picture for each of these tiles, and the tile of each picture.
    fn placed(tiles: &[TileNumber]) -> (Placed, HashMap<egui::TextureId, TileNumber>) {
        let context = egui::Context::default();
        let service = Service::own("Mine", "http://127.0.0.1:9/{z}/{x}/{y}.png", 19, "").unwrap();
        let map = Crs::from_epsg(32631).unwrap();
        let mut placed = Placed {
            basemap: Basemap::new(service.clone(), &map).map_err(|error| error.to_string()),
            service: Arc::new(service),
            map,
            tiles: HashMap::new(),
            seen: None,
            frame: 0,
        };
        let mut pictures = HashMap::new();
        for &number in tiles {
            let image = egui::ColorImage::filled([1, 1], Color32::RED);
            let texture = context.load_texture("tile", image, Default::default());
            pictures.insert(texture.id(), number);
            let content = Content::Picture(texture);
            let tile = Tile {
                content,
                last_seen: 0,
            };
            placed.tiles.insert(number, tile);
        }
        (placed, pictures)
    }

    fn view() -> View {
        View {
            centre: (520_000.0, 4_969_000.0),
            scale: 7.0,
        }
    }

    /// Finds what is drawn at places all over the window, and where that lies in Web Mercator. Says at how many places
    /// something is drawn, of how many.
    fn check(
        placed: &mut Placed,
        pictures: &HashMap<egui::TextureId, TileNumber>,
    ) -> (usize, usize) {
        let Some(Shape::Vec(shapes)) = placed.draw(WINDOW, view(), Color32::WHITE) else {
            panic!("nothing is drawn")
        };
        let places: Vec<_> = (0..25)
            .flat_map(|down| (0..35).map(move |across| (across, down)))
            .map(|(x, y)| WINDOW.min + vec2(x as f32 * 20.0 + 3.3, y as f32 * 20.0 + 7.1))
            .collect();
        let on_map: Vec<_> = (places.iter())
            .map(|&place| view().to_map(WINDOW, place))
            .collect();
        let expected = convert_points(&placed.map, mercator().unwrap(), &on_map).unwrap();
        let mut drawn = 0;
        for (place, expected) in places.iter().zip(expected) {
            let expected = expected.unwrap();
            let mut here = 0;
            for shape in &shapes {
                let Shape::Mesh(mesh) = shape else {
                    panic!("not a mesh")
                };
                for corners in mesh.indices.chunks(3) {
                    let [a, b, c] = [0, 1, 2].map(|it| mesh.vertices[corners[it] as usize]);
                    let cross =
                        |one: egui::Vec2, other: egui::Vec2| one.x * other.y - one.y * other.x;
                    let whole = cross(b.pos - a.pos, c.pos - a.pos);
                    let of_b = cross(*place - a.pos, c.pos - a.pos) / whole;
                    let of_c = cross(b.pos - a.pos, *place - a.pos) / whole;
                    if !(of_b >= 0.0 && of_c >= 0.0 && of_b + of_c <= 1.0) {
                        continue;
                    }
                    here += 1;
                    let uv = a.uv + (b.uv - a.uv) * of_b + (c.uv - a.uv) * of_c;
                    let area = pictures[&mesh.texture_id].area();
                    let x = area.west + f64::from(uv.x) * area.width();
                    let y = area.north - f64::from(uv.y) * area.height();
                    let off = (x - expected.0).hypot(y - expected.1);
                    // Half a point of the window, in metres of Web Mercator at 45 degrees north.
                    assert!(off < 5.0, "{off} m off at {place:?}");
                }
            }
            assert!(here <= 1, "{here} pictures over each other at {place:?}");
            drawn += here;
        }
        (drawn, places.len())
    }

    #[test]
    fn a_tile_that_is_missing_is_replaced_by_a_coarser_one_or_finer_ones_in_the_right_place() {
        let (mut empty, _) = placed(&[]);
        empty.draw(WINDOW, view(), Color32::WHITE);
        let needed = empty.in_view();
        assert!(needed.len() > 4, "{needed:?}");

        let (mut whole, pictures) = placed(&needed);
        let (drawn, places) = check(&mut whole, &pictures);
        assert_eq!(drawn, places);

        let above: BTreeSet<_> = needed.iter().map(|tile| tile.above(3)).collect();
        let above: Vec<_> = above.into_iter().collect();
        let (mut coarser, pictures) = placed(&above);
        assert_eq!(check(&mut coarser, &pictures), (places, places));

        // The four tiles in the one in the middle.
        let middle = needed[0];
        let finer = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y)| TileNumber {
            level: middle.level + 1,
            x: middle.x * 2 + x,
            y: middle.y * 2 + y,
        });
        let (mut part, pictures) = placed(&finer);
        let (drawn, _) = check(&mut part, &pictures);
        assert!(drawn > 50 && drawn < places, "{drawn} of {places}");

        // With the one in the middle there too, they are not needed, also while another one is missing.
        let all_but_one = needed[..needed.len() - 1].iter().chain(&finer);
        let (mut most, pictures) = placed(&all_but_one.copied().collect::<Vec<_>>());
        let (drawn, _) = check(&mut most, &pictures);
        assert!(drawn > places / 2 && drawn < places, "{drawn} of {places}");
    }

    #[test]
    fn tiles_are_asked_for_from_the_middle_of_the_window_outwards() {
        let (mut placed, _) = placed(&[]);
        placed.draw(WINDOW, view(), Color32::WHITE);
        let needed = placed.in_view();
        let centre = [view().centre];
        let centre = convert_points(&placed.map, mercator().unwrap(), &centre).unwrap()[0].unwrap();
        let area = needed[0].area();
        assert!(area.west <= centre.0 && centre.0 <= area.east);
        assert!(area.south <= centre.1 && centre.1 <= area.north);
    }

    #[test]
    fn a_tile_that_keeps_failing_is_asked_for_less_and_less_often() {
        let mut basemaps = Basemaps::new();
        let (placed, _) = placed(&[]);
        let layer = Map::default().add(
            "Mine",
            LayerData::Basemap(Box::new(BasemapLayer {
                service: placed.service.as_ref().clone(),
            })),
        );
        let tile = TileNumber {
            level: 3,
            x: 4,
            y: 5,
        };
        let service = placed.service.clone();
        basemaps.placed.insert(layer, placed);
        let mut waits = Vec::new();
        for _ in 0..7 {
            let arrived = Arrived {
                asked: Asked {
                    layer,
                    service: service.clone(),
                    tile,
                },
                result: Err("no".into()),
            };
            basemaps.take(arrived, &egui::Context::default());
            let Content::Failed { wait, .. } = &basemaps.placed[&layer].tiles[&tile].content else {
                panic!("it has not failed")
            };
            waits.push(wait.as_secs());
        }
        assert_eq!(waits, [30, 60, 120, 240, 480, 480, 480]);
    }
}
