# The sg-lang logo

The logo is the **S-cat**: a cat whose head and body make an S, with one blue and one amber eye, as Pasha,
the cat of SG, has. The name is written **sg-lang** in the logo, the repository and the domain, and the
language is called **SG** in text.

Tagline: **A small, memory-safe systems programming language.** (choice 2564, which replaced 2080). The
S-cat's social card (`web/social-card.png`) still shows an earlier one, **Safe by design. Fast by default.**; the
card in use is the wildcat's, below.

## The next logo: the wildcat

**The wildcat** (`wildcat/source.png`, 1536 x 1024) is the logo of the plain site (`website/plain/`, choice
2081): the letters SG in silver, a wildcat's head over the G, and a cyan ring of light, on a ground of `#00040c`.
It is a picture with a glow, not a drawing. `wildcat/make.py` takes the ground out (the glow is light added to
it, so each pixel keeps its colour and gets an alpha) and makes two of it: for dark pages the colours as drawn,
for light pages the silver and white made dark navy, since they would vanish on white. It cuts and sizes the files
the site uses (`logo-light.webp`, `logo-dark.webp`, `logo-small-light.webp`, `logo-small-dark.webp`, and, on
the ground as drawn, `favicon.png` and `apple-touch-icon.png`, in `website/plain/assets/`). It also makes the
card shown when a link is shared (`social-card.png`, 1200 x 630): the logo on the ground, the tagline under it
in Outfit, and the address. The README of the repository shows the light and the dark logo of the site, and
GitHub's preview of the repository is that card (uploaded by hand: Settings, Social preview; GitHub has no API
for it). And it makes the icon the editor extension has in a store (the store icon, below). The wildcat does
not read at 16 pixels, and it has no one-colour or vector form: the small mark of the brand, beside a file's
name in an editor, is the letters (the file icon, below). The S-cat further below is no longer shown anywhere;
its files stay here.

## The file icon

An editor shows an icon of 16 pixels beside the name of a file. The icon of `.sg` files is the letters **sg**:
lowercase, as the extension and the name are written, in Outfit, in one colour, teal `#009999`, which reads on
light and on dark grounds alike (choice 2496). It is for file trees and tabs, at 16 to 32 pixels. It is not the
logo: where there is room for a picture (the site, a card, the icon of the extension in a store), the wildcat
is used.

| File | Use |
|---|---|
| `icon/sg-file.svg` | The icon, in teal: the small cut, for 16 to 24 px. The VS Code extension carries a copy, `editors/vscode/icons/sg-file.svg` |
| `icon/sg-file-mono.svg` | The small cut in `currentColor`, for an editor that gives every icon its own tint, as Zed does |
| `icon/sg-file-zed.svg` | The same cut written as Zed writes the file icons of its built-in icon theme (no fill on the root, black on the path), ready for a pull request there; see `editors/zed/README.md` |
| `icon/sg-file-bold.svg`, `-bold-mono.svg` | The bold cut, for 32 px and up, in teal and in `currentColor` |

- Use the small cut up to 24 px and the bold cut from 32 px; both are drawn on a grid of 16 units.
- Do not recolour the teal files, put the icon on a tile, or use it where the logo belongs.

`icon/make.py` writes the four files and the copy from the outlines of Outfit (`src/Outfit.ttf`); how to run it
is at its top. The small cut is weight 600, 12 units wide with about 2 units of margin at the sides, as the
icons of editors have; the bowl of the g is 3 units high, lies on whole pixels and is made 8 % larger than the
font draws it, so that it stays open at 16 px. The bold cut is weight 700, 14 units wide, as the font draws it.

## The store icon

A store of extensions shows one picture for an extension and one for its publisher, on pages that are light or
dark as the reader's theme is. It cannot show one of two files as the site does, so the store icon is the logo
whole on its own ground (choice 2501): the mark with its glow, nothing of it cut, with air round it, on a
square of the ground it is drawn on (`#00040c`, made flat), with round corners (a radius of 56 in the 256
pixels) and nothing outside them. It is the logo as drawn on every ground, since it brings its ground with it.

| File | Use |
|---|---|
| `editors/vscode/icon.png` | The store icon, 256 px: the `icon` of the VS Code extension, shown by a store and by the list of extensions in the editor, and the logo of the publisher `sg-lang` on the Marketplace (uploaded there by hand from this file) |

- It is for the places where a store or a list shows the extension or its publisher, at 128 to 256 px and down
  to about 32 px. It is not the file icon, which stays the letters.
