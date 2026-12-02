//! Places in a text as an editor names them, and as `sg` does. The compiler counts bytes from
//! the start of a text; the Language Server Protocol counts lines, and in a line the UTF-16
//! code units before a place (choice 2486: no other count is offered). Nothing but this file
//! turns one into the other.
//!
//! A line ends at `\n`. A `\r` before it belongs to the end of the line, not to the line: no
//! column lies between the two.

use crate::diag::Span;

/// Where each line of a text starts, found once for a text that is asked about many times.
pub struct Lines {
    /// The byte each line starts at; the first is 0. A text that ends in `\n` has a last line
    /// that is empty, as an editor shows it.
    starts: Vec<usize>,
}

impl Lines {
    pub fn of(text: &str) -> Lines {
        Lines { starts: std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect() }
    }

    /// The line a byte of a text of `len` bytes is in, counted from 0, with the byte the line
    /// starts at and the byte of its `\n` (or the end of the text).
    pub fn line_at(&self, len: usize, offset: usize) -> (usize, usize, usize) {
        let line = self.starts.partition_point(|start| *start <= offset) - 1;
        (line, self.starts[line], self.starts.get(line + 1).map_or(len, |next| next - 1))
    }

    /// How many lines the text has, counting an empty last one.
    pub fn count(&self) -> usize {
        self.starts.len()
    }

    /// The bytes of a line without its end.
    fn line<'a>(&self, text: &'a str, line: usize) -> (usize, &'a str) {
        let start = self.starts[line];
        let end = self.starts.get(line + 1).map_or(text.len(), |next| next - 1);
        let held = &text[start..end];
        (start, held.strip_suffix('\r').unwrap_or(held))
    }

    /// The line and the column of a byte of the text. A byte past the end is the end; one inside
    /// a character is the start of the character; one between `\r` and `\n` is the end of the
    /// line.
    pub fn position(&self, text: &str, offset: usize) -> (u64, u64) {
        let mut offset = offset.min(text.len());
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = self.starts.partition_point(|start| *start <= offset) - 1;
        let (start, held) = self.line(text, line);
        let within = (offset - start).min(held.len());
        (line as u64, held[..within].encode_utf16().count() as u64)
    }

    /// The byte of a line and a column. A line past the last is the end of the text; a column
    /// past the end of its line is the end of the line; one inside a character of two units is
    /// the start of the character.
    pub fn offset(&self, text: &str, line: u64, column: u64) -> usize {
        let Some(line) = usize::try_from(line).ok().filter(|line| *line < self.starts.len()) else { return text.len() };
        let (start, held) = self.line(text, line);
        let mut units = 0;
        for (at, c) in held.char_indices() {
            if units + c.len_utf16() as u64 > column {
                return start + at;
            }
            units += c.len_utf16() as u64;
        }
        start + held.len()
    }

    /// A span of the text as the protocol writes a range: the line and column of its start and
    /// of its end.
    pub fn range(&self, text: &str, span: Span) -> (u64, u64, u64, u64) {
        let (line, column) = self.position(text, span.start);
        let (end_line, end_column) = self.position(text, span.end.max(span.start));
        (line, column, end_line, end_column)
    }
}

/// The line and the column of one byte of a text: `Lines::position`, for a text asked once.
pub fn position(text: &str, offset: usize) -> (u64, u64) {
    Lines::of(text).position(text, offset)
}

/// The byte of one line and column of a text: `Lines::offset`, for a text asked once.
pub fn offset(text: &str, line: u64, column: u64) -> usize {
    Lines::of(text).offset(text, line, column)
}

/// How the places of an old text of a file lie in a new one, when what is known of the file was
/// found in the old (choice 2484). The two are held to differ in one stretch, the middle: what
/// comes before it is the longest start they share, what comes after it the longest end they
/// share of the rest. A place before the middle is where it was, a place after it has moved by
/// the difference of the lengths, and a place in the middle has no place in the other text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    /// The bytes the texts share at their start.
    before: usize,
    /// Where what they share at their end starts, in the old text and in the new.
    old_after: usize,
    new_after: usize,
}

