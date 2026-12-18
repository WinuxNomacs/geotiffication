//! Downloads of map tiles, kept on disk for as long as each service allows.
//!
//! The program says who it is in every request, asks each computer for at most two tiles at once, and leaves alone a
//! computer that asks to wait, as the tile policy of OpenStreetMap requires. Tiles are untrusted: a tile is at most
//! 2 MB and 512 pixels across, PNG or JPEG, and anything else is an error for that tile.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use gdal::{Dataset, DatasetOptions, GdalOpenFlags};

use crate::basemap::{Service, TileNumber, Tiles};
use crate::engine;
use crate::error::{Error, Result, printable};
use crate::job::{OnProgress, report};
use crate::picture::Picture;
use crate::tile_cache::{Kept, LARGEST_TILE, TileCache, now};

/// Requests to one computer at once.
const AT_ONCE: usize = 2;

/// How long a tile is kept when its service says nothing about it, as the policy of OpenStreetMap asks.
const KEPT_USUALLY: u64 = 7 * 24 * 60 * 60;

/// How long a tile is kept at most, whatever its service says.
const KEPT_LONGEST: u64 = 365 * 24 * 60 * 60;

/// How long to leave a computer alone that asks to wait without saying how long, and the longest wait.
const USUAL_WAIT: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(600);

/// How many requests in a row a computer can fail to answer before it is left alone for the usual wait. Otherwise a picture
/// would wait for each of its tiles as long as for the first.
const MOST_FAILURES: usize = 8;

/// How often to ask whether the work is to go on while tiles arrive.
const ASKED_EVERY: Duration = Duration::from_millis(100);

/// The widest tile.
const WIDEST_TILE: usize = 512;

/// Downloads tiles. One is shared by every part of the program that draws basemaps. A clone is the same one.
#[derive(Clone)]
pub struct Web(Arc<Shared>);

struct Shared {
    agent: ureq::Agent,
    cache: Option<TileCache>,
    computers: Mutex<HashMap<String, Computer>>,
    freed: Condvar,
}

#[derive(Default)]
struct Computer {
    busy: usize,
    /// It is left alone until then.
    wait_until: Option<(Instant, Why)>,
    /// Requests since the last one that it answered.
    failures: usize,
}

#[derive(Clone, Copy)]
enum Why {
    Asked,
    Silent,
}

/// A place among the requests to a computer, given back when dropped.
struct Turn<'a> {
    web: &'a Shared,
    computer: String,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut computers = self.web.computers();
        if let Some(computer) = computers.get_mut(&self.computer) {
            computer.busy -= 1;
        }
        self.web.freed.notify_all();
    }
}

enum Answer {
    Tile(Kept),
    /// The tile has not changed. Fresh until then, or `None` when it is not to be kept.
    Same(Option<u64>),
}

impl Web {
    /// Keeps tiles in `cache`, or nowhere. Tiles used longest ago are deleted there, in the background, when it holds
    /// more than 500 MB.
    pub fn new(cache: Option<PathBuf>) -> Web {
        Web::with_timeout(cache, Duration::from_secs(30))
    }

    pub(crate) fn with_timeout(cache: Option<PathBuf>, timeout: Duration) -> Web {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .user_agent(format!(
                "geotiffy/{} (+{})",
                env!("CARGO_PKG_VERSION"),
                env!("CARGO_PKG_REPOSITORY")
            ))
            .http_status_as_error(false)
            .max_redirects(3)
            .timeout_connect(Some(timeout.min(Duration::from_secs(10))))
            .timeout_global(Some(timeout))
            .build()
            .new_agent();
        let cache = cache.map(|folder| {
            let pruned = TileCache::new(folder.clone());
            thread::spawn(move || pruned.prune());
            TileCache::new(folder)
        });
        Web(Arc::new(Shared {
            agent,
            cache,
            computers: Mutex::default(),
            freed: Condvar::new(),
        }))
    }

