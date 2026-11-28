---
title: Regular expressions
description: Regex, Match and Captures, patterns matched in a time that grows with the text and no more, in the official package regex.
sidebar_position: 15
---

# Regular expressions

`Regex` finds patterns in text. It means what RE2, Go's `regexp` and Rust's `regex` mean: the time a match
takes grows with the length of the text and no more, so no pattern, and no text, can make a search take for
ever. That leaves out back references (`\1`) and look-around (`(?=...)`), which would need it. It is written
in SG in the official package `regex`: a program takes it with `require regex sg-lang.org/regex 0.1.0` in its `sg.project` and `use regex` (see [Official packages](./index.md)).

```sg
use regex

static Regex Date = Regex.of("""(?<year>\d{4})-(?<month>\d\d)-(?<day>\d\d)""")

void main() {
    var text = "from 2026-11-20 to 2027-01-05"
    for m in Date.findAll(read text) {
        print(m.of(read text))
    }
    print(Date.replaceAll(read text, "$day.$month.$year"))
}
```

It prints:

```text
2026-11-20
2027-01-05
from 20.11.2026 to 05.01.2027
```

## A pattern of the program, and one made when it runs

`Regex.of` takes a pattern the program knows to be right, most often one written in it, and gives a `Regex`:
a pattern that is not a regular expression is a panic when it runs (a package does not run while the program is
compiled, choice 2270), so a program's own patterns are found wrong by its first test. Raw text,
`"""..."""`, keeps the backslashes from doubling. Kept in a `static`, the pattern is compiled the first time
the static is read, once, and any task may use it; tasks that share one take turns while it searches, and a
task that should not wait keeps one of its own.

```sg panic
use regex

static Regex Numbers = Regex.of("""(\d+""")

void main() {
    print(Numbers.isMatch("12"))
}
```

```text
panic: invalid pattern (\d+: column 1: missing closing )
```

A pattern made when the program runs, from its input or its command line, goes to `Regex.compile`, which
gives a `Result<Regex, RegexError>`. The error says where the pattern stops being one.

```sg
use regex

void main() {
    var patterns = List<string> { """\w+@\w+\.com""", "a{2,1}", "(?=x)" }
    for pattern in patterns {
        match Regex.compile(read pattern) {
            Ok(re) => print($"{re}: {re.isMatch("mail ada@example.com")}")
            Error(e) => print($"{pattern}: {e}")
        }
    }
}
```

It prints:

```text
\w+@\w+\.com: true
a{2,1}: column 2: invalid repeat count: at most 1000, and the second not below the first
(?=x): column 1: look-around is not supported: a match never looks ahead or behind
```

