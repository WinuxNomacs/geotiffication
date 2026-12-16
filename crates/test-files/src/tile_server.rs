//! A web server of map tiles for the tests, on 127.0.0.1 only, so that nothing leaves the computer. It answers as the
//! test says, and remembers what it was asked.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use gdal::DriverManager;
use gdal::raster::Buffer;

/// What the server was asked.
#[derive(Debug, Clone)]
pub struct Request {
    pub path: String,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter())
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
    }

    /// Level, column and row, from a path of the form `/z/x/y.ending`.
    pub fn tile(&self) -> Option<(u8, u32, u32)> {
        let path = self.path.split('?').next()?;
        let mut parts = path.trim_start_matches('/').split('/');
        let level = parts.next()?.parse().ok()?;
        let x = parts.next()?.parse().ok()?;
        let y = parts.next()?.split('.').next()?.parse().ok()?;
        Some((level, x, y))
    }
}

/// How to answer.
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Waited before answering.
    pub delay: Duration,
    /// Closes the connection without an answer.
    pub hangs_up: bool,
}

impl Reply {
    pub fn new(status: u16, body: Vec<u8>) -> Reply {
        Reply {
            status,
            headers: Vec::new(),
            body,
            delay: Duration::ZERO,
            hangs_up: false,
        }
    }

    pub fn none() -> Reply {
        Reply {
            hangs_up: true,
            ..Reply::new(0, Vec::new())
        }
    }

    pub fn with(mut self, name: &str, value: &str) -> Reply {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn after(mut self, delay: Duration) -> Reply {
        self.delay = delay;
        self
    }
}

type Answer = dyn Fn(&Request) -> Reply + Send + Sync;

pub struct TileServer {
    /// `http://127.0.0.1:<port>`
    pub address: String,
    requests: Arc<Mutex<Vec<Request>>>,
    most_at_once: Arc<AtomicUsize>,
}

impl TileServer {
    /// Starts a server that answers each request as `answer` says, until the test ends.
    pub fn start(answer: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> TileServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let at_once = Arc::new(AtomicUsize::new(0));
        let most_at_once = Arc::new(AtomicUsize::new(0));
        let answer: Arc<Answer> = Arc::new(answer);
        let (kept, most) = (requests.clone(), most_at_once.clone());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (answer, kept, at_once, most) =
                    (answer.clone(), kept.clone(), at_once.clone(), most.clone());
                thread::spawn(move || {
                    let counted = |request: &Request| {
                        let now = at_once.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                        let reply = answer(request);
                        thread::sleep(reply.delay);
                        // Before it is sent: whoever has it may ask for the next one at once.
                        at_once.fetch_sub(1, Ordering::SeqCst);
                        reply
                    };
                    serve(stream, &counted, &kept);
                });
            }
        });
        TileServer {
            address,
            requests,
            most_at_once,
        }
    }

    /// Serves synthetic PNG tiles at `/z/x/y.png`, to be kept for an hour.
    pub fn of_tiles() -> TileServer {
        TileServer::start(|request| match request.tile() {
            Some((level, x, y)) => Reply::new(200, tile_png(level, x, y))
                .with("Content-Type", "image/png")
                .with("Cache-Control", "max-age=3600"),
            None => Reply::new(404, Vec::new()),
        })
    }

    /// The address of a tile, as a service names it.
    pub fn url(&self) -> String {
        format!("{}/{{z}}/{{x}}/{{y}}.png", self.address)
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    /// The most requests that were answered at the same time.
    pub fn most_at_once(&self) -> usize {
        self.most_at_once.load(Ordering::SeqCst)
    }
}

fn serve(mut stream: TcpStream, answer: &dyn Fn(&Request) -> Reply, kept: &Mutex<Vec<Request>>) {
    let mut head = Vec::new();
    let mut byte = [0; 1];
    while !head.ends_with(b"\r\n\r\n") && head.len() < 16 * 1024 {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
    }
    let head = String::from_utf8_lossy(&head);
    let mut lines = head.split("\r\n");
    let path = (lines.next().unwrap_or_default().split(' ').nth(1))
        .unwrap_or_default()
        .to_owned();
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let request = Request { path, headers };
    kept.lock().unwrap().push(request.clone());
    let reply = answer(&request);
    if reply.hangs_up {
        return;
    }
    let mut text = format!("HTTP/1.1 {} Test\r\nConnection: close\r\n", reply.status);
    if !matches!(reply.status, 204 | 304) {
        text += &format!("Content-Length: {}\r\n", reply.body.len());
    }
    for (name, value) in &reply.headers {
        text += &format!("{name}: {value}\r\n");
    }
    text += "\r\n";
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.write_all(&reply.body);
}

/// The colour of a pixel of a synthetic tile: its column and row, and a blue that tells tiles apart.
pub fn tile_colour(level: u8, x: u32, y: u32, column: usize, row: usize) -> [u8; 4] {
    let blue = (u32::from(level) * 101 + x * 37 + y * 11) % 256;
    [column as u8, row as u8, blue as u8, 255]
}

/// A synthetic tile of 256 pixels as PNG, written by GDAL.
pub fn tile_png(level: u8, x: u32, y: u32) -> Vec<u8> {
    encode(level, x, y, "PNG", 4)
}

/// The same as JPEG, without opacity. JPEG changes the colours a little.
pub fn tile_jpeg(level: u8, x: u32, y: u32) -> Vec<u8> {
    encode(level, x, y, "JPEG", 3)
}

/// A picture of any size as PNG, for tiles that are not as they should be.
pub fn png_of_size(width: usize, height: usize) -> Vec<u8> {
    write(width, height, 4, "PNG", |_, _, band| band as u8 * 60)
}

fn encode(level: u8, x: u32, y: u32, driver: &str, bands: usize) -> Vec<u8> {
    write(256, 256, bands, driver, |column, row, band| {
        tile_colour(level, x, y, column, row)[band]
    })
}

fn write(
    width: usize,
    height: usize,
    bands: usize,
    driver: &str,
    value: impl Fn(usize, usize, usize) -> u8,
) -> Vec<u8> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let memory = DriverManager::get_driver_by_name("MEM").unwrap();
    let picture = memory
        .create_with_band_type::<u8, _>("", width, height, bands)
        .unwrap();
    for band in 0..bands {
        let pixels = (0..height)
            .flat_map(|row| (0..width).map(move |column| (column, row)))
            .map(|(column, row)| value(column, row, band))
            .collect();
        let mut buffer = Buffer::new((width, height), pixels);
        let mut written = picture.rasterband(band + 1).unwrap();
        written.write((0, 0), (width, height), &mut buffer).unwrap();
    }
    let name = format!("/vsimem/test-tile-{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let encoder = DriverManager::get_driver_by_name(driver).unwrap();
    drop(
        picture
            .create_copy(&encoder, &name, &Default::default())
            .unwrap(),
    );
    let bytes = gdal::vsi::get_vsi_mem_file_bytes_owned(&name).unwrap();
    let _ = gdal::vsi::unlink_mem_file(&name);
    bytes
}
