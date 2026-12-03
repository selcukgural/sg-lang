//! `sg.project` and `sg.lock` on any text (choice 2678): a package fetched brings its own
//! `sg.project`, read before it is trusted, and a lock may be written by anyone. Each ends with
//! what it says or a message, never a panic, a hang or a stack run out; a lock read is written
//! again as `sg lock` writes it, and that text reads back as the same lines.
#![no_main]

use libfuzzer_sys::fuzz_target;
use std::path::Path;

fuzz_target!(|data: &[u8]| {
    // `sg` does not read a file that is not UTF-8.
    let Ok(text) = std::str::from_utf8(data) else { return };
    let _ = sg::project::parse(text, Path::new("/sg-fuzz-nowhere/sg.project"));
    let path = Path::new("/sg-fuzz-nowhere/sg.lock");
    if let Ok(mut lock) = sg::fetch::parse_lock(text, path) {
        let written = sg::fetch::lock_text(&lock);
        let mut back = sg::fetch::parse_lock(&written, path).unwrap_or_else(|why| panic!("the lock written does not read back: {why}\n{written}"));
        let order = |entry: &sg::fetch::Locked| (entry.address.clone(), entry.version.major);
        lock.sort_by_key(order);
        back.sort_by_key(order);
        assert_eq!(lock, back, "the lock written reads back as other lines:\n{written}");
    }
});
