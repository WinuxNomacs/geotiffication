import json
import struct
import threading
import time
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import numpy as np
import pytest

import geotiffy

SURVEY = Path(__file__).parents[2] / "core" / "tests" / "data" / "aukerman"


@pytest.fixture
def survey():
    """Pieces of a real drone survey: `dsm.tif`, `dtm.tif` and `orthophoto.tif`."""
    return SURVEY


@pytest.fixture
def heights():
    """Heights on 300 x 200 pixels, with a hole. Each is exact in 32 bits."""
    rows, columns = np.mgrid[0:200, 0:300]
    heights = ((3 * columns + 7 * rows) * 0.25).astype("float32")
    heights[20:40, 50:90] = np.nan
    return heights


@pytest.fixture
def hills(tmp_path, heights):
    """Those heights as a file, whose pixels are 10 m wide and 5 m high."""
    path = tmp_path / "hills.tif"
    geotiffy.write(path, heights, crs=32631, bounds=(500000, 4982000, 503000, 4983000), nodata=-9999)
    return path


@pytest.fixture(autouse=True, scope="session")
def own_tiles(tmp_path_factory):
    """Tests leave the tiles that the user has kept alone."""
    with pytest.MonkeyPatch.context() as patch:
        patch.setenv("GEOTIFFY_SETTINGS", str(tmp_path_factory.mktemp("settings") / "settings.json"))
        yield


class TileServer:
    """A service of map tiles on this computer only. Each tile has one colour."""

    def __init__(self):
        self.asked = []
        self.status = 200
        self.delay = 0.0
        ours = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                ours.asked.append(self.path)
                time.sleep(ours.delay)
                level, x, y = self.path.split("?")[0].strip("/").removesuffix(".png").split("/")
                body = png(tile_colour(int(level), int(x), int(y))) if ours.status == 200 else b""
                self.send_response(ours.status)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.handle_error = lambda *_: None  # Whoever asked may be gone.
        self.url = f"http://127.0.0.1:{self.server.server_port}/{{z}}/{{x}}/{{y}}.png"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()


@pytest.fixture
def tiles():
    server = TileServer()
    yield server
    server.server.shutdown()
    server.server.server_close()


def tile_colour(level, x, y):
    return (level * 10, x % 256, y % 256, 255)


def png(colour, side=256):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", side, side, 8, 6, 0, 0, 0)
    rows = zlib.compress((b"\0" + bytes(colour) * side) * side)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", rows) + chunk(b"IEND", b"")


def write_polygons(path, *features, epsg=32631, column="name"):
    """A GeoJSON file. Each feature has its corners, and a name in this column."""
    system = {"type": "name", "properties": {"name": f"urn:ogc:def:crs:EPSG::{epsg}"}}
    written = [
        {
            "type": "Feature",
            "properties": {column: feature["name"]},
            "geometry": {"type": "Polygon", "coordinates": [[*feature["corners"], feature["corners"][0]]]},
        }
        for feature in features
    ]
    path.write_text(json.dumps({"type": "FeatureCollection", "crs": system, "features": written}))


def names(folder):
    return sorted(file.name for file in folder.iterdir())