| Signature | What it does |
|---|---|
| `Regex Regex.of(read string pattern)` | The pattern as a `Regex`; one that is not a regular expression is a panic |
| `Result<Regex, RegexError> Regex.compile(read string pattern)` | A pattern made when the program runs |
| `bool isMatch(read this, read string text)` | Whether the pattern matches anywhere in `text` |
| `Match? find(read this, read string text)` | The first match; `null` when there is none |
| `List<Match> findAll(read this, read string text)` | Every match, one after another, none overlapping |
| `Captures? captures(read this, read string text)` | Where each group of the first match matched |
| `bool isMatchBytes(read this, read byte[] text)`, `findBytes`, `findAllBytes`, `capturesBytes` | The same in bytes that may not be UTF-8 ([below](#bytes)) |
| `string replaceAll(read this, read string text, read string replacement)` | `text` with each match replaced |
| `List<string> split(read this, read string text)` | The parts of `text` between the matches |
| `nint groupCount(read this)` | How many groups the pattern has |
| `read string pattern(read this)` | The pattern as it was written; `$"{re}"` writes it too |

## Matches and groups

A `Match` is where a match is: `start` and `end`, in bytes of the text. `m.of(text)` gives the text that
matched, and `m.length()` its bytes. `captures` gives a `Captures`: `get(0)` is the whole match, `get(1)` the
first group, `named("year")` the group of that name, each a `Match?` that is `null` for a group that took no
part in the match.

```sg
use regex

void main() {
    var pair = Regex.of("""(?<key>\w+)\s*=\s*(?<value>\w+)?""")
    var line = "retries = 3"
    var caps = pair.captures(read line) ?? panic("no match")
    print(caps.get(0)?.length() ?? 0)
    print(caps.named("key")?.of(read line) ?? "-")
    print(caps.named("value")?.of(read line) ?? "-")
    var empty = pair.captures("retries =") ?? panic("no match")
    print(empty.named("value") is null)
}
```

It prints:

```text
11
retries
3
true
```

Of the matches that start at the leftmost place, the one the pattern prefers is taken, as in Perl, Go and
Rust: `a|ab` takes `a`, `a+` as many as there are, `a+?` one.

## Replacing and splitting

In the replacement, `$1` or `${1}` is what group 1 matched, `$name` or `${name}` the group of that name, and
`$$` a `$`. A name after `$` is digits or a name, not both: `$1x` is group 1 and an `x`. A group the pattern
does not have is a panic that names it; a group that took no part writes nothing.

```sg
use regex

void main() {
    var swap = Regex.of("""(\w+)=(\w+)""")
    print(swap.replaceAll("a=1, b=2", "$2=$1"))
    print(swap.replaceAll("a=1", "${2}x$1"))
    print(Regex.of("""\d+""").replaceAll("costs 5", "$$$0"))
    print(Regex.of("""\s*,\s*""").split("a , b,c ,d"))
}
```

It prints:

```text
1=a, 2=b
1xa
costs $5
["a", "b", "c", "d"]
```

## Bytes

A file, a pipe or a connection may give bytes that are not UTF-8: a log with a line cut short, a name in
an old encoding. `isMatchBytes`, `findBytes`, `findAllBytes` and `capturesBytes` search a `read byte[]`,
such as a line `readLineBytes` reads, and give places in bytes. A byte that starts no character of UTF-8
is read alone and matches nothing in the pattern, not `.` and not `[^a]`; a word boundary takes it for no
letter; an empty match is never inside a character. A text that is UTF-8 gives what the methods of
`string` give. Rust's `regex::bytes` and PCRE2's `MATCH_INVALID_UTF` work the same way.

```sg
use regex
use encoding

void main() {
    var line = Hex.decode("6b65793dff2076616c75653d3432") ?? panic("hex")
    var pair = Regex.of("""(\w+)=(\S+)""")
    for m in pair.findAllBytes(read line) {
        print($"{m}: {Hex.encode(line[m.start..m.end])}")
    }
    print(Regex.of("key=.").isMatchBytes(read line))
}
```

It prints:

```text
6..14: 76616c75653d3432
false
```

`key=` is followed by the byte `ff`, which is no character: `.` does not take it, and `\S+` neither, so the
first pair has no value and the match is `value=42`.

## The syntax

The syntax is Go's.

| Pattern | Matches |
|---|---|
| `.` | Any character but a line break; with `(?s)`, any |
| `[abc]`, `[a-z]`, `[^a-z]` | One character of the class, or not of it |
| `\d`, `\w`, `\s` | A digit, a letter, digit or `_`, a space: ASCII only, as in Go |
| `\D`, `\W`, `\S` | Any character but those |
| `\pL`, `\p{Lu}`, `\p{Nd}`, `\p{Sc}` | A character of a general category of Unicode, by its short name |
| `\PL`, `\p{^L}` | A character of no such category |
| `[[:alpha:]]`, `[[:^digit:]]` | The classes of POSIX, in ASCII |
| `x*`, `x+`, `x?` | None or more, one or more, none or one, as many as can be |
| `x{2}`, `x{2,}`, `x{2,5}` | That many; a count is at most 1000 |
| `x*?`, `x+?`, `x??`, `x{2,5}?` | The same, as few as can be |
| `xy`, `x\|y` | `x` then `y`; `x`, or else `y` |
| `(x)`, `(?<name>x)`, `(?:x)` | A group, a group with a name, a group that keeps nothing |
| `^`, `$` | The start and the end of the text; of a line with `(?m)` |
| `\A`, `\z` | The start and the end of the text, always |
| `\b`, `\B` | Between a letter of `\w` and another character, or not |
| `\x41`, `\x{1F600}`, `\101`, `\n`, `\t`, `\.` | One character, by its code or escaped |
| `\Q...\E` | The text between, as it is; a repetition after it repeats its last character, as in Go |
| `(?i)`, `(?m)`, `(?s)`, `(?U)` | Ignore case; `^` and `$` at lines; `.` takes a line break; swap greedy and lazy |
| `(?x)` | Spaces and `#` comments to the end of a line passed over, outside a class; `\ ` and `\#` are themselves |
| `(?i:x)`, `(?-i)` | A flag only around `x`; a flag taken off |

`(?x)` lets a long pattern be written on lines of its own, as Perl's and PCRE's `x` does. Two places differ
from Rust's `regex`: a class keeps its spaces and its `#` (`[ #]` is a space or a `#`, where Rust passes over
both), as in Perl and PCRE; and spaces in a count, `{ 2 , 3 }`, are read only under `(?x)`, where outside it
`{` that starts no count is a `{` of the text, as in Go.

`(?i)` compares the characters as Unicode's simple case folding does: `k`, `K` and the Kelvin sign `K` are one,
`ß` and `ẞ` are one, and `ı` and `İ` are not `i`, since no language is taken into account.

```sg
use regex

void main() {
    var word = Regex.of("""(?i)\bstra(ss|ß)e\b""")
    print(word.findAll("Straße, STRASSE, strasse, STRAẞE"))
    print(Regex.of("""\p{Lu}\p{Ll}+""").findAll("Çağ ŞEHİR Işık"))
}
```

It prints:

```text
[0..7, 9..16, 18..25, 27..35]
[0..5, 14..20]
```

## How it searches

A pattern is compiled to a program, and the program is run by lazy DFAs, as RE2 and Rust's `regex` run it:
a state of the automaton is made the first time a search needs it and kept in the `Regex` for the next search,
up to about 2 MB for each DFA, counted in the bytes its states and moves hold; past that its states are let
go and made again, and a search that lets them go too often finishes with Pike's machine. One DFA says whether
there is a match (`isMatch`), one finds where the match the pattern prefers ends, and one, running the pattern
backwards from there, where it starts; the groups are found after that, over the match alone, by Pike's
machine, which copies the groups of a thread once for each character it reads, as Rust's does. When the DFAs
let go too often, Pike's machine finds where the match starts and ends first, keeping only those two places,
and the groups are found over the match alone after it. Plain text that every match holds is looked for first, so a text without
it is passed over at the speed of a search for text. Where that text comes after the first piece of the
pattern and nothing before it can read its first character, the search starts from it, as Rust's `regex`
does: what comes before it is read backwards to where a match starts, and the pattern forwards from there.
Where it starts every match, the DFAs go from their first state straight to where it is next. Under `(?i)` the
text is looked for by its two rarest bytes in either case, sixteen places at a time: `grep -c -i error` over
the same log takes 0.042 s, Rust's `regex` 0.063 s and PCRE2 with its JIT 0.047 s.
Over 100 MB of a log, `isMatchBytes` of `[a-z]+[0-9]+@example\.com (PUT|DELETE)` on each line takes 0.98
times what Rust's `regex::bytes` takes and 1.22 times what PCRE2 takes with its JIT; a pattern with a rarer
inner text, such as `in [0-9]{4} ms: .*日本`, takes what PCRE2 takes and less than Rust's.

What a pattern may cost is bounded before it runs: its program has at most 100,000 steps, each repetition
counted with every copy it writes (`x*` writes its `x` once, `x{1000}` a thousand times), so a pattern above
that is `TooLarge`, and groups nest 250 deep at most. The groups of a match take room for each thread of Pike's
machine that is alive, not for every step of the program: a pattern of 4,000 empty groups takes a few
kilobytes. A pattern that keeps many threads alive with many groups, such as `(a?)` written 4,000 times, still
takes their product, about 500 MB, as Go's `regexp` does. Followed by 4,000 `a`s and searched over 4,000 `a`s,
it takes 13.9 s on an Apple M3 Max; Rust's `regex` takes 13.8 s and 2.6 GB at its fastest.

## What it leaves out

`\p` names the general categories and not the scripts (`\p{Greek}`); there
is no leftmost-longest match of POSIX, and no replacement made by a function.