impl Shift {
    pub fn between(old: &str, new: &str) -> Shift {
        let (a, b) = (old.as_bytes(), new.as_bytes());
        let mut before = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        // Not inside a character: the bytes of two characters may start alike.
        while !old.is_char_boundary(before) || !new.is_char_boundary(before) {
            before -= 1;
        }
        let most = a.len().min(b.len()) - before;
        let mut after = a.iter().rev().zip(b.iter().rev()).take(most).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(a.len() - after) || !new.is_char_boundary(b.len() - after) {
            after -= 1;
        }
        Shift { before, old_after: a.len() - after, new_after: b.len() - after }
    }

    /// Whether the two texts are one text.
    pub fn same(&self) -> bool {
        self.before == self.old_after && self.before == self.new_after
    }

    /// The place in the new text of a place of the old: the same place when it is before the
    /// middle or at its start, moved when it is at its end or after it, and none inside it.
    pub fn to_new(&self, old: usize) -> Option<usize> {
        match old {
            _ if self.same() => Some(old),
            at if at <= self.before => Some(at),
            at if at >= self.old_after => Some(at - self.old_after + self.new_after),
            _ => None,
        }
    }

    /// The place in the old text of a place of the new.
    pub fn to_old(&self, new: usize) -> Option<usize> {
        match new {
            _ if self.same() => Some(new),
            at if at <= self.before => Some(at),
            at if at >= self.new_after => Some(at - self.new_after + self.old_after),
            _ => None,
        }
    }

    /// The span in the new text of a span of the old, when no byte of it and no byte beside it
    /// was changed: a name that only touches the middle may have grown into another name
    /// (`ab` with `cd` written after it is `abcd`), so it has no place either.
    pub fn span_to_new(&self, old: Span) -> Option<Span> {
        match old {
            _ if self.same() => Some(old),
            span if span.end < self.before => Some(span),
            span if span.start > self.old_after => Some(Span::new(span.start - self.old_after + self.new_after, span.end - self.old_after + self.new_after)),
            _ => None,
        }
    }

    /// The span in the new text of a span of the old that may reach over the middle: each end
    /// where it now is, and an end inside the middle at the edge of it, so that what was written
    /// in a declaration since stays inside it.
    pub fn span_around_to_new(&self, old: Span) -> Span {
        let start = self.to_new(old.start).unwrap_or(self.before);
        let end = self.to_new(old.end).unwrap_or(self.new_after).max(start);
        Span::new(start, end)
    }

    /// The span in the old text of a span of the new, by the same rule.
    pub fn span_to_old(&self, new: Span) -> Option<Span> {
        match new {
            _ if self.same() => Some(new),
            span if span.end < self.before => Some(span),
            span if span.start > self.new_after => Some(Span::new(span.start - self.new_after + self.old_after, span.end - self.new_after + self.old_after)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_columns_in_utf16() {
        let text = "ab\nçö😀x\n";
        assert_eq!(position(text, 0), (0, 0));
        assert_eq!(position(text, 3), (1, 0));
        // `ç` and `ö` are one unit each, `😀` two.
        let x = text.find('x').unwrap();
        assert_eq!(position(text, x), (1, 4));
        assert_eq!(offset(text, 1, 4), x);
        // Inside `😀`: the byte is the start of the character, and so is the column in its middle.
        let face = text.find('😀').unwrap();
        assert_eq!(position(text, face + 2), (1, 2));
        assert_eq!(offset(text, 1, 3), face);
        // The line after the last `\n` is there and empty.
        assert_eq!(position(text, text.len()), (2, 0));
        assert_eq!(offset(text, 2, 0), text.len());
        assert_eq!(Lines::of(text).count(), 3);
    }

    #[test]
    fn a_place_that_is_not_there_is_the_nearest_that_is() {
        let text = "one\r\ntwo";
        // Past the end of a line: the end of the line, before its `\r\n`.
        assert_eq!(offset(text, 0, 99), 3);
        // Between `\r` and `\n` there is no column: it is the end of the line.
        assert_eq!(position(text, 4), (0, 3));
        assert_eq!(position(text, 5), (1, 0));
        // A last line without an end, a line past the last, a byte past the end.
        assert_eq!(offset(text, 1, 99), 8);
        assert_eq!(offset(text, 7, 0), 8);
        assert_eq!(offset(text, u64::MAX, u64::MAX), 8);
        assert_eq!(position(text, 99), (1, 3));
        // An empty text has one line, which is empty.
        assert_eq!(position("", 0), (0, 0));
        assert_eq!(position("", 5), (0, 0));
        assert_eq!(offset("", 0, 0), 0);
        assert_eq!(offset("", 3, 3), 0);
        assert_eq!(Lines::of("").count(), 1);
        // A `\r` alone is a character of its line.
        assert_eq!(position("a\rb", 2), (0, 2));
    }

    /// Every place of every program of the tests, there and back.
    #[test]
    fn every_place_of_every_test_program_comes_back() {
        let cases = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("cases");
        let mut files = 0;
        let mut places = 0u64;
        for entry in std::fs::read_dir(cases).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "sg") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            for text in [text.clone(), text.replace('\n', "\r\n")] {
                let lines = Lines::of(&text);
                for at in 0..=text.len() {
                    let (line, column) = lines.position(&text, at);
                    let back = lines.offset(&text, line, column);
                    // A byte inside a character, or between `\r` and `\n`, is not a place.
                    let is_place = text.is_char_boundary(at) && !(at > 0 && text.as_bytes()[at - 1] == b'\r' && text.as_bytes().get(at) == Some(&b'\n'));
                    match is_place {
                        true => assert_eq!(back, at, "{} at {at}: {line}:{column}", path.display()),
                        false => assert!(back < at, "{} at {at}", path.display()),
                    }
                    places += 1;
                }
            }
            files += 1;
        }
        assert!(files > 1000 && places > 1_000_000, "{files} files, {places} places");
    }

    /// A small generator of numbers, the same on every run.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, below: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % below.max(1)
        }

