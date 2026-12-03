//! `sg fmt` and its `sg.format` on any text (choice 2678): the input up to its first NUL byte is an
//! `sg.format`, the rest a file of SG; without a NUL the whole is the file, laid out with the
//! defaults. The settings end with what they say and a warning a line that is wrong; the file ends
//! laid out or with the message of the parser, never a panic, a hang or a stack run out. What is
//! laid out keeps its tokens (or `sg fmt` says it made a mistake, which is a finding) and is laid
//! out again as itself, as `tests/fmt.rs` asks of each file of the repository. The names against
//! the naming rule are found as `sg fmt` finds them.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // `sg` does not read a file that is not UTF-8.
    let Ok(text) = std::str::from_utf8(data) else { return };
    let (settings, src) = match text.split_once('\0') {
        Some((format, src)) => (sg::fmt::parse_settings(format).0, src),
        None => (sg::fmt::Settings::default(), text),
    };
    match sg::fmt::format(src, &settings, &[]) {
        Ok(out) => match sg::fmt::format(&out, &settings, &[]) {
            Ok(again) => assert!(again == out, "laid out again, it changes ({settings:?}):\n--- once\n{out}\n--- twice\n{again}"),
            Err(diag) => panic!("laid out again: {} ({settings:?})", diag.msg),
        },
        Err(diag) => assert!(!diag.msg.contains("mistake in sg fmt"), "{} ({settings:?})", diag.msg),
    }
    let _ = sg::fmt::misnamed(src);
});
