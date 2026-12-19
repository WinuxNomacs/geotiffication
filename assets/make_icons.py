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


def framed(size: int) -> Image.Image:
    """As icons of macOS are drawn: the shape in 824 of 1024 points, with room around it."""
    inner = round(size * 824 / 1024)
    picture = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    picture.paste(drawn(inner), ((size - inner) // 2, (size - inner) // 2))
    return picture


pictures = [drawn(size) for size in SIZES]
pictures[-1].save(HERE / "icon.png", optimize=True)
pictures[-1].save(HERE / "icon.ico", sizes=[(size, size) for size in SIZES], append_images=pictures[:-1])

# macOS picks from these by the size and the scale of the screen, up to 512 points at twice the scale.
mac = [framed(size) for size in [16, 32, 64, 128, 256, 512, 1024]]
mac[-1].save(HERE / "icon.icns", append_images=mac[:-1])

# The pictures of the installer for Windows: one behind the headings of its pages, one on its first and last.
banner = Image.new("RGB", (493, 58), "white")
banner.paste(drawn(44), (440, 7), drawn(44))
banner.save(HERE / "installer-banner.bmp")
dialog = Image.new("RGB", (493, 312), "white")
dialog.paste("#16324F", (0, 0, 164, 312))
dialog.paste(drawn(132), (16, 90), drawn(132))
dialog.save(HERE / "installer-dialog.bmp")
