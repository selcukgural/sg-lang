//! Text from outside as `sg` writes it for a person: a line of a source file under a mistake,
//! the name of a file, a path an error names, the message of a panic. A character a reader
//! does not see, or that drives the terminal or turns the text around it, is written by its
//! code as a text of the language writes it, `\u{1b}`, so that what is read is what the text
//! holds: no part of it clears the screen, names the window, moves back over a line already
//! written or shows the letters in another order. The characters are those `Log` escapes in a
//! line (`UnicodeCategory.hides` of the library).
//!
//! What a program prints is the program's own and goes out as it is; this is for what `sg` and
//! the run time of a program write themselves. Compiled code does the same in C (`sg_hides`
//! and `sg_sink_plain` in `runtime/core.c`), from the same ranges.

use std::borrow::Cow;

/// The characters escaped, as ranges (first, last): the control characters (C0, DEL, C1), the
/// characters of format (the soft hyphen, the marks of direction and of no width, the tags),
/// the separators of lines and paragraphs, and the fillers that show nothing. The same numbers
/// as `UnicodeHiddenRanges` of `std/unicode.sg` and `sg_hidden` of `runtime/core.c`; a test
/// holds them together, with the lists of the two scripts of the debuggers.
pub const HIDDEN: [(u32, u32); 26] = [
    (0x0000, 0x001F),
    (0x007F, 0x009F),
    (0x00AD, 0x00AD),
    (0x034F, 0x034F),
    (0x0600, 0x0605),
    (0x061C, 0x061C),
    (0x06DD, 0x06DD),
    (0x070F, 0x070F),
    (0x0890, 0x0891),
    (0x08E2, 0x08E2),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x200B, 0x200F),
    (0x2028, 0x202E),
    (0x2060, 0x206F),
    (0x3164, 0x3164),
    (0xFEFF, 0xFEFF),
    (0xFFA0, 0xFFA0),
    (0xFFF0, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x1343F),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0000, 0xE0FFF),
];

/// Whether `c` is one of them.
pub fn hides(c: char) -> bool {
    let code = c as u32;
    if code < 0x80 {
        return code < 32 || code == 127;
    }
    HIDDEN.iter().any(|(first, last)| (*first..=*last).contains(&code))
}

/// `c` by its code: `\n`, `\r` and `\t` by their letter, others as `\u{1b}`.
pub fn escape(out: &mut String, c: char) {
    match c {
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        c => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
    }
}

/// A text in double quotes, as it is written inside another value (`print` of a list, a struct,
/// a map) and beside an `assert` that failed: a quote and a backslash behind a backslash, `\0`,
/// and every such character by its code. One rule for both back ends (choice 2650): compiled
/// code writes it the same way (`sg_quoted_to`), where the interpreter once wrote what Rust's
/// tables call not printable.
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\0' => out.push_str("\\0"),
            c if hides(c) => escape(&mut out, c),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A name or a path as one line holds it: every such character by its code, the end of a line
/// too.
pub fn line(text: &str) -> Cow<'_, str> {
    escaped(text, |_| false)
}

/// How far in a line after the first of a message stands: deeper than a note, a place or a
/// hint of `sg`'s own, which stand two in, so that no text put in a message reads as one of
/// them, or as a line that starts where `panic:`, `error:` and the lines of `Log` start.
pub const DEEP: &str = "    ";