- Where the ground of a page is known, the logo is shown without a ground, as the site shows it; the store icon
  is for where it is not.
- Do not cut it closer, put it on another tile, or square its corners.

`wildcat/make.py` makes it with the pictures of the site: the mark is 468 of 512 pixels wide and stands 4 below
the middle, the corners are cut, and the picture is halved to 256. No larger one is kept: the script makes it
from `wildcat/source.png`. It is a cut of that raster; the wildcat still has no vector form.

## Files

| File | Use |
|---|---|
| `logo/sg-lang-mark.svg`, `-dark.svg` | The mark: a navy S, or a white one for dark backgrounds |
| `logo/sg-lang-mark-band.svg`, `-band-dark.svg` | The mark with a sky band under the S, for large, colourful places (the front page, the social card) |
| `logo/sg-lang-mark-mono.svg`, `-mono-white.svg` | One colour, for print, engraving and embroidery |
| `logo/sg-lang-horizontal.svg`, `-dark.svg`, `-band.svg` | The mark with the name beside it |
| `logo/sg-lang-stacked.svg`, `-dark.svg` | The name under the mark |
| `logo/sg-lang-wordmark.svg`, `-dark.svg` | The name alone |
| `web/favicon.svg`, `favicon.ico`, `favicon-16/32/48.png` | Browser tabs: the white mark on a navy tile, which reads on light and dark tabs |
| `web/icon.svg`, `icon-192.png`, `icon-512.png` | App icons, on the tile |
| `web/apple-touch-icon.png` | iOS home screen, 180 px |
| `web/maskable-512.png` | Android, with room for the round crop |
| `web/site.webmanifest` | The web app manifest |
| `web/hero.svg` | The animated mark of the front page: the S draws itself, the band slides in, the eyes open and blink (CSS only; still when the reader asks for reduced motion) |
| `web/social-card.svg`, `.png` | The preview shown when a link is shared, 1200 x 630 |
| `mascot/pasha-badge.svg`, `pasha-badge-small.svg` | Pasha's badge, the mascot: Pasha's face in a cobalt circle with a nazar bead; the small cut is for 16 to 48 px |
| `pasha.png` | The picture of Pasha |


## Colours

| Name | HEX | Where |
|---|---|---|
| Navy | `#021A50` | The S, the name on light backgrounds, the tile; the theme colour |
| Sky | `#00A4FE` | The band under the S |
| Blue eye | `#00CEFE` | The eye on the left (as you look at it) |
| Amber eye | `#FEA602` | The eye on the right |
| White | `#FFFFFF` | The S and the name on dark backgrounds |
| Teal | `#009999` | The file icon. The hue of the ring of the wildcat (180 to 186 in `wildcat/source.png`), as dark as a light ground needs: 3.3 to 1 on `#f8f8f8`, 5.1 to 1 on `#181818` |

The rows above the teal are the S-cat's. Pasha's badge has its own colours (cobalt `#0028A6`, navy `#011E65`, pink `#FD6E7A`, sky `#43D6FD`); they are
in `src/badge.py`.

## Use

- Keep clear space around the mark of at least the height of an ear on every side.
- Use the navy mark on light backgrounds and the `-dark` files on dark ones.
- Below 32 px, use the mark without the name, on the tile where the background is not known.
- Do not recolour, stretch, rotate or outline the logo, swap the colours of the eyes, or set the name in
  another font.

## How it is made

Both drawings began as raster images (`src/logo-source.png`, `src/badge-source.png`). `src/build.py` redraws
them as vector art and exports every file above:

- **The S-cat** (`src/logo.py`): the stroke is thinned to its centre line with its width at every point; the
  line and the widths are smoothed, the head is made a mirror image about its axis, and the stroke is drawn
  again and traced. The band is taken from the source and smoothed; in the main mark it joins the stroke
  into one S.
- **The badge** (`src/badge.py`): each pixel is given one of the badge's colours, a few faults of the raster
  are fixed, what is round is made exactly round, and each colour is traced.

The steps and the versions of the tools it needs are at the top of `src/build.py`.

## License

The logo, the badge, the file icon and the picture of Pasha are under the license of the project (MIT OR
Apache-2.0). The letters of the name and of the file icon are outlines of
[Outfit](https://github.com/Outfitio/Outfit-Fonts). The font in `src/` is under the SIL Open Font License 1.1
(`src/OFL-Outfit.txt`).
