//! What a character is and what its case is, from the Unicode tables of `unicode_tables.rs`,
//! for the interpreter and, as C, for compiled code. Both read the same tables, so they give the
//! same answers whatever version of Unicode Rust's own `char` methods know (choice 636).
//!
//! Each code point has one record, found in three steps: `TOP` by the code shifted right by
//! nine, `MID` by the next five bits, `LEAF` by the last four. A record holds what the
//! character is (bits) and what its simple upper, lower and folded case add to its code. A
//! character whose full mapping is more than one character (`ß` to `SS`) or another character
//! than the simple one has a bit that sends the lookup to a short sorted table.
//!
//! `isLetter` is the general category L, `isNumeric` N, `isUpper` Lu, `isLower` Ll,
//! `isControl` Cc (choice 637). A character changes its case alone by the simple mapping
//! (`'ß'.toUpper()` is `'ß'`, choice 638); a text by the full one, with the lower case of `Σ`
//! at the end of a word `ς` (choice 639), as Rust's `to_uppercase` and `to_lowercase`. No
//! language is taken into account (choice 640). Folding for comparing without case is the
//! full one of CaseFolding.txt without the Turkic lines (choices 641, 642).

use crate::unicode_tables::*;
use std::fmt::Write as _;
use std::sync::OnceLock;

pub const LETTER: u16 = 1;
pub const NUMERIC: u16 = 2;
pub const UPPER: u16 = 4;
pub const LOWER: u16 = 8;
pub const CONTROL: u16 = 16;
const CASED: u16 = 32;
const IGNORABLE: u16 = 64;
const MANY_UPPER: u16 = 128;
const MANY_LOWER: u16 = 256;
const MANY_FOLD: u16 = 512;

fn record(c: char) -> (u16, i32, i32, i32) {
    let code = c as u32;
    let mid = (TOP[(code >> TOP_SHIFT) as usize] as usize) << MID_BITS;
    let leaf = (MID[mid | ((code >> LEAF_BITS) as usize & ((1 << MID_BITS) - 1))] as usize) << LEAF_BITS;
    RECORDS[LEAF[leaf | (code as usize & ((1 << LEAF_BITS) - 1))] as usize]
}

/// The general category of the character: its place in the list of `tools/unicode_tables.py`,
/// which is the order of the variants of `UnicodeCategory` (choice 1476).
pub fn category(c: char) -> u8 {
    (record(c).0 >> CATEGORY_SHIFT) as u8
}

/// The simple case folding: one character for one, from the C and S lines of CaseFolding.txt
/// (choice 1477).
pub fn simple_fold(c: char) -> char {
    moved(c, record(c).3)
}

/// Whether the character has one of the `bits`.
pub fn is(c: char, bits: u16) -> bool {
    record(c).0 & bits != 0
}

fn moved(c: char, by: i32) -> char {
    char::from_u32((c as i32 + by) as u32).expect("a case mapping gives a character")
}

/// The simple upper case: one character for one.
pub fn upper(c: char) -> char {
    moved(c, record(c).1)
}

pub fn lower(c: char) -> char {
    moved(c, record(c).2)
}

/// Which mapping: the delta of the record that holds it and the bit that sends it to a table.
#[derive(Clone, Copy)]
enum Case {
    Upper,
    Lower,
    Fold,
}

/// The full mapping of `c`, one to three characters, written to `out`.
fn map(c: char, case: Case, out: &mut String) {
    let (bits, up, low, fold) = record(c);
    let (special, table, delta): (u16, &[(u32, [u32; 3])], i32) = match case {
        Case::Upper => (MANY_UPPER, &SPECIAL_UPPER, up),
        Case::Lower => (MANY_LOWER, &SPECIAL_LOWER, low),
        Case::Fold => (MANY_FOLD, &SPECIAL_FOLD, fold),
    };
    if bits & special == 0 {
        out.push(moved(c, delta));
        return;
    }
    let at = table.binary_search_by_key(&(c as u32), |entry| entry.0).expect("a special mapping is in its table");
    for &code in table[at].1.iter().filter(|&&code| code != 0) {
        out.push(char::from_u32(code).expect("a case mapping gives a character"));
    }
}

/// Whether the first character that is not case-ignorable is cased (Final_Sigma's test).
fn cased_after_ignorable(mut chars: impl Iterator<Item = char>) -> bool {
    chars.find(|&c| !is(c, IGNORABLE)).is_some_and(|c| is(c, CASED))
}

/// `text.toUpper()`.
pub fn upper_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        map(c, Case::Upper, &mut out);
    }
    out
}

/// `text.toLower()`: `Σ` is `ς` after a cased letter (case-ignorable ones skipped) and not
/// before one.
pub fn lower_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if c == 'Σ' {
            let last = cased_after_ignorable(text[..at].chars().rev()) && !cased_after_ignorable(text[at + 2..].chars());
            out.push(if last { 'ς' } else { 'σ' });
        } else {
            map(c, Case::Lower, &mut out);
        }
    }
    out
}

