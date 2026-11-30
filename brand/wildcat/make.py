"""Makes the images the web site and the editor extension use from the wildcat logo (`source.png`, 1536 x 1024,
drawn on #00040c).

The picture is light drawn on a dark ground: its glow is light added to the ground. So the ground is taken out
by undoing that addition, which leaves each pixel's colour and how much of it there is (its alpha):

- `logo-dark.webp`: for dark pages, the colours as drawn, the ground made transparent.
- `logo-light.webp`: for light pages. Silver on white would vanish, so what is grey or white (the letters, the
  line of the cat) is made dark navy, the cyan ring is kept a little darker, and the faintest glow is dropped.
- `logo-small-dark.webp`, `logo-small-light.webp`: the same, without most of the glow, 88 pixels high, for the
  top of every page.
- `favicon.png` (64) and `apple-touch-icon.png` (180): a square around the letters, on the ground as drawn.

They are written to `website/plain/assets/`. One more is written to `editors/vscode/`:

- `icon.png` (256): the icon the VS Code extension and its publisher have in a store. The whole logo with its
  glow, nothing of it cut, on a tile of the ground made flat, with round corners and nothing outside them.

Run from the repository root:

    uv venv /tmp/sg-wildcat && uv pip install --python /tmp/sg-wildcat/bin/python pillow==13.0.0 numpy==2.5.5
    /tmp/sg-wildcat/bin/python brand/wildcat/make.py
"""
import os

import numpy as np
from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "..", "website", "plain", "assets")
EXTENSION = os.path.join(HERE, "..", "..", "editors", "vscode")

source = Image.open(os.path.join(HERE, "source.png")).convert("RGB")
GROUND = np.array([0, 4, 12], dtype=float)
# The ground is not quite flat: away from the drawing it rises by up to 9 (of 255). What rises less than this is
# the ground, not light, or it would show as a faint box around the logo.
FLOOR = 12 / 243
NAVY = np.array([11, 18, 32], dtype=float)  # the text colour of the light pages
SLATE = np.array([70, 84, 104], dtype=float)  # the shadows of the letters, on light pages

# The boxes, in pixels of the source: the mark with its glow, the mark alone, and a square on the letters.
WITH_GLOW = (215, 105, 1270, 915)
MARK = (280, 150, 1232, 810)
SQUARE = (330, 110, 1190, 970)


def unground(rgb):
    """Light added to the ground, made a colour with an alpha: alpha is how far the brightest channel rose."""
    lifted = np.clip(rgb - GROUND, 0, None)
    alpha = np.clip(lifted.max(axis=2) / (255 - GROUND.min()), 0, 1)
    colour = np.where(alpha[..., None] > 0, lifted / np.maximum(alpha[..., None], 1e-6) + GROUND, 0)
    alpha = np.clip((alpha - FLOOR) / (1 - FLOOR), 0, 1)
    return np.clip(colour, 0, 255), alpha


def for_dark(rgb):
    colour, alpha = unground(rgb)
    return colour, alpha


def for_light(rgb):
    colour, alpha = unground(rgb)
    # How grey a pixel is: 0 for the cyan of the ring, 1 for the silver of the letters.
    spread = (colour.max(axis=2) - colour.min(axis=2)) / np.maximum(colour.max(axis=2), 1)
    grey = np.clip(1 - spread / 0.35, 0, 1)[..., None]
    light = colour.mean(axis=2, keepdims=True) / 255
    dark = NAVY + (SLATE - NAVY) * (1 - light)
    cyan = colour * 0.78
    colour = grey * dark + (1 - grey) * cyan
    # The faint glow reads as haze on white: below a fifth it is dropped, and it reaches full at three fifths.
    alpha = np.clip((alpha - 0.2) / 0.4, 0, 1)
    # Silver reads lighter than it is: the letters are made solid where they were nearly so.
    alpha = np.where(grey[..., 0] > 0.5, np.clip(alpha * 1.6, 0, 1), alpha)
    return colour, alpha


