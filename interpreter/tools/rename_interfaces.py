#!/usr/bin/env python3
"""Give the interfaces of the language their names with `I` (the direction "Interfaces of your own").

Copyable -> ICopyable, Clonable -> IClonable, ... in every file git tracks, as whole words only, so `IoError`,
`IDisposable` (C#'s, named in prose) and `is_copyable` are left as they are. Run from anywhere in the repository;
it can run again on a newer base, since a name already given its `I` is no longer a whole word of the old name.

    python3 -I interpreter/tools/rename_interfaces.py          # change the files
    python3 -I interpreter/tools/rename_interfaces.py --check  # only count what would change
"""
import re
import subprocess
import sys

NAMES = ["Copyable", "Clonable", "Formattable", "Equatable", "Hashable", "Comparable", "Disposable", "Closable",
         "Sendable"]
WORD = re.compile(r"(?<![A-Za-z0-9_])(" + "|".join(NAMES) + r")(?![A-Za-z0-9_])")
# Files that are not text, or that only record the past as it was written.
SKIP_SUFFIXES = (".png", ".webp", ".jpg", ".ico", ".gif", ".woff", ".woff2", ".ttf", ".otf", ".zip", ".gz", ".bin",
                 ".lock")
SKIP_PREFIXES = ("design/decisions/",)  # the records of each day keep the names of their day
# This script names the old names, and the page of the direction shows them on purpose.
SKIP_FILES = ("interpreter/tools/rename_interfaces.py", "design/directions/interfaces.md")


def main() -> int:
    check = "--check" in sys.argv
    root = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True,
                          check=True).stdout.strip()
    files = subprocess.run(["git", "ls-files", "-z"], cwd=root, capture_output=True, text=True,
                           check=True).stdout.split("\0")
    changed_files = 0
    changed_words = 0
    for name in files:
        if not name or name.endswith(SKIP_SUFFIXES) or name.startswith(SKIP_PREFIXES) or name in SKIP_FILES:
            continue
        path = f"{root}/{name}"
        try:
            with open(path, encoding="utf-8", newline="") as f:
                text = f.read()
        except (UnicodeDecodeError, FileNotFoundError, IsADirectoryError):
            continue
        new, count = WORD.subn(lambda m: "I" + m.group(1), text)
        if count:
            changed_files += 1
            changed_words += count
            if not check:
                with open(path, "w", encoding="utf-8", newline="") as f:
                    f.write(new)
    print(f"{'would change' if check else 'changed'} {changed_words} names in {changed_files} files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
