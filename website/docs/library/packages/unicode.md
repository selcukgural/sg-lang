---
title: Normal forms of Unicode
description: Unicode.normalize and Unicode.isNormalized, a text in NFC, NFD, NFKC or NFKD.
sidebar_position: 21
---

# Normal forms of Unicode

What a reader takes for one text can be written in more than one way: `é` as one character, or as `e` and
U+0301 COMBINING ACUTE ACCENT. The two are not equal as they are written; in a normal form of Unicode
(UAX #15) they are one text. The forms are written in SG in the official package `unicode`: a program takes it
with `require unicode sg-lang.org/unicode 0.1.0` in its `sg.project` and `use unicode` (see
[Official packages](./index.md)).

| Signature | What it gives |
|---|---|
| `string Unicode.normalize(read string text, NormalizationForm form)` | A new text in that form |
| `bool Unicode.isNormalized(read string text, NormalizationForm form)` | Whether the text is in that form already |

`NormalizationForm` has four variants. `C` (NFC) composes a character and its marks into one character where
Unicode has one: what the web and most files write. `D` (NFD) decomposes each character into its base and its
marks, the marks in a fixed order. `KC` and `KD` also make one of what differs only in how it is shown (`ﬁ`
and `fi`, `²` and `2`, a full-width `Ａ` and `A`): they are for comparing and searching, not for keeping a
text, since what they drop is gone. A text already in the form is copied as it is, after a look at each
character, and ASCII is in every form. A long run of marks is put in order in a time that grows as
`n log n`, never `n²`, so a text made to be slow is not.

```sg
use unicode

void main() {
    var composed = "é"
    var decomposed = "e\u{301}"
    print(composed == decomposed)
    print(Unicode.normalize(read decomposed, NormalizationForm.C) == composed)
    print(Unicode.normalize(read composed, NormalizationForm.D).length())
    print(Unicode.normalize("ﬁ²", NormalizationForm.KC))
    print(Unicode.isNormalized(read decomposed, NormalizationForm.C))
}
```

It prints:

```text
false
true
3
fi2
false
```

The tables are those of Unicode 17.0, the version of the language's own (`char.isLetter`, `c.category()`), and
are made from the Unicode Character Database by `interpreter/tools/unicode_tables.py`, which checks every code
point against Python's normalization. The package passes every line of Unicode's `NormalizationTest.txt` and
leaves each other code point as it is.

Each line of 100 MB of text in many writings goes into NFC and through `isNormalized` faster than Rust's ICU4X
(0.830 s against 0.935, 0.338 against 0.426), and into NFD in 1.08 times its time (0.715 s against 0.664), on an
Apple M3 Max ([the tables](../../benchmarks/library.md#unicode)). Run by the interpreter, `sg program.sg`, the
forms are written in SG like the rest of the program, and take far longer than compiled.
