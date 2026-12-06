"""Encode the approved golden controller artwork as Windows application assets.

Requires Python 3 and Pillow. Run: python assets/make_icon.py
Visual changes belong in icon-source.png; this script only resizes and encodes it.
"""
from pathlib import Path
from PIL import Image

root = Path(__file__).parent
with Image.open(root / "icon-source.png") as source:
    source = source.convert("RGBA")
    if source.width != source.height:
        raise ValueError("The icon source must be square")
    sizes = [(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)]
    source.save(root / "icon.ico", sizes=sizes)
    source.resize((256, 256), Image.Resampling.LANCZOS).save(root / "icon.png")
    (root / "tray-icon.rgba").write_bytes(
        source.resize((32, 32), Image.Resampling.LANCZOS).tobytes()
    )
print("Encoded icon.ico, icon.png and tray-icon.rgba from icon-source.png")
