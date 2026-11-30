"""Writes the icon of `.sg` files: the letters sg in Outfit's lowercase (`brand/src/Outfit.ttf`), as in the name.

The letters are the font's own outlines, scaled as one and put on a grid of 16 units (one unit is one pixel at
16 px), every point rounded to a hundredth of a unit. There are two cuts:

- the small cut, for 16 to 24 px (file trees, tabs): weight 600, 12 units wide with about 2 units of margin
  at the sides, as the icons of editors have. It is made for the pixels: the scale gives the bowl of the g a
  height of 3 units, the bowl is put with its left and upper edge on whole pixels, and it is made 8 % larger
  about its middle than the font draws it, so that at 16 px the bowl is open and not a grey spot.
- the bold cut, for 32 px and up: weight 700, 14 units wide, the outlines as the font draws them.

It writes, beside this file,

- `sg-file.svg`, `sg-file-bold.svg`: in the teal of the brand, one colour for light and for dark grounds;
- `sg-file-mono.svg`, `sg-file-bold-mono.svg`: in `currentColor`, for an editor that tints its icons itself;
- `sg-file-zed.svg`: the small cut written as Zed writes the file icons of its own icon theme
  (`assets/icons/file_icons` there): no fill on the root, a black fill on the path, which the theme tints;

and `editors/vscode/icons/sg-file.svg`, the copy of the first that the VS Code extension carries. Run from the
repository root:

    uv venv /tmp/sg-icon && uv pip install --python /tmp/sg-icon/bin/python fonttools==4.68.0
    /tmp/sg-icon/bin/python brand/icon/make.py
"""
import os

from fontTools.pens.recordingPen import RecordingPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

HERE = os.path.dirname(os.path.abspath(__file__))
FONT = os.path.join(HERE, "..", "src", "Outfit.ttf")
EXTENSION = os.path.join(HERE, "..", "..", "editors", "vscode", "icons")

TEAL = "#009999"  # the hue of the ring of the wildcat, dark enough for a light ground (see ../README.md)


def contours(font, letter):
    """The contours of a letter, each a list of pen steps in the units of the font."""
    pen = RecordingPen()
    font.getGlyphSet()[font.getBestCmap()[ord(letter)]].draw(pen)
    found, contour = [], []
    for step, points in pen.value:
        if step == "moveTo" and contour:
            found.append(contour)
            contour = []
        contour.append((step, points))
    return found + [contour]


def box(steps):
    xs = [x for _, points in steps for x, _ in points]
    ys = [y for _, points in steps for _, y in points]
    return min(xs), min(ys), max(xs), max(ys)


def number(value):
    text = f"{value:.2f}".rstrip("0").rstrip(".")
    if text.startswith("0."):
        text = text[1:]
    elif text.startswith("-0."):
        text = "-" + text[2:]
    return "0" if text in ("", "-0", "-") else text


def steps_of(values):
    """Numbers of a relative step, with a space only where a sign does not part them."""
    text = ""
    for value in values:
        word = number(value)
        text += word if (word.startswith("-") or not text) else " " + word
    return text


def path(found, place):
    """Path data of contours. Each point is put on the grid by `place` and rounded there; the steps are then
    taken between the rounded points, so that nothing drifts."""
    out = []
    for contour in found:
        at = (0, 0)
        for step, points in contour:
            points = [tuple(round(v, 2) for v in place(p)) for p in points]
            if step == "moveTo":
                out.append("M" + " ".join(number(v) for v in points[0]))
                at = points[0]
            elif step == "lineTo":
                out.append("l" + steps_of((points[0][0] - at[0], points[0][1] - at[1])))
                at = points[0]
            elif step == "qCurveTo":
                # a spline of TrueType: between two control points lies a point of the curve, halfway
                controls, end = points[:-1], points[-1]
                for i, c in enumerate(controls):
                    to = end if i == len(controls) - 1 else (
                        round((c[0] + controls[i + 1][0]) / 2, 2), round((c[1] + controls[i + 1][1]) / 2, 2))
                    out.append("q" + steps_of((c[0] - at[0], c[1] - at[1], to[0] - at[0], to[1] - at[1])))
                    at = to
            elif step == "closePath":
                out.append("Z")
    return "".join(out)


def letters(weight, scale, gap, bowl_at=None, bowl_open=1.0, width=None, base=None):
    """The path data of s and g, `gap` units of the font apart.

    With `bowl_at`, the bowl of the g (the inner contour, its third) has its left and upper edge there and is
    made `bowl_open` times as large about its middle; the rest follows. Without, the pair is `width` wide,
    centred on x = 8, and stands on `base`.
    """
    font = instantiateVariableFont(TTFont(FONT), {"wght": weight})
    s, g = contours(font, "s"), contours(font, "g")
    s_left, s_right = min(box(c)[0] for c in s), max(box(c)[2] for c in s)
    g_left, g_right = min(box(c)[0] for c in g), max(box(c)[2] for c in g)
    bowl = box(g[2])
    if bowl_at is None:
        scale = width / ((s_right - s_left) + gap + (g_right - g_left))
        g_x = 8 - width / 2 + ((s_right - s_left) + gap - g_left) * scale
    else:
        g_x = bowl_at[0] - bowl[0] * scale
        base = bowl_at[1] + bowl[3] * scale
    s_x = g_x + (g_left - gap - s_right) * scale
    middle = ((bowl[0] + bowl[2]) / 2, (bowl[1] + bowl[3]) / 2)

    def at(x):
        return lambda p: (x + p[0] * scale, base - p[1] * scale)

    def opened(p):
        return at(g_x)((middle[0] + (p[0] - middle[0]) * bowl_open, middle[1] + (p[1] - middle[1]) * bowl_open))

    return path(s, at(s_x)) + path(g[:2], at(g_x)) + path(g[2:], opened)


# The bowl of the g is 242 units of the font high: this scale makes it 3 units of the grid.
SMALL = letters(600, 3 / 242, gap=65, bowl_at=(9, 6), bowl_open=1.08)
BOLD = letters(700, None, gap=40, width=14, base=10.5)


def svg(data, fill):
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><title>SG</title>'
            f'<path fill="{fill}" d="{data}"/></svg>\n')


def zed_svg(data):
    return ('<svg width="16" height="16" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg">\n'
            f'<path d="{data}" fill="black"/>\n</svg>\n')


if __name__ == "__main__":
    os.makedirs(EXTENSION, exist_ok=True)
    for name, text in (
        (os.path.join(HERE, "sg-file.svg"), svg(SMALL, TEAL)),
        (os.path.join(HERE, "sg-file-mono.svg"), svg(SMALL, "currentColor")),
        (os.path.join(HERE, "sg-file-bold.svg"), svg(BOLD, TEAL)),
        (os.path.join(HERE, "sg-file-bold-mono.svg"), svg(BOLD, "currentColor")),
        (os.path.join(HERE, "sg-file-zed.svg"), zed_svg(SMALL)),
        (os.path.join(EXTENSION, "sg-file.svg"), svg(SMALL, TEAL)),
    ):
        with open(name, "w") as out:
            out.write(text)
        print(os.path.relpath(name, os.path.join(HERE, "..", "..")), len(text), "bytes")
