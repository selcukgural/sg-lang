//! The language server (`sg lsp`) on any bytes an editor could send (choice 2678): the headers of
//! each message, its `Content-Length`, the JSON of its body and the request it makes. It ends with
//! the code of its end, 0 after `shutdown` and `exit`, 1 otherwise, never a panic (on any of its
//! threads), a hang or memory run out. An input whose first byte is even is given as it is; one
//! whose first byte is odd is a message a line, each given its `Content-Length`, so that the
//! fuzzer reaches the requests without writing the length right.
#![no_main]

use libfuzzer_sys::fuzz_target;
use std::io::Write as _;

fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else { return };
    let input = match first % 2 {
        0 => rest.to_vec(),
        _ => {
            let mut framed = Vec::with_capacity(rest.len() + 32);
            for message in rest.split(|&b| b == b'\n') {
                let _ = write!(framed, "Content-Length: {}\r\n\r\n", message.len());
                framed.extend_from_slice(message);
            }
            framed
        }
    };
    let code = sg::lsp::serve(std::io::Cursor::new(input), std::io::sink());
    assert!(code == 0 || code == 1, "the server ended with {code}");
});
