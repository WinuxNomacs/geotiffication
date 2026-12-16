//! Downloads from a server on 127.0.0.1 that answers as each test needs.

use std::ops::ControlFlow;
use std::time::Duration;

use test_files::tile_server::{Reply, TileServer, png_of_size, tile_colour, tile_jpeg, tile_png};

use super::*;

const TILE: TileNumber = TileNumber {
    level: 3,
    x: 4,
    y: 5,
};

fn service(server: &TileServer) -> Service {
    Service::own("Test", &server.url(), 19, "© test").unwrap()
}

fn web(cache: &tempfile::TempDir) -> Web {
    Web::with_timeout(Some(cache.path().to_owned()), Duration::from_secs(5))
}

#[test]
fn a_tile_is_downloaded_once_and_kept_while_it_is_fresh() {
    let server = TileServer::of_tiles();
    let cache = tempfile::tempdir().unwrap();
    let picture = web(&cache).tile(&service(&server), TILE).unwrap().unwrap();
    assert_eq!((picture.width, picture.height), (256, 256));
    let at = (7 * 256 + 9) * 4;
    assert_eq!(picture.rgba[at..at + 4], tile_colour(3, 4, 5, 9, 7));
    // Another run of the program finds it on the disk.
    let again = web(&cache).tile(&service(&server), TILE).unwrap().unwrap();
    assert_eq!(again, picture);
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].path, "/3/4/5.png");
    let agent = requests[0].header("user-agent").unwrap();
    let expected = format!(
        "geotiffy/{} (+https://github.com/WinuxNomacs/geotiffy)",
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(agent, expected);
}

#[test]
fn a_tile_that_is_no_longer_fresh_is_asked_for_again_and_kept_when_unchanged() {
    let server = TileServer::start(|request| match request.header("if-none-match") {
        Some("\"one\"") => Reply::new(304, Vec::new()).with("Cache-Control", "max-age=3600"),
        _ => Reply::new(200, tile_png(3, 4, 5))
            .with("ETag", "\"one\"")
            .with("Last-Modified", "Sun, 06 Nov 1994 08:49:37 GMT")
            .with("Cache-Control", "no-cache"),
    });
    let cache = tempfile::tempdir().unwrap();
    let web = web(&cache);
    let first = web.tile(&service(&server), TILE).unwrap();
    let second = web.tile(&service(&server), TILE).unwrap();
    let third = web.tile(&service(&server), TILE).unwrap();
    assert_eq!(first, second);
    assert_eq!(second, third);
    let requests = server.requests();
    assert_eq!(
        requests.len(),
        2,
        "the answer 304 made it fresh for an hour"
    );
    assert_eq!(requests[0].header("if-none-match"), None);
    assert_eq!(requests[1].header("if-none-match"), Some("\"one\""));
    assert_eq!(
        requests[1].header("if-modified-since"),
        Some("Sun, 06 Nov 1994 08:49:37 GMT")
    );
}

#[test]
fn without_its_service_a_kept_tile_is_used_however_old() {
    let is_down = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let down = is_down.clone();
    let server = TileServer::start(move |_| match down.load(Ordering::SeqCst) {
        true => Reply::new(500, Vec::new()),
        false => Reply::new(200, tile_png(3, 4, 5)).with("Cache-Control", "max-age=0"),
    });
    let cache = tempfile::tempdir().unwrap();
    let kept = web(&cache).tile(&service(&server), TILE).unwrap();
    is_down.store(true, Ordering::SeqCst);
    assert_eq!(web(&cache).tile(&service(&server), TILE).unwrap(), kept);
    assert_eq!(server.requests().len(), 2);
    // Nothing kept: the error says what happened.
    let error = web(&tempfile::tempdir().unwrap())
        .tile(&service(&server), TILE)
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "cannot download tile 3/4/5 of Test: 127.0.0.1 answered 500 Internal Server Error"
    );
}