        fn text(&mut self, most: usize) -> String {
            const LETTERS: [&str; 8] = ["a", "b", " ", "\n", "ç", "😀", "x", "\r\n"];
            (0..self.roll(most + 1)).map(|_| LETTERS[self.roll(LETTERS.len())]).collect()
        }
    }

    #[test]
    fn a_shift_keeps_what_was_not_changed() {
        let mut dice = Dice(2484);
        for _ in 0..20_000 {
            let old = dice.text(24);
            // One stretch of the old text is written anew.
            let marks: Vec<usize> = (0..=old.len()).filter(|at| old.is_char_boundary(*at)).collect();
            let (a, b) = (marks[dice.roll(marks.len())], marks[dice.roll(marks.len())]);
            let (from, to) = (a.min(b), a.max(b));
            let new = format!("{}{}{}", &old[..from], dice.text(6), &old[to..]);
            let shift = Shift::between(&old, &new);
            assert_eq!(shift.same(), old == new, "{old:?} {new:?}");
            // What the texts share at their start is at least what was before the stretch.
            assert!(shift.before >= from && shift.before <= shift.old_after && shift.before <= shift.new_after, "{old:?} {new:?}");
            for at in 0..=old.len() {
                match shift.to_new(at) {
                    Some(there) => {
                        // Back again it is the same place, or, where a stretch was only taken
                        // away, the other end of that stretch: both are one place of the new text.
                        let back = shift.to_old(there).expect("a place that was reached");
                        assert!(back == at || (shift.before == shift.new_after && shift.to_new(back) == Some(there)), "{old:?} {new:?} {at}");
                        // What lies before the place, or what lies after it, is the same text.
                        assert!(old.as_bytes()[..at] == new.as_bytes()[..there] || old.as_bytes()[at..] == new.as_bytes()[there..], "{old:?} {new:?} {at}");
                    }
                    None => assert!(at > shift.before && at < shift.old_after),
                }
            }
            // A span that has a place holds the same bytes in both texts, with the same byte on
            // each side of it.
            for start in 0..=old.len() {
                for end in start..=old.len() {
                    let Some(there) = shift.span_to_new(Span::new(start, end)) else { continue };
                    assert_eq!(old.as_bytes()[start..end], new.as_bytes()[there.start..there.end], "{old:?} {new:?} {start}..{end}");
                    assert_eq!(start.checked_sub(1).map(|at| old.as_bytes()[at]), there.start.checked_sub(1).map(|at| new.as_bytes()[at]));
                    assert_eq!(old.as_bytes().get(end), new.as_bytes().get(there.end));
                    assert_eq!(shift.span_to_old(there), Some(Span::new(start, end)));
                }
            }
        }
    }
}