/// A message of one line or of several, of the tool or of the program (the text of a panic,
/// the error `main` ends with): every such character by its code, but the ends of its lines
/// and its tabs, which stay; and a line after the first is written `DEEP` in. An empty line
/// stays empty.
pub fn message(text: &str) -> Cow<'_, str> {
    if !text.chars().any(|c| c == '\n' || (hides(c) && c != '\t')) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut after_end = false;
    for c in text.chars() {
        if c == '\n' {
            out.push(c);
            after_end = true;
            continue;
        }
        if after_end {
            out.push_str(DEEP);
            after_end = false;
        }
        match hides(c) && c != '\t' {
            true => escape(&mut out, c),
            false => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// A line of a source file as it is shown under a mistake: a tab as one space, so that the
/// marker stands under what it marks, every other such character by its code.
pub fn source(text: &str) -> Cow<'_, str> {
    if !text.chars().any(hides) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '\t' => out.push(' '),
            c if hides(c) => escape(&mut out, c),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

fn escaped(text: &str, stays: impl Fn(char) -> bool) -> Cow<'_, str> {
    let first = text.char_indices().find(|(_, c)| hides(*c) && !stays(*c));
    let Some((at, _)) = first else { return Cow::Borrowed(text) };
    let mut out = String::with_capacity(text.len() + 8);
    out.push_str(&text[..at]);
    for c in text[at..].chars() {
        match hides(c) && !stays(c) {
            true => escape(&mut out, c),
            false => out.push(c),
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_drives_a_terminal_is_written_by_its_code() {
        // The title of the window, a colour, the screen cleared, the start of the line again.
        assert_eq!(line("a\u{1b}]0;T\u{7}\u{1b}[2J\rb"), "a\\u{1b}]0;T\\u{7}\\u{1b}[2J\\rb");
        // C1 (one character that starts a sequence), DEL, and a line of its own.
        assert_eq!(line("x\u{9b}31m\u{7f}\ny\tz"), "x\\u{9b}31m\\u{7f}\\ny\\tz");
        // The marks of direction, what has no width, a tag past U+FFFF.
        assert_eq!(line("a\u{202e}b\u{200b}c\u{feff}d\u{e0041}"), "a\\u{202e}b\\u{200b}c\\u{feff}d\\u{e0041}");
        // A message keeps its lines and its tabs, and nothing else of them; a line after the
        // first stands in, so none of them starts where a line of `sg` starts.
        assert_eq!(message("one\n\ttwo\r\u{1b}[1m"), "one\n    \ttwo\\r\\u{1b}[1m");
        assert_eq!(message("user ada\n  --> /etc/passwd:1:1\nerror: no\n\npanic: no\n"), "user ada\n      --> /etc/passwd:1:1\n    error: no\n\n    panic: no\n");
        assert_eq!(message("\nfirst"), "\n    first");
        // Written once more, a message of one line is what it was.
        assert_eq!(message(&message("a\u{1b}b\tc")), "a\\u{1b}b\tc");
        // A line of a source file: a tab is one space.
        assert_eq!(source("\tx = \"\u{1b}[2J\"\r"), " x = \"\\u{1b}[2J\"\\r");
        // A text in quotes, and what is written of it is itself plain.
        assert_eq!(quoted("a\"b\\c\0\n\u{1b}\u{9b}ç"), "\"a\\\"b\\\\c\\0\\n\\u{1b}\\u{9b}ç\"");
        assert_eq!(message(&quoted("\u{202e}\t\r\n")), quoted("\u{202e}\t\r\n"));
    }

    #[test]
    fn what_is_seen_stays_as_it_is() {
        for text in ["", "plain", "değer = 'ç'", "😀 👩\u{200d}👩", "a\u{fe0f}b", "C:\\Users\\x\\main.sg", "日本語", "e\u{301}"] {
            // The joiner of an emoji is of those not seen, and written by its code; the rest
            // is borrowed as it is.
            let kept = !text.contains('\u{200d}');
            assert_eq!(matches!(line(text), Cow::Borrowed(_)), kept, "{text:?}");
            assert_eq!(matches!(message(text), Cow::Borrowed(_)), kept, "{text:?}");
            assert_eq!(matches!(source(text), Cow::Borrowed(_)), kept, "{text:?}");
        }
        // Every character: escaped when it hides, itself when not, and what is written holds
        // none that hides.
        for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
            let text = c.to_string();
            let shown = line(&text);
            assert_eq!(shown == text, !hides(c), "{:x}", c as u32);
            assert!(!shown.chars().any(hides), "{:x}", c as u32);
        }
    }

    /// The numbers written in hex after `name` in `text`, up to `end`.
    fn numbers_after(text: &str, name: &str, end: &str) -> Vec<u32> {
        let from = text.find(name).unwrap_or_else(|| panic!("{name} is not there"));
        let list = &text[from + name.len()..];
        let list = &list[..list.find(end).expect("the end of the list")];
        let number = |word: &str| u32::from_str_radix(word.trim_matches(|c: char| !c.is_ascii_hexdigit()), 16).expect("a number in hex");
        list.split("0x").skip(1).map(number).collect()
    }

    /// The library's ranges, the run time's, those of the two scripts of the debuggers and
    /// these are the same numbers.
    #[test]
    fn the_lists_are_one() {
        let ours: Vec<u32> = HIDDEN.iter().flat_map(|(first, last)| [*first, *last]).collect();
        assert_eq!(numbers_after(include_str!("std/unicode.sg"), "UnicodeHiddenRanges =", "}"), ours);
        assert_eq!(numbers_after(include_str!("runtime/core.c"), "sg_hidden[] =", "}"), ours);
        assert_eq!(numbers_after(include_str!("debug/sg_gdb.py"), "_HIDDEN =", "\n)"), ours);
        assert_eq!(numbers_after(include_str!("debug/sg_lldb.py"), "_HIDDEN =", "\n)"), ours);
        // The run time passes over a character whole by its first byte where none of these
        // lies under that byte (`sg_sink_plain`): U+00C0 to U+033F and U+0380 to U+05FF (first
        // bytes C3 to CC and CE to D7), U+4000 to U+CFFF and U+E000 to U+EFFF (E4 to EC, EE),
        // U+1F000 to U+1FFFF (F0 9F).
        for passed in [0xC0..=0x33Fu32, 0x380..=0x5FF, 0x4000..=0xCFFF, 0xE000..=0xEFFF, 0x1F000..=0x1FFFF] {
            assert!(HIDDEN.iter().all(|(first, last)| last < passed.start() || first > passed.end()), "{passed:x?}");
        }
        for (lead, range) in [(0xC3u8..=0xCC, 0xC0..=0x33Fu32), (0xCE..=0xD7, 0x380..=0x5FF), (0xE4..=0xEC, 0x4000..=0xCFFF), (0xEE..=0xEE, 0xE000..=0xEFFF)] {
            let mut bytes = [0u8; 4];
            let firsts: Vec<u8> = range.clone().filter_map(char::from_u32).map(|c| c.encode_utf8(&mut bytes).as_bytes()[0]).collect();
            assert!(firsts.iter().all(|first| lead.contains(first)) && lead.clone().all(|first| firsts.contains(&first)), "{lead:x?}");
        }
        assert!((0x1F000..=0x1FFFFu32).filter_map(char::from_u32).all(|c| c.to_string().as_bytes()[..2] == [0xF0, 0x9F]));
        // Under E3 (U+3000 to U+3FFF) lies one, U+3164, which the run time looks for by its bytes.
        assert_eq!((0x3000..=0x3FFFu32).filter_map(char::from_u32).filter(|c| hides(*c)).collect::<String>(), "\u{3164}");
        assert_eq!("\u{3164}".as_bytes(), [0xE3, 0x85, 0xA4]);
        assert!((0x3000..=0x3FFFu32).filter_map(char::from_u32).all(|c| c.to_string().as_bytes()[0] == 0xE3));
        // In order and apart, as the search of each takes them to be.
        assert!(HIDDEN.windows(2).all(|pair| pair[0].1 < pair[1].0) && HIDDEN.iter().all(|(first, last)| first <= last));
    }
}
