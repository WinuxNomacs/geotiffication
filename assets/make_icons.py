"""Makes the icons from icon.svg, after a change to it:

uv run --no-project --with resvg-py==0.5.0 --with pillow==13.0.0 python -I assets/make_icons.py
"""

import io
from pathlib import Path

import resvg_py
from PIL import Image

HERE = Path(__file__).parent
# Windows picks one by the place and the scale of the screen.
SIZES = [16, 20, 24, 32, 40, 48, 64, 256]


def drawn(size: int) -> Image.Image:
    png = resvg_py.svg_to_bytes(svg_path=str(HERE / "icon.svg"), width=size, height=size)
    return Image.open(io.BytesIO(bytes(png))).convert("RGBA")


pictures = [drawn(size) for size in SIZES]
pictures[-1].save(HERE / "icon.png", optimize=True)
pictures[-1].save(HERE / "icon.ico", sizes=[(size, size) for size in SIZES], append_images=pictures[:-1])
