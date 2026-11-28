# compression

The official package `sg-lang.org/compression` (see [the official packages](../README.md)). DEFLATE (RFC 1951), zlib (RFC 1950) and gzip (RFC 1952), both ways, at once or as a stream, with zlib's bytes at every level and a limit on what is opened; and zip archives, read and written over the same DEFLATE, checked for Zip Slip and bombs before anything is read. Zip archives are in this package, not in one of their own, because they drive the inflater and the deflater from inside (choice 2282).

Types: `Deflate`, `Zlib`, `Gzip`, `Compressor`, `Decompressor`, `CompressError`, `ZipReader`, `ZipWriter`, `ZipEntry`, `ZipMethod`, `ZipError`. Every method, with programs that run: [Compression](https://sg-lang.org/library/packages/compression) and [Zip archives](https://sg-lang.org/library/packages/zip) on the site.

## Taking it

```text
require compression sg-lang.org/compression 0.1.0
```

and `use compression` at the top of each file that names its types. Until the preview the package is taken from this
folder with a `local` line beside it, the path from the program's `sg.project`:

```text
local compression ../sg-lang/packages/compression
```

The package writes no `unsafe`, so the `require` line needs none. It uses the package `unicode` (a name in a
zip archive is compared in its normal form, choice 2291): taken from `sg.lock`, `unicode` comes with it; taken
from a folder, the program names it beside it:

```text
require unicode sg-lang.org/unicode 0.1.0
local unicode ../sg-lang/packages/unicode
```

## What is here

- `compression.sg` and `zip.sg`, one module: the package, with its `sg.project` (`package sg-lang.org/compression`).
- `tests/`: programs of one file, each with the `.out` file of what it prints, beside an `sg.project` that takes
  the package from `..`. `cargo test` in `interpreter/` runs each interpreted and compiled, under the
  sanitizers; `sg <name>.sg` here runs one, and `UPDATE_GOLDEN=1 cargo test --release --test golden` writes the
  `.out` files again.
- `tests/zip-suite`: Go's `archive/zip/testdata`, archives made wrong on purpose by `make.py`, and archives of Python and Info-ZIP (`a_zip_suite` in `interpreter/tests/cli.rs`).

A level outside 0 to 9 is a panic when the program runs, one written in the program as well (choice 2271).

## How it was decided and built

Each row is a decision with its reason, in the order it was made, moved here from `design/rules/library.md`
when the package left `std`; the choices are in [the records by day](../../design/decisions/README.md).

| Topic | Decision | Reason |
|---|---|---|
| <a id="compression"></a>Compression | *Decided on 20 November 2026 (choices 1465, 1466, 1482-1489).* `Deflate`, `Zlib` and `Gzip` come with the language, written in SG: `compress(read data, level)` gives a `List<byte>`, `decompress(read data, limit)` a `Result<List<byte>, CompressError>`; `writer(StreamWriter, level)` a `Compressor` and `reader(StreamReader, limit)` a `Decompressor` with the calls of a `StreamReader`. The bytes are zlib's at every level, 0 to 9 (a level written in the program outside them is a compile error). Opening always takes a limit, `TooLarge` past it, so a bomb is refused by the signature; strict: bytes after the end are `TrailingData`, checksums and lengths are checked; members of gzip one after the other open as one. `Adler32` comes into `std` beside `Crc32` | Go keeps `compress/*` in its library, Rust leaves `flate2` to a crate; both leave the bound of what is opened to the program. The same bytes as zlib let a test compare bytes and make SG's files the files every other tool makes |
| <a id="compression-as-built"></a>Compression, as built | `std/compression.sg`: zlib 1.3.1's `deflate.c` and `trees.c` written again in SG, with zlib's licence, and an inflate of tables (9 bits for a literal or a length, 6 for a distance, tables below them). Compared with zlib on 390 cases and 176 streams cut in pieces, all the same bytes, and on 23,000 streams changed at random, which both open into the same bytes or both refuse. Compressing takes about zlib's time, opening 2.6 times it ("Slower than C"; 0.95 and 1.74 times since the hundred-and-fiftieth slice). A folder is a module only when its name is spelled as the program writes it (1500). The hundred-and-thirty-first slice (1490-1500) Since the hundred-and-forty-second slice (20 November, choice 1594, from the second scan of the library): `readLine` and `readText` open more of the stream when a line or a character is cut by what is ready (they looped for ever); a limit of `long.MaxValue` no longer overflows; a symbol of codes is begun only with 48 bits held while more input is to come, so a valid stream whose long codes meet the end of the reader's block is no longer `Truncated` (a test made by a generator that follows the inflater's bits). Since the hundred-and-fiftieth slice (21 November, choices 1646, 1647, 1649, 1651, from measuring `std` against Rust and Zig): the search for a match compares eight bytes at a time; a match at a distance of 8 or more is copied eight bytes at a time, the output keeping 266 bytes of room; a call that compresses all at once makes its window, chains and symbols the size of its input, the sizes zlib counts with kept, so the bytes are zlib's at every level still and 99,640 records of about 370 bytes compress and open in the time of `flate2`; tables are made by `List<T>.repeat`. The CRC-32 of the processor waits for the hundred-and-fifty-first slice. | |
| <a id="zip-archives"></a>Zip archives | *Decided on 20 November 2026 (choices 1467, 1490, 1491, 1501-1512).* `ZipReader.open(path)` reads the central directory and checks it before anything is given: a name that could lead out of a folder on any system (`..`, a root, `\`, `:`, NUL, a device name of Windows, empty) is `InsecurePath`, two entries of one name `DuplicateName`, data that lie over each other `Overlap`, more entries than the directory holds `Corrupt`; the archive is refused, not the entry. `entries()`, then `readBytes(read entry, limit)` or `copyTo(read entry, ref writer, limit)`, with `TooLarge`, `SizeMismatch` and `ChecksumMismatch`. `ZipWriter.create(target)` with `add`, `addFrom` and `addDirectory`, each taking the time of the entry, and `close`; zip64 where needed; the writer refuses what a reader refuses. No call unpacks a whole archive to the disk | Go's `archive/zip` reads and writes the same archives but leaves an overlapping bomb, a name of a device and a file named as a folder to the program, and its writer looks at no name; Rust leaves zip to a crate. A name checked where the archive is opened refuses Zip Slip before a program can write the entry |
| <a id="zip-archives-as-built"></a>Zip archives, as built | `std/zip.sg`, over the DEFLATE of `std/compression.sg`: one inflater for all the entries of a reader and one compressor for a writer, restarted as zlib's `deflateReset` restarts it, so each entry has the bytes of `Deflate.compress(data, 6)`. Go's `archive/zip/testdata` reads as Go reads it but for a file named as a folder (1523), a time of DOS that makes no day (1515) and `NotZip`; Fifield's overlapping bomb is refused when it is opened. After a short entry only the places of the hash it filled are emptied (1524), the same bytes. 70,000 small entries are read in a third of Go's time and written in 96 ms against Go's 42 ms and zlib's own 125 ms: zlib builds the trees of Huffman for every block, which its bytes need. The hundred-and-thirty-second slice (1513-1524) Since the hundred-and-forty-second slice (20 November, choice 1594, from the second scan of the library): names are refused by `Path.joinInside`'s rule part by part (`./x`, `a//b`, `x.txt.`, `CONIN$`, C1), the message says "or name another file on another system"; two names that differ only in case are `DuplicateName`; names in two Unicode forms were not compared then (no normalization in `std`), and are since the hundred-and-forty-seventh slice (1615: NFD, folded, NFD again); an NTFS time outside 1684-2255 and a zip64 locator past 2^63 are no longer panics. Since the hundred-and-fiftieth slice (21 November, choices 1650, 1652): `entries()` lends the reader's own list (`read List<ZipEntry>`), and an entry kept while the reader reads is copied with `entry.clone()`; the central directory is read 64 KB at a time; the lists of entries take their room at once from the count the directory gives (checked to be at most one for 46 bytes); the bytes of a name are kept apart only when it is code page 437; two names of one key are found through a hash of the key that is compared by the keys themselves when two hashes agree. A reader of 100,000 entries holds about 20 MB, where it held 50. | |

## Licence

MIT or Apache 2.0, as the repository.
