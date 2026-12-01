//! What the language server does with a file as it is being written (choices 2516-2520), on any
//! text: the parser reads it to its end whatever is wrong in it, the checker reads the tree of what
//! could be read, telling nothing when the syntax was wrong, and the index of the names is built
//! from what it found. Each ends with the mistakes and an index or none, never a panic, a hang or a
//! stack run out. `sg::examine` runs on the stack `sg` gives.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // `sg` does not read a file that is not UTF-8.
    let Ok(text) = std::str::from_utf8(data) else { return };
    let sources = sg::Sources::single(text, sg_fuzz::PATH);
    let examined = sg::examine(&sources, |prog, decls| sg::index::Index::build(prog, decls, &sources, &[]).symbols.len());
    for diag in &examined.wrong {
        let _ = diag.render_in(&sources);
    }
});