#[test]
fn a_tile_the_service_does_not_have_is_see_through_and_not_asked_for_again() {
    let server = TileServer::start(|_| Reply::new(404, Vec::new()));
    let cache = tempfile::tempdir().unwrap();
    assert_eq!(web(&cache).tile(&service(&server), TILE).unwrap(), None);
    assert_eq!(web(&cache).tile(&service(&server), TILE).unwrap(), None);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_tile_that_must_not_be_kept_is_not_written_to_the_disk() {
    let server = TileServer::start(|_| {
        Reply::new(200, tile_png(3, 4, 5)).with("Cache-Control", "private, no-store")
    });
    let cache = tempfile::tempdir().unwrap();
    let web = web(&cache);
    for _ in 0..2 {
        assert!(web.tile(&service(&server), TILE).unwrap().is_some());
    }
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn a_computer_that_asks_to_wait_is_left_alone_as_long_as_it_says() {
    let server = TileServer::start(|_| Reply::new(429, Vec::new()).with("Retry-After", "120"));
    let cache = tempfile::tempdir().unwrap();
    let web = web(&cache);
    let error = web.tile(&service(&server), TILE).unwrap_err().to_string();
    assert!(
        error.ends_with("127.0.0.1 asked to be left alone for 120 seconds"),
        "{error}"
    );
    let other = TileNumber { x: 5, ..TILE };
    let error = web.tile(&service(&server), other).unwrap_err().to_string();
    assert!(
        error.contains("127.0.0.1 asked to be left alone for 1"),
        "{error}"
    );
    assert_eq!(
        server.requests().len(),
        1,
        "the second tile was not asked for"
    );
}

#[test]
fn each_computer_is_asked_for_at_most_two_tiles_at_once() {
    let server = TileServer::start(|request| {
        let (level, x, y) = request.tile().unwrap();
        Reply::new(200, tile_png(level, x, y)).after(Duration::from_millis(150))
    });
    let tiles: Vec<TileNumber> = (0..8).map(|x| TileNumber { x, ..TILE }).collect();
    let mut told = Vec::new();
    let (found, errors) = web(&tempfile::tempdir().unwrap())
        .tiles(&service(&server), &tiles, &mut |done| {
            told.push(done);
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!((told[0], told.last()), (0.0, Some(&1.0)));
    assert!(told.is_sorted());
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(found.len(), 8);
    assert_eq!(server.most_at_once(), 2);
}

#[test]
fn a_service_that_takes_too_long_is_given_up() {
    let server =
        TileServer::start(|_| Reply::new(200, tile_png(3, 4, 5)).after(Duration::from_secs(3)));
    let web = Web::with_timeout(None, Duration::from_millis(500));
    let error = web.tile(&service(&server), TILE).unwrap_err().to_string();
    assert!(
        error.ends_with("the service took too long to answer"),
        "{error}"
    );
}

#[test]
fn getting_tiles_can_be_stopped_while_a_service_does_not_answer() {
    let server =
        TileServer::start(|_| Reply::new(200, tile_png(3, 4, 5)).after(Duration::from_millis(600)));
    let tiles: Vec<TileNumber> = (0..8).map(|x| TileNumber { x, ..TILE }).collect();
    let web = Web::with_timeout(None, Duration::from_secs(5));
    let start = Instant::now();
    let stopped = web.tiles(&service(&server), &tiles, &mut |_| match start.elapsed()
        < Duration::from_millis(200)
    {
        true => ControlFlow::Continue(()),
        false => ControlFlow::Break(()),
    });
    assert!(stopped.unwrap_err().is_cancelled());
    assert!(start.elapsed() < Duration::from_millis(550));
    // Each of the four threads ends its tile, and begins no other.
    thread::sleep(Duration::from_secs(2));
    assert_eq!(server.requests().len(), 4);
}

#[test]
fn a_computer_that_does_not_answer_again_and_again_is_left_alone_for_a_while() {
    let is_down = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let down = is_down.clone();
    let server = TileServer::start(move |_| match down.load(Ordering::SeqCst) {
        true => Reply::none(),
        false => Reply::new(200, tile_png(3, 4, 5)),
    });
    let web = Web::with_timeout(None, Duration::from_secs(30));
    let get = |x| {
        let tile = TileNumber { x, ..TILE };
        web.tile(&service(&server), tile)
            .map_err(|error| error.to_string())
    };
    for _ in 0..2 {
        // An answer between the failures makes good for them.
        is_down.store(true, Ordering::SeqCst);
        for x in 0..7 {
            let error = get(x).unwrap_err();
            assert!(!error.contains("in a row"), "{error}");
        }
        is_down.store(false, Ordering::SeqCst);
        get(7).unwrap();
    }

    // It answers too late. Nothing here has to arrive within the short time, so a busy computer changes nothing.
    let server = TileServer::start(|_| Reply::new(200, Vec::new()).after(Duration::from_secs(600)));
    let web = Web::with_timeout(None, Duration::from_millis(100));
    let tiles: Vec<TileNumber> = (0..100).map(|x| TileNumber { x, ..TILE }).collect();
    let (found, errors) = web
        .tiles(
            &service(&server),
            &tiles,
            &mut |_| ControlFlow::Continue(()),
        )
        .unwrap();
    assert_eq!((found.len(), errors.len()), (0, 100));
    let expected = "127.0.0.1 did not answer 8 times in a row, and is not asked again for";
    let not_asked = errors
        .iter()
        .filter(|error| error.to_string().contains(expected))
        .count();
    // Two are under way at once, so one more than 8 can have begun.
    assert!((91..=92).contains(&not_asked), "{errors:?}");
    assert!(server.requests().len() <= 9);
}

#[test]
fn tiles_that_are_not_as_they_should_be_are_errors_and_never_crashes() {
    let mut damaged = tile_png(3, 4, 5);
    damaged.truncate(damaged.len() / 2);
    let mut damaged_jpeg = tile_jpeg(3, 4, 5);
    damaged_jpeg.truncate(200);
    for (body, why) in [
        (
            b"<html>Not found</html>".to_vec(),
            "it is neither PNG nor JPEG",
        ),
        (png_of_size(600, 600), "it is 600 x 600 pixels"),
        (png_of_size(256, 128), "it is 256 x 128 pixels"),
        (damaged, "it is a damaged PNG"),
        (damaged_jpeg, "it is a damaged JPEG"),
        (vec![0x89; LARGEST_TILE + 1], "the tile is larger than 2 MB"),
    ] {
        let server = TileServer::start(move |_| Reply::new(200, body.clone()));
        let error = (Web::with_timeout(None, Duration::from_secs(5)))
            .tile(&service(&server), TILE)
            .unwrap_err()
            .to_string();
        assert!(error.contains(why), "{why}: {error}");
    }
}

#[test]
fn a_jpeg_tile_is_read_with_its_colours() {
    let picture = decode(&tile_jpeg(3, 4, 5)).unwrap();
    assert_eq!((picture.width, picture.height), (256, 256));
    let at = (100 * 256 + 50) * 4;
    let expected = tile_colour(3, 4, 5, 50, 100);
    for channel in 0..3 {
        let difference = picture.rgba[at + channel].abs_diff(expected[channel]);
        assert!(difference <= 8, "channel {channel}: {difference}");
    }
    assert_eq!(picture.rgba[at + 3], 255);
}

#[test]
fn a_key_in_the_address_of_a_service_never_shows_in_an_error() {
    let server = TileServer::start(|_| Reply::new(500, Vec::new()));
    let service = Service::own("Keyed", &format!("{}?key=secret", server.url()), 19, "").unwrap();
    let error = (Web::with_timeout(None, Duration::from_secs(5)))
        .tile(&service, TILE)
        .unwrap_err()
        .to_string();
    assert!(!error.contains("secret"), "{error}");
    assert_eq!(server.requests()[0].path, "/3/4/5.png?key=secret");
}

#[test]
fn a_system_without_certificates_is_named_as_the_reason() {
    let error = rustls::Error::General("No CA certificates were loaded from the system".into());
    assert_eq!(
        reason(&ureq::Error::Rustls(error)),
        "no CA certificates were found on this system, so the service cannot be trusted"
    );
}

#[test]
fn how_long_a_tile_is_kept_follows_what_its_service_says() {
    // In 1994, so that dates of that year lie ahead.
    let now = 784_000_000;
    let fresh = |control: Option<&str>, expires: Option<&str>| {
        freshness(control.map(Into::into), expires.map(Into::into), now)
    };
    assert_eq!(fresh(Some("max-age=600"), None), Some(now + 600));
    assert_eq!(
        fresh(
            Some("public, max-age=\"60\""),
            Some("Sun, 06 Nov 1994 08:49:37 GMT")
        ),
        Some(now + 60)
    );
    assert_eq!(
        fresh(Some("max-age=999999999999"), None),
        Some(now + KEPT_LONGEST)
    );
    assert_eq!(fresh(Some("no-cache"), None), Some(now));
    assert_eq!(fresh(Some("No-Store"), None), None);
    assert_eq!(
        fresh(Some("public"), Some("Sun, 06 Nov 1994 08:49:37 GMT")),
        Some(784_111_777)
    );
    assert_eq!(
        fresh(None, Some("0")),
        Some(now),
        "a date that cannot be read has expired"
    );
    assert_eq!(fresh(None, None), Some(now + KEPT_USUALLY));
    // The example of RFC 9110, and the last second of a leap year.
    assert_eq!(
        http_date("Sun, 06 Nov 1994 08:49:37 GMT"),
        Some(784_111_777)
    );
    assert_eq!(
        http_date("Sat, 31 Dec 2016 23:59:59 GMT"),
        Some(1_483_228_799)
    );
    assert_eq!(http_date("Sunday, 06-Nov-94 08:49:37 GMT"), None);
    assert_eq!(http_date("Sun, 06 Nov 1994 25:49:37 GMT"), None);
    assert_eq!(wait_from("30", now), Some(Duration::from_secs(30)));
    assert_eq!(
        wait_from("Sun, 06 Nov 1994 08:49:37 GMT", 784_111_800),
        Some(Duration::ZERO)
    );
}