def save(box, size, name, mode=None, **options):
    image = source.crop(box).resize(size, Image.LANCZOS)
    if mode is not None:
        colour, alpha = mode(np.asarray(image).astype(float))
        rgba = np.dstack([colour, alpha * 255]).round().astype(np.uint8)
        image = Image.fromarray(rgba, "RGBA")
    image.save(os.path.join(OUT, name), **options)
    print(name, image.size)


def width(box, w):
    return (w, round((box[3] - box[1]) * w / (box[2] - box[0])))


def height(box, h):
    return (round((box[2] - box[0]) * h / (box[3] - box[1])), h)


save(WITH_GLOW, width(WITH_GLOW, 880), "logo-dark.webp", for_dark, quality=90, method=6)
save(WITH_GLOW, width(WITH_GLOW, 880), "logo-light.webp", for_light, quality=90, method=6)
save(MARK, height(MARK, 88), "logo-small-dark.webp", for_dark, quality=92, method=6)
save(MARK, height(MARK, 88), "logo-small-light.webp", for_light, quality=92, method=6)
save(SQUARE, (64, 64), "favicon.png", optimize=True)
save(SQUARE, (180, 180), "apple-touch-icon.png", optimize=True)


def social_card():
    """The preview shown when a link to the site or the repository is shared: 1200 x 630, the logo with its glow
    on the ground as drawn, the tagline under it in Outfit (the font of the earlier wordmark, `brand/src/`), and the
    address in the cyan of the ring."""
    card = Image.new("RGB", (1200, 630), tuple(int(c) for c in GROUND))
    # The ground of the source is not flat (see FLOOR): pasted as it is, it shows as a box. The logo is put down
    # without its ground, as on the dark pages, on a ground that is flat.
    logo = source.crop(WITH_GLOW).resize(height(WITH_GLOW, 430), Image.LANCZOS)
    colour, alpha = for_dark(np.asarray(logo).astype(float))
    logo = Image.fromarray(np.dstack([colour, alpha * 255]).round().astype(np.uint8), "RGBA")
    card.paste(logo, ((1200 - logo.width) // 2, 18), logo)
    font = os.path.join(HERE, "..", "src", "Outfit.ttf")
    draw = ImageDraw.Draw(card)
    for text, size, colour, y in (
        ("Small enough to know by heart. Safe and fast by construction.", 38, (226, 232, 240), 482),
        ("sg-lang.org", 30, (34, 211, 238), 552),
    ):
        face = ImageFont.truetype(font, size)
        face.set_variation_by_axes([400])
        left, _, right, _ = draw.textbbox((0, 0), text, font=face)
        draw.text(((1200 - (right - left)) // 2 - left, y), text, font=face, fill=colour)
    card.save(os.path.join(OUT, "social-card.png"), optimize=True)
    print("social-card.png", card.size)


social_card()


def store_icon():
    """The icon of the extension and of its publisher in a store, where one picture stands on light and on dark
    pages alike: the logo brings its own ground. The mark with its glow is 468 of the 512 pixels wide, so the
    ring, the ear and the nose of the cat are whole, with air round them; it is put 4 pixels lower than the
    middle, since its box holds more glow under the mark than over it and the mark would look high. The ground
    is flat, as on the card: pasted as it is, the ground of the source shows as a box. The corners are a quarter circle of 112 pixels, and outside
    them the picture is transparent. It is made at 512 and halved, which smooths the corners."""
    tile = Image.new("RGBA", (512, 512), tuple(int(c) for c in GROUND) + (255,))
    logo = source.crop(WITH_GLOW).resize(width(WITH_GLOW, 468), Image.LANCZOS)
    colour, alpha = for_dark(np.asarray(logo).astype(float))
    logo = Image.fromarray(np.dstack([colour, alpha * 255]).round().astype(np.uint8), "RGBA")
    tile.paste(logo, ((512 - logo.width) // 2, (512 - logo.height) // 2 + 4), logo)
    corners = Image.new("L", tile.size, 0)
    ImageDraw.Draw(corners).rounded_rectangle((0, 0, 511, 511), radius=112, fill=255)
    tile.putalpha(corners)
    icon = tile.resize((256, 256), Image.LANCZOS)
    icon.save(os.path.join(EXTENSION, "icon.png"), optimize=True)
    print("icon.png", icon.size)


store_icon()