/// `text.foldCase()`.
pub fn fold_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        map(c, Case::Fold, &mut out);
    }
    out
}

/// `a.equalsIgnoreCase(b)`: the same text once both are folded.
pub fn equals_ignore_case(a: &str, b: &str) -> bool {
    a == b || fold_text(a) == fold_text(b)
}

/// The tables and the functions of compiled code, after the runtime: only in a program that
/// calls a method that needs them.
pub fn c_runtime() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| {
        let mut out = format!("\n/* The Unicode tables ({VERSION}): see src/unicode.rs and src/unicode_tables.rs. */\n");
        out.push_str("typedef struct { uint16_t bits; int32_t up, low, fold; } sg_uni_record;\n");
        out.push_str("static const sg_uni_record sg_uni_records[] = {");
        for (at, (bits, up, low, fold)) in RECORDS.iter().enumerate() {
            let _ = write!(out, "{}{{{bits},{up},{low},{fold}}},", if at % 8 == 0 { "\n" } else { "" });
        }
        out.push_str("\n};\n");
        let numbers = |out: &mut String, ctype: &str, name: &str, values: &mut dyn Iterator<Item = u32>| {
            let _ = write!(out, "static const {ctype} {name}[] = {{");
            for (at, value) in values.enumerate() {
                let _ = write!(out, "{}{value},", if at % 32 == 0 { "\n" } else { "" });
            }
            out.push_str("\n};\n");
        };
        numbers(&mut out, "uint8_t", "sg_uni_top", &mut TOP.iter().map(|&n| n as u32));
        numbers(&mut out, "uint16_t", "sg_uni_mid", &mut MID.iter().map(|&n| n as u32));
        numbers(&mut out, "uint8_t", "sg_uni_leaf", &mut LEAF.iter().map(|&n| n as u32));
        out.push_str("typedef struct { uint32_t code, to[3]; } sg_uni_special;\n");
        for (name, table) in [("upper", &SPECIAL_UPPER[..]), ("lower", &SPECIAL_LOWER[..]), ("fold", &SPECIAL_FOLD[..])] {
            let _ = write!(out, "static const sg_uni_special sg_uni_{name}[] = {{");
            for (at, (code, to)) in table.iter().enumerate() {
                let _ = write!(out, "{}{{{code},{{{},{},{}}}}},", if at % 6 == 0 { "\n" } else { "" }, to[0], to[1], to[2]);
            }
            let _ = writeln!(out, "\n}};\n#define SG_UNI_{}_COUNT {}", name.to_uppercase(), table.len());
        }
        let _ = writeln!(
            out,
            "#define SG_UNI_TOP_SHIFT {TOP_SHIFT}\n#define SG_UNI_MID_BITS {MID_BITS}\n#define SG_UNI_LEAF_BITS {LEAF_BITS}\n#define SG_UNI_CATEGORY_SHIFT {CATEGORY_SHIFT}"
        );
        out.push_str(C_FUNCTIONS);
        out
    })
}

const C_FUNCTIONS: &str = concat!("\n", include_str!("runtime/unicode.c"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cases() {
        assert!(is('é', LETTER) && is('٣', NUMERIC) && is('É', UPPER) && !is('ª', LOWER));
        assert_eq!(upper('ß'), 'ß');
        assert_eq!(upper_text("straße"), "STRASSE");
        assert_eq!(lower_text("ΟΔΟΣ ΟΔΟΣ."), "οδος οδος.");
        assert_eq!(lower_text("Σ"), "σ");
        assert_eq!(lower_text("İ"), "i\u{307}");
        assert!(equals_ignore_case("Straße", "STRASSE"));
        assert!(!equals_ignore_case("İ", "i"));
    }

    /// Every code point through the interpreter's side: the same counts and sums as
    /// `tests/release/unicode_every.sg` prints compiled, which are those of Python's Unicode
    /// 17.0 (`unicodedata.category`, `upper`, `lower`, `casefold`).
    #[test]
    fn every_code_point() {
        let mix = |hash: i64, text: &str| text.chars().fold(hash, |h, c| h.wrapping_mul(31).wrapping_add(c as i64));
        let (mut counts, mut simple, mut up, mut low, mut fold) = ([0; 6], 0i64, 0i64, 0i64, 0i64);
        for c in (0..0x110000).filter_map(char::from_u32) {
            for (count, bits) in counts.iter_mut().zip([LETTER, NUMERIC, LETTER | NUMERIC, UPPER, LOWER, CONTROL]) {
                *count += is(c, bits) as i32;
            }
            simple = simple.wrapping_mul(31).wrapping_add(upper(c) as i64 * 3 + lower(c) as i64);
            let text = c.to_string();
            up = mix(up, &upper_text(&text));
            low = mix(low, &lower_text(&text));
            fold = mix(fold, &fold_text(&text));
        }
        assert_eq!(counts, [145672, 1924, 147596, 1886, 2283, 65]);
        assert_eq!(simple, -7616751936517192121);
        assert_eq!((up, low, fold), (3427389144985499900, 211420238425588086, 2474606087873800157));
    }
}