    /// Where tiles are kept: beside the settings when the user chose a place for those, or else in the system's folder for
    /// such files.
    pub fn usual_cache() -> Option<PathBuf> {
        let absolute = |path: PathBuf| path.is_absolute().then_some(path);
        let variable = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        if let Some(settings) = crate::settings_file() {
            return Some(settings.parent()?.join("cache").join("tiles"));
        }
        let folder = if cfg!(windows) {
            variable("LOCALAPPDATA")
                .map(PathBuf::from)
                .and_then(absolute)?
        } else if cfg!(target_os = "macos") {
            PathBuf::from(variable("HOME")?)
                .join("Library")
                .join("Caches")
        } else {
            match variable("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .and_then(absolute)
            {
                Some(folder) => folder,
                None => absolute(PathBuf::from(variable("HOME")?))?.join(".cache"),
            }
        };
        Some(folder.join("geotiffy").join("tiles"))
    }

    /// A tile, from the disk while it is fresh, or else from its service. When the service cannot be reached, a tile
    /// kept before is used, however old. `None` when the service has no such tile.
    pub fn tile(&self, service: &Service, tile: TileNumber) -> Result<Option<Arc<Picture>>> {
        self.0.tile(service, tile)
    }

    /// Tiles of one service, downloaded side by side. Those that fail are left out, with their errors. When the work is
    /// stopped, each thread ends by itself after the tile it has begun, and nobody waits for it.
    pub fn tiles(
        &self,
        service: &Service,
        numbers: &[TileNumber],
        on_progress: OnProgress,
    ) -> Result<(Tiles, Vec<Error>)> {
        // The last one first, since they are taken from the end.
        let wanted: Vec<TileNumber> = numbers.iter().rev().copied().collect();
        let wanted = Arc::new(Mutex::new(wanted));
        let threads = (AT_ONCE * 2).min(numbers.len());
        let arrivals = Arc::new(Arrivals {
            state: Mutex::new(Arrived {
                tiles: Vec::new(),
                working: threads,
                is_abandoned: false,
            }),
            changed: Condvar::new(),
        });
        let _abandon = Abandon(arrivals.clone());
        for _ in 0..threads {
            let (shared, service) = (self.0.clone(), service.clone());
            let (wanted, arrivals) = (wanted.clone(), arrivals.clone());
            thread::spawn(move || {
                // Also when getting a tile panics.
                let _done = Finished(arrivals.clone());
                loop {
                    let next = wanted.lock().unwrap_or_else(PoisonError::into_inner).pop();
                    let Some(tile) = next else {
                        break;
                    };
                    let got = shared.tile(&service, tile);
                    let mut state = arrivals.lock();
                    // Nobody is there any more when the work was stopped.
                    if state.is_abandoned {
                        break;
                    }
                    state.tiles.push((tile, got));
                    arrivals.changed.notify_one();
                }
            });
        }
        let (mut tiles, mut errors) = (Tiles::default(), Vec::new());
        loop {
            let done = tiles.len() + errors.len();
            report(on_progress, done, numbers.len())?;
            let mut state = arrivals.lock();
            if state.tiles.is_empty() && state.working > 0 {
                state = (arrivals.changed)
                    .wait_timeout(state, ASKED_EVERY)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            let (got, working) = (std::mem::take(&mut state.tiles), state.working);
            drop(state);
            if got.is_empty() && working == 0 {
                let missing = numbers.len() - done;
                errors.extend(
                    (0..missing).map(|_| Error::new("getting a tile stopped unexpectedly")),
                );
                return Ok((tiles, errors));
            }
            for (tile, got) in got {
                match got {
                    Ok(picture) => tiles.insert(tile, picture),
                    Err(error) => errors.push(error),
                }
            }
        }
    }
}

/// Tiles that threads have got, and are waited for with a condition variable rather than a channel: on macOS a channel
/// parks the waiting thread on a semaphore that the thread makes once, and a process forked from one that waited before
/// is stopped by the system when it waits on its copy.
struct Arrivals {
    state: Mutex<Arrived>,
    changed: Condvar,
}

struct Arrived {
    tiles: Vec<(TileNumber, Result<Option<Arc<Picture>>>)>,
    /// Threads that have not ended.
    working: usize,
    /// Nobody waits for the tiles any more.
    is_abandoned: bool,
}

impl Arrivals {
    fn lock(&self) -> MutexGuard<'_, Arrived> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Counts a thread as ended when it is dropped.
struct Finished(Arc<Arrivals>);

impl Drop for Finished {
    fn drop(&mut self) {
        self.0.lock().working -= 1;
        self.0.changed.notify_one();
    }
}

/// Tells the threads that nobody waits any more, when the one that waited stops.
struct Abandon(Arc<Arrivals>);

impl Drop for Abandon {
    fn drop(&mut self) {
        self.0.lock().is_abandoned = true;
    }
}

impl Shared {
    fn tile(&self, service: &Service, tile: TileNumber) -> Result<Option<Arc<Picture>>> {
        let about = || {
            format_args!(
                "tile {}/{}/{} of {}",
                tile.level, tile.x, tile.y, service.name
            )
            .to_string()
        };
        let cache = self.cache.as_ref();
        let kept = cache.and_then(|cache| cache.get(&service.url, tile));
        let is_fresh = kept.as_ref().is_some_and(|kept| kept.fresh_until > now());
        let kept = match (kept, is_fresh) {
            (Some(kept), true) => kept,
            (kept, _) => match self.ask(service, tile, kept.as_ref()) {
                Ok(Answer::Tile(new)) => {
                    if let Some(cache) = cache.filter(|_| new.fresh_until > 0) {
                        let _ = cache.put(&service.url, tile, &new);
                    }
                    new
                }
                Ok(Answer::Same(fresh_until)) => {
                    let Some(mut kept) = kept else {
                        return Err(Error::new(format!(
                            "cannot download {}: the service answered as if it had been downloaded before",
                            about()
                        )));
                    };
                    kept.fresh_until = fresh_until.unwrap_or(0);
                    if let Some(cache) = cache.filter(|_| fresh_until.is_some()) {
                        let _ = cache.put(&service.url, tile, &kept);
                    }
                    kept
                }
                Err(error) => match kept {
                    Some(kept) => kept,
                    None => return Err(error.context(format_args!("cannot download {}", about()))),
                },
            },
        };
        let Some(bytes) = kept.bytes else {
            return Ok(None);
        };
        let picture = decode(&bytes)
            .map_err(|error| error.context(format_args!("cannot read {}", about())))?;
        Ok(Some(Arc::new(picture)))
    }

    fn computers(&self) -> MutexGuard<'_, HashMap<String, Computer>> {
        self.computers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for a place among the requests to a computer.
    fn take_turn(&self, name: &str) -> Result<Turn<'_>> {
        let mut computers = self.computers();
        loop {
            let computer = computers.entry(name.to_owned()).or_default();
            if let Some((until, why)) = computer.wait_until {
                let left = until.saturating_duration_since(Instant::now());
                if !left.is_zero() {
                    let seconds = left.as_secs().max(1);
                    return Err(Error::new(match why {
                        Why::Asked => {
                            format!("{name} asked to be left alone for {seconds} more seconds")
                        }
                        Why::Silent => format!(
                            "{name} did not answer {MOST_FAILURES} times in a row, and is not asked again for {seconds} \
                             seconds"
                        ),
                    }));
                }
                computer.wait_until = None;
            }
            if computer.busy < AT_ONCE {
                computer.busy += 1;
                return Ok(Turn {
                    web: self,
                    computer: name.to_owned(),
                });
            }
            computers = self
                .freed
                .wait(computers)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// A computer that does not answer again and again is left alone for a while.
    fn count_failure(&self, name: &str, has_failed: bool) {
        if let Some(computer) = self.computers().get_mut(name) {
            computer.failures = if has_failed { computer.failures + 1 } else { 0 };
            if computer.failures >= MOST_FAILURES {
                computer.failures = 0;
                computer.wait_until = Some((Instant::now() + USUAL_WAIT, Why::Silent));
            }
        }
    }

    fn ask(&self, service: &Service, tile: TileNumber, kept: Option<&Kept>) -> Result<Answer> {
        let url = service.tile_url(tile);
        let uri: ureq::http::Uri =
            (url.parse()).map_err(|_| Error::new("its address cannot be read"))?;
        let name = uri.host().unwrap_or_default().to_owned();
        let _turn = self.take_turn(&name)?;
        let mut request = self.agent.get(&url);
        if let Some(kept) = kept {
            if let Some(etag) = &kept.etag {
                request = request.header("If-None-Match", etag);
            }
            if let Some(modified) = &kept.last_modified {
                request = request.header("If-Modified-Since", modified);
            }
        }
        let answered = request.call().and_then(|mut response| {
            let body = match response.status().as_u16() {
                200 => Some(
                    (response.body_mut().with_config())
                        .limit(LARGEST_TILE as u64)
                        .read_to_vec()?,
                ),
                _ => None,
            };
            Ok((response, body))
        });
        let is_silent = (answered.as_ref())
            .is_err_and(|error| !matches!(error, ureq::Error::BodyExceedsLimit(_)));
        self.count_failure(&name, is_silent);
        let (response, bytes) = answered.map_err(|error| Error::new(reason(&error)))?;
        let headers = response.headers();
        let header = |name: &str| {
            (headers.get(name))
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let fresh_until = freshness(header("cache-control"), header("expires"), now());
        let status = response.status().as_u16();
        match status {
            200 | 204 | 404 => {
                let (etag, last_modified) = (header("etag"), header("last-modified"));
                Ok(Answer::Tile(Kept {
                    bytes,
                    etag,
                    last_modified,
                    fresh_until: fresh_until.unwrap_or(0),
                }))
            }
            304 => Ok(Answer::Same(fresh_until)),
            429 | 503 => {
                let wait = header("retry-after")
                    .and_then(|text| wait_from(&text, now()))
                    .unwrap_or(USUAL_WAIT)
                    .min(LONGEST_WAIT);
                if let Some(computer) = self.computers().get_mut(&name) {
                    computer.wait_until = Some((Instant::now() + wait, Why::Asked));
                }
                Err(Error::new(format!(
                    "{name} asked to be left alone for {} seconds",
                    wait.as_secs()
                )))
            }
            _ => Err(Error::new(format!("{name} answered {}", response.status()))),
        }
    }
}

/// What went wrong, in words, without the address: it can hold a key.
fn reason(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "the service took too long to answer".into(),
        ureq::Error::HostNotFound => "its computer was not found; is this computer online?".into(),
        ureq::Error::ConnectionFailed => "its computer could not be reached".into(),
        ureq::Error::BodyExceedsLimit(_) => "the tile is larger than 2 MB".into(),
        ureq::Error::BadUri(_) => "its address cannot be read".into(),
        ureq::Error::Io(error) => printable(&error.to_string()),
        // A bare Linux system or container. The verifier has no error of its own for it.
        ureq::Error::Rustls(rustls::Error::General(text))
            if text.contains("No CA certificates") =>
        {
            "no CA certificates were found on this system, so the service cannot be trusted".into()
        }
        error => printable(&error.to_string()),
    }
}

/// Until when a tile may be used without asking again, in seconds since 1970. `None` when it must not be kept.
fn freshness(cache_control: Option<String>, expires: Option<String>, now: u64) -> Option<u64> {
    if let Some(control) = cache_control {
        let mut max_age = None;
        for directive in control
            .split(',')
            .map(|part| part.trim().to_ascii_lowercase())
        {
            match directive.split_once('=') {
                None if directive == "no-store" => return None,
                None if directive == "no-cache" => return Some(now),
                Some(("max-age", seconds)) => {
                    max_age = seconds.trim_matches('"').parse::<u64>().ok()
                }
                _ => {}
            }
        }
        if let Some(seconds) = max_age {
            return Some(now + seconds.min(KEPT_LONGEST));
        }
    }
    match expires {
        // A date that cannot be read means that it has expired.
        Some(date) => Some(http_date(&date).map_or(now, |date| date.min(now + KEPT_LONGEST))),
        None => Some(now + KEPT_USUALLY),
    }
}

/// `Retry-After`: seconds, or a date.
fn wait_from(text: &str, now: u64) -> Option<Duration> {
    let text = text.trim();
    let seconds = match text.parse::<u64>() {
        Ok(seconds) => seconds,
        Err(_) => http_date(text)?.saturating_sub(now),
    };
    Some(Duration::from_secs(seconds))
}

/// A date as HTTP writes it, `Sun, 06 Nov 1994 08:49:37 GMT`, in seconds since 1970.
fn http_date(text: &str) -> Option<u64> {
    let (_, rest) = text.trim().split_once(", ")?;
    let parts: Vec<&str> = rest.split(' ').collect();
    let [day, month, year, time, "GMT"] = parts[..] else {
        return None;
    };
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS.iter().position(|name| *name == month)? as i64 + 1;
    let (day, year): (i64, i64) = (day.parse().ok()?, year.parse().ok()?);
    let times: Vec<i64> = (time.split(':'))
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    let [hour, minute, second] = times[..] else {
        return None;
    };
    if !(1..=31).contains(&day)
        || !(1970..=9999).contains(&year)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days from 1970-01-01 to a date of the Gregorian calendar.
    let (year, month) = if month <= 2 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * month + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_cycle - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

/// A tile as red, green, blue and opacity.
pub(crate) fn decode(bytes: &[u8]) -> Result<Picture> {
    let picture = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes).map_err(|error| Error::new(format!("it is a damaged PNG: {error}")))?
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        decode_jpeg(bytes)?
    } else {
        return Err(Error::new("it is neither PNG nor JPEG"));
    };
    Ok(picture)
}

fn check_size(width: usize, height: usize) -> Result<()> {
    if width != height || width == 0 || width > WIDEST_TILE {
        return Err(Error::new(format!(
            "it is {width} x {height} pixels, not a square of at most {WIDEST_TILE}"
        )));
    }
    Ok(())
}

fn decode_png(bytes: &[u8]) -> std::result::Result<Picture, Box<dyn std::error::Error>> {
    let limits = png::Limits {
        bytes: 4 * WIDEST_TILE * WIDEST_TILE * 2,
    };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    let (width, height) = (reader.info().width as usize, reader.info().height as usize);
    check_size(width, height)?;
    let mut buffer = vec![0; reader.output_buffer_size().ok_or("it is too large")?];
    let frame = reader.next_frame(&mut buffer)?;
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err("its colours were not expanded".into()),
    };
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in buffer.chunks(frame.line_size).take(height) {
        for pixel in row[..width * channels].chunks_exact(channels) {
            rgba.extend_from_slice(&match *pixel {
                [grey] => [grey, grey, grey, 255],
                [grey, alpha] => [grey, grey, grey, alpha],
                [red, green, blue] => [red, green, blue, 255],
                [red, green, blue, alpha] => [red, green, blue, alpha],
                _ => unreachable!("1 to 4 channels"),
            });
        }
    }
    if rgba.len() != width * height * 4 {
        return Err("it has fewer rows than it says".into());
    }
    Ok(Picture {
        width,
        height,
        rgba,
    })
}

fn decode_jpeg(bytes: &[u8]) -> Result<Picture> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    engine::start();
    let name = format!(
        "/vsimem/geotiffy-tile-{}.jpg",
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    gdal::vsi::create_mem_file(&name, bytes.to_vec())?;
    let read = || {
        engine::forget_error();
        let dataset = Dataset::open_ex(
            &name,
            DatasetOptions {
                open_flags: GdalOpenFlags::GDAL_OF_READONLY | GdalOpenFlags::GDAL_OF_RASTER,
                allowed_drivers: Some(&["JPEG"]),
                ..Default::default()
            },
        )
        .map_err(|_| Error::new("it is a damaged JPEG"))?;
        let (width, height) = dataset.raster_size();
        check_size(width, height)?;
        let count = dataset.raster_count();
        if !matches!(count, 1 | 3) {
            return Err(Error::new(format!("it is a JPEG with {count} bands")));
        }
        let bands = (1..=count)
            .map(|band| {
                let band = dataset.rasterband(band)?;
                Ok(band.read_as::<u8>((0, 0), (width, height), (width, height), None)?)
            })
            .collect::<Result<Vec<_>>>()
            .map_err(|_| Error::new("it is a damaged JPEG"))?;
        let mut rgba = Vec::with_capacity(width * height * 4);
        for at in 0..width * height {
            let value = |band: usize| bands[band.min(bands.len() - 1)].data()[at];
            rgba.extend_from_slice(&[value(0), value(1), value(2), 255]);
        }
        Ok(Picture {
            width,
            height,
            rgba,
        })
    };
    let picture = read();
    let _ = gdal::vsi::unlink_mem_file(&name);
    picture
}

#[cfg(test)]
mod tests;
