//! The language server from outside (choice 1375): a `sg lsp` process, talked to in JSON-RPC as
//! an editor talks to it. It shows an error, takes it away once the text is right, reads what
//! the editor has not saved, gives fixes whose code compiles (choice 1371), and shows the
//! mistake of each body at once, in each file of the program (choice 2477).

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use sg::json::{self, Json};

/// The longest a server of these tests may live: far more than any test takes. One that is
/// still there waits for something that never comes; it is ended, so that the test fails where
/// it waits ("the server ended") and does not hold the run for ever.
const SERVER_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

struct Client {
    child: std::sync::Arc<std::sync::Mutex<Child>>,
    /// Set when the test is done with the server.
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next_id: u64,
    /// What the server said it can do, in its reply to `initialize`.
    capabilities: Json,
}

impl Client {
    fn start() -> Client {
        Client::start_with(&[])
    }

    /// The server with these variables of the environment.
    fn start_with(variables: &[(&str, &Path)]) -> Client {
        Client::start_as(variables, &["lsp"])
    }

    /// The server started with these words.
    fn start_as(variables: &[(&str, &Path)], words: &[&str]) -> Client {
        Client::start_told(variables, words, Json::obj(vec![]))
    }

    /// The server, told that the editor asks for the edit of a code action only when one is
    /// chosen (`codeAction/resolve`).
    fn start_resolving() -> Client {
        let properties = Json::obj(vec![("properties", Json::Arr(vec![Json::str("edit")]))]);
        let capabilities = Json::obj(vec![("textDocument", Json::obj(vec![("codeAction", Json::obj(vec![("resolveSupport", properties)]))]))]);
        Client::start_told(&[], &["lsp"], Json::obj(vec![("capabilities", capabilities)]))
    }

    /// The server started with these words and told what the editor can do.
    fn start_told(variables: &[(&str, &Path)], words: &[&str], initialize: Json) -> Client {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sg"));
        for (name, value) in variables {
            command.env(name, value);
        }
        let mut child = command.args(words).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let child = std::sync::Arc::new(std::sync::Mutex::new(child));
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let (child, done) = (child.clone(), done.clone());
            std::thread::spawn(move || {
                let started = std::time::Instant::now();
                while started.elapsed() < SERVER_LIMIT {
                    if done.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let _ = child.lock().unwrap().kill();
            });
        }
        let mut client = Client { child, done, input, output, next_id: 1, capabilities: Json::Null };
        let reply = client.request("initialize", initialize);
        assert_eq!(reply.get("result").get("capabilities").get("positionEncoding").as_str(), Some("utf-16"));
        client.capabilities = reply.get("result").get("capabilities").clone();
        client.notify("initialized", Json::obj(vec![]));
        client
    }

    fn write(&mut self, message: Json) {
        let body = message.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.input.flush().unwrap();
    }

    fn read(&mut self) -> Json {
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).unwrap() > 0, "the server ended");
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                length = value.parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        self.output.read_exact(&mut body).unwrap();
        json::parse(std::str::from_utf8(&body).unwrap()).unwrap()
    }

    fn notify(&mut self, method: &str, params: Json) {
        self.write(Json::obj(vec![("jsonrpc", Json::str("2.0")), ("method", Json::str(method)), ("params", params)]));
    }

    /// Sends a request and gives its reply, passing over the notifications that come first.
    fn request(&mut self, method: &str, params: Json) -> Json {
        let id = self.next_id;
        self.next_id += 1;
        self.write(Json::obj(vec![("jsonrpc", Json::str("2.0")), ("id", Json::num(id as f64)), ("method", Json::str(method)), ("params", params)]));
        loop {
            let message = self.read();
            if message.get("id").as_u64() == Some(id) {
                return message;
            }
        }
    }

    /// The diagnostics published next for `uri`.
    fn diagnostics(&mut self, uri: &str) -> Vec<Json> {
        loop {
            let message = self.read();
            if message.get("method").as_str() == Some("textDocument/publishDiagnostics") && message.get("params").get("uri").as_str() == Some(uri) {
                return message.get("params").get("diagnostics").as_array().to_vec();
            }
        }
    }

    fn open(&mut self, uri: &str, text: &str) {
        let doc = Json::obj(vec![("uri", Json::str(uri)), ("languageId", Json::str("sg")), ("version", Json::num(1)), ("text", Json::str(text))]);
        self.notify("textDocument/didOpen", Json::obj(vec![("textDocument", doc)]));
    }

    fn change(&mut self, uri: &str, text: &str) {
        let doc = Json::obj(vec![("uri", Json::str(uri)), ("version", Json::num(2))]);
        let changes = Json::Arr(vec![Json::obj(vec![("text", Json::str(text))])]);
        self.notify("textDocument/didChange", Json::obj(vec![("textDocument", doc), ("contentChanges", changes)]));
    }

    /// Gives the editor's text of `uri` anew and gives the diagnostics published for it.
    fn diagnostics_after(&mut self, uri: &str, text: &str) -> Vec<Json> {
        self.change(uri, text);
        self.diagnostics(uri)
    }

    /// Asks for the fixes on the lines of `diagnostic` and gives the one edit of the first.
    fn fix(&mut self, uri: &str, diagnostic: &Json) -> (Json, String) {
        let params = Json::obj(vec![
            ("textDocument", Json::obj(vec![("uri", Json::str(uri))])),
            ("range", diagnostic.get("range").clone()),
            ("context", Json::obj(vec![("diagnostics", Json::Arr(vec![diagnostic.clone()]))])),
        ]);
        let reply = self.request("textDocument/codeAction", params);
        let action = reply.get("result").as_array().first().cloned().expect("a fix");
        let Json::Obj(changes) = action.get("edit").get("changes").clone() else { panic!("no changes") };
        let (edited, edits) = &changes[0];
        let edit = edits.as_array()[0].clone();
        (edit, edited.clone())
    }

    /// Waits for the server to end and gives its exit code; `None` when it was ended from
    /// outside, as it is when it outlives its limit.
    fn ended(&self) -> Option<i32> {
        loop {
            if let Some(status) = self.child.lock().unwrap().try_wait().unwrap() {
                self.done.store(true, std::sync::atomic::Ordering::Relaxed);
                return status.code();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Asks the server to end, as an editor does, and gives its exit code.
    fn finish(mut self) -> i32 {
        let reply = self.request("shutdown", Json::Null);
        assert!(reply.get("error").is_null());
        self.notify("exit", Json::Null);
        self.ended().expect("the server ended by itself")
    }
}

/// A folder of its own for a test.
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lsp").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(&dir).unwrap()
}

/// The byte of `text` at a position of the protocol, whose column counts UTF-16 code units.
fn offset(text: &str, at: &Json) -> usize {
    let (line, column) = (at.get("line").as_u64().unwrap() as usize, at.get("character").as_u64().unwrap() as usize);
    let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
    let mut units = 0;
    for (at, c) in text[start..].char_indices() {
        if units >= column {
            return start + at;
        }
        units += c.len_utf16();
    }
    text.len()
}

fn apply(text: &str, edit: &Json) -> String {
    let range = edit.get("range");
    let (start, end) = (offset(text, range.get("start")), offset(text, range.get("end")));
    format!("{}{}{}", &text[..start], edit.get("newText").as_str().unwrap(), &text[end..])
}

fn checks(path: &Path) -> Result<(), String> {
    let sources = sg::load(path, false)?;
    sg::check_sources(&sources).map_err(|found| found.first().msg.clone())
}

#[test]
fn shows_the_first_error_and_takes_it_away() {
    let dir = folder("first_error");
    let path = dir.join("count.sg");
    std::fs::write(&path, "void main() {\n}\n").unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    // A character of two UTF-16 units before the error: the column counts them as two.
    client.open(&uri, "void main() {\n    var 😀name = 1\n}\n");
    let found = client.diagnostics(&uri);
    assert_eq!(found.len(), 1, "{found:?}");
    client.open(&uri, "void main() {\n    print(\"😀\" + undefinedName)\n}\n");
    let found = client.diagnostics(&uri);
    assert_eq!(found.len(), 1);
    let message = found[0].get("message").as_str().unwrap();
    assert!(message.contains("undefinedName"), "{message}");
    let start = found[0].get("range").get("start");
    assert_eq!((start.get("line").as_u64(), start.get("character").as_u64()), (Some(1), Some(17)));
    client.change(&uri, "void main() {\n    print(1)\n}\n");
    assert!(client.diagnostics(&uri).is_empty());
    assert_eq!(client.finish(), 0);
}

#[test]
fn reads_the_text_the_editor_has_not_saved() {
    let dir = folder("unsaved");
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("tools").join("math.sg"), "public int twice(int x) {\n    return x * 2\n}\n").unwrap();
    let main = dir.join("main.sg");
    std::fs::write(&main, "use tools\n\nvoid main() {\n    print(twice(2))\n}\n").unwrap();
    let (main_uri, module_uri) = (sg::lsp::path_to_uri(&main), sg::lsp::path_to_uri(&dir.join("tools").join("math.sg")));
    let mut client = Client::start();
    client.open(&main_uri, "use tools\n\nvoid main() {\n    print(thrice(2))\n}\n");
    assert_eq!(client.diagnostics(&main_uri).len(), 1);
    // The module, changed in the editor and not saved, now has the function.
    client.open(&module_uri, "public int twice(int x) {\n    return x * 2\n}\n\npublic int thrice(int x) {\n    return x * 3\n}\n");
    loop {
        if client.diagnostics(&main_uri).is_empty() {
            break;
        }
    }
    // An error in the module is shown in the module's file.
    client.change(&module_uri, "public int twice(int x) {\n    return x * 2\n}\n\npublic int thrice(int x) {\n    return y * 3\n}\n");
    // What was published for the module before the change may come first.
    let found = loop {
        let found = client.diagnostics(&module_uri);
        if !found.is_empty() {
            break found;
        }
    };
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].get("range").get("start").get("line").as_u64(), Some(5));
    assert_eq!(client.finish(), 0);
}

#[test]
fn fixes_give_code_that_compiles() {
    let programs = [
        ("cast", "void main() {\n    long big = 5\n    int small = big + 1\n    print(small)\n}\n"),
        ("clone", "string own(read string name) {\n    return name\n}\n\nvoid main() {\n    print(own(\"ada\"))\n}\n"),
        ("dropped", "int answer() {\n    return 42\n}\n\nvoid main() {\n    answer()\n}\n"),
    ];
    let mut client = Client::start();
    for (name, text) in programs {
        let dir = folder(&format!("fix_{name}"));
        let path = dir.join("prog.sg");
        let uri = sg::lsp::path_to_uri(&path);
        client.open(&uri, text);
        let found = client.diagnostics(&uri);
        assert_eq!(found.len(), 1, "{name}: {found:?}");
        let (edit, edited) = client.fix(&uri, &found[0]);
        assert_eq!(edited, uri);
        let fixed = apply(text, &edit);
        std::fs::write(&path, &fixed).unwrap();
        assert_eq!(checks(&path), Ok(()), "{name}: the fixed program\n{fixed}");
    }
    // The missing `use`, put at the top of the file after its comments.
    let dir = folder("fix_use");
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("tools").join("math.sg"), "public int twice(int x) {\n    return x * 2\n}\n").unwrap();
    let path = dir.join("main.sg");
    let text = "// Twice two.\n\nvoid main() {\n    print(twice(2))\n}\n";
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    assert_eq!(found.len(), 1);
    let (edit, _) = client.fix(&uri, &found[0]);
    let fixed = apply(text, &edit);
    assert!(fixed.starts_with("// Twice two.\n\nuse tools\n"), "{fixed}");
    std::fs::write(&path, &fixed).unwrap();
    assert_eq!(checks(&path), Ok(()));
    assert_eq!(client.finish(), 0);
}

#[test]
fn answers_what_it_does_not_serve_and_ends_as_told() {
    let mut client = Client::start();
    let reply = client.request("textDocument/documentLink", Json::obj(vec![]));
    assert_eq!(reply.get("error").get("code"), &Json::num(-32601));
    // A request it serves, asked about no file or no place: no answer, and no error.
    for method in ["textDocument/hover", "textDocument/definition", "textDocument/declaration", "textDocument/typeDefinition", "textDocument/completion", "textDocument/codeLens"] {
        let reply = client.request(method, Json::obj(vec![]));
        assert!(reply.get("error").is_null() && reply.get("result").is_null(), "{method}: {reply:?}");
    }
    assert_eq!(client.finish(), 0);
    // `exit` without `shutdown` before it is an exit with code 1, as the protocol has it.
    let mut client = Client::start();
    client.notify("exit", Json::Null);
    assert_eq!(client.ended(), Some(1));
    // `--stdio`, which clients add, names the way it talks already (choice 2237); another word is
    // a usage error.
    let client = Client::start_as(&[], &["lsp", "--stdio"]);
    assert_eq!(client.finish(), 0);
    let refused = Command::new(env!("CARGO_BIN_EXE_sg")).args(["lsp", "--stdio", "--stdio"]).stdin(Stdio::null()).output().unwrap();
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).starts_with("usage: sg "));
}

/// The server fetches no package (choice 1591): opening a file of a folder whose `sg.lock` names a
/// package the cache has not is no reason to reach the network, and the message says what does.
#[test]
fn fetches_no_package() {
    let dir = folder("fetches_no_package");
    let (cache, mirror) = (dir.join("cache"), dir.join("mirror"));
    std::fs::create_dir_all(mirror.join("example.com/bob/utf")).unwrap();
    std::fs::write(dir.join("sg.project"), "require utf example.com/bob/utf 1.0.0\n").unwrap();
    std::fs::write(dir.join("sg.lock"), format!("example.com/bob/utf 1.0.0 sha256-{}\n", "0".repeat(64))).unwrap();
    let path = dir.join("main.sg");
    let text = "use utf\n\nvoid main() {\n    print(utf.one())\n}\n";
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start_with(&[("SG_CACHE", &cache), ("SG_MIRROR", &mirror)]);
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    let message = found.first().and_then(|diagnostic| diagnostic.get("message").as_str()).unwrap_or_default().to_string();
    assert!(message.contains("example.com/bob/utf 1.0.0 is not in the cache, and the language server fetches nothing"), "{found:?}");
    assert!(!cache.exists(), "nothing is made in the cache");
    assert_eq!(client.finish(), 0);
}

/// A message in any letters is shown, and the server goes on checking (1596): a word of more
/// than one byte before a backtick stopped the thread that checks, and what it showed last
/// stayed for ever.
#[test]
fn shows_a_message_in_any_letters() {
    let dir = folder("any_letters");
    let path = dir.join("main.sg");
    std::fs::write(&path, "void main() {\n}\n").unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, "const byte[] Logo = embed(\"a`ş `.bin\")\n\nvoid main() {\n    print(Logo.length())\n}\n");
    let found = client.diagnostics(&uri);
    let message = found.first().and_then(|diagnostic| diagnostic.get("message").as_str()).unwrap_or_default().to_string();
    assert!(message.contains("there is no file `a`ş `.bin`"), "{found:?}");
    client.change(&uri, "void main() {\n    print(1)\n}\n");
    assert!(client.diagnostics(&uri).is_empty());
    assert_eq!(client.finish(), 0);
}

/// Texts nested deeper than the parser takes are an error, not the end of the server (1596).
#[test]
fn refuses_texts_nested_too_deep() {
    let dir = folder("nested_too_deep");
    let path = dir.join("main.sg");
    std::fs::write(&path, "void main() {\n}\n").unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut body = "1".to_string();
    for _ in 0..8000 {
        body = format!("$\"{{{body}}}\"");
    }
    let mut client = Client::start();
    client.open(&uri, &format!("void main() {{\n    print({body})\n}}\n"));
    let found = client.diagnostics(&uri);
    let message = found.first().and_then(|diagnostic| diagnostic.get("message").as_str()).unwrap_or_default().to_string();
    assert!(message.contains("nested more than 1000 deep"), "{message}");
    assert_eq!(client.finish(), 0);
}

/// A folder whose links lead back into it is walked once (1596): the server checked it for ever,
/// published nothing and did not end when told.
#[cfg(unix)]
#[test]
fn checks_a_folder_whose_links_go_round() {
    let dir = folder("links_go_round");
    for name in ["a", "b", "c"] {
        std::os::unix::fs::symlink(".", dir.join(name)).unwrap();
    }
    let path = dir.join("main.sg");
    let text = "void main() {\n    var x = Missing()\n}\n";
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    let message = found.first().and_then(|diagnostic| diagnostic.get("message").as_str()).unwrap_or_default().to_string();
    assert!(message.contains("there is no function named `Missing`"), "{message}");
    assert_eq!(client.finish(), 0);
}

/// A line of a header is read only as far as its limit (1596): one without an end was kept
/// whole in memory, however long, and the server waited for its end.
#[test]
fn refuses_a_header_line_without_an_end() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sg")).arg("lsp").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    // More than the limit, and the input left open: the server ends without waiting for more.
    let _ = input.write_all(&vec![b'A'; 100_000]);
    let _ = input.flush();
    let started = std::time::Instant::now();
    let code = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.code();
        }
        if started.elapsed() > std::time::Duration::from_secs(20) {
            let _ = child.kill();
            panic!("the server waited for the end of the line");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    drop(input);
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert_eq!(code, Some(1));
    assert!(err.contains("a line of a header longer than 8192 bytes"), "{err}");
}

#[test]
fn shows_a_use_that_brings_no_name_dimmed() {
    // Choice 2256: with no error, each `use` that brings no name is a hint with the tag
    // `Unnecessary`, which the editor shows dimmed; a name written with its module in front
    // needs no `use`.
    let dir = folder("unused_use");
    for (module, name) in [("tools", "twice"), ("other", "thrice"), ("third", "once")] {
        std::fs::create_dir_all(dir.join(module)).unwrap();
        std::fs::write(dir.join(module).join(format!("{module}.sg")), format!("public int {name}(int x) {{\n    return x\n}}\n")).unwrap();
    }
    let main = dir.join("main.sg");
    let text = "use tools\nuse other\nuse third\n\nvoid main() {\n    print(twice(2))\n    print(third.once(1))\n}\n";
    std::fs::write(&main, text).unwrap();
    let uri = sg::lsp::path_to_uri(&main);
    let mut client = Client::start();
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    let lines: Vec<u64> = found.iter().map(|shown| shown.get("range").get("start").get("line").as_u64().unwrap()).collect();
    assert_eq!(lines, [1, 2], "{found:?}");
    for shown in &found {
        assert_eq!(shown.get("severity").as_u64(), Some(4));
        assert_eq!(shown.get("tags").as_array().iter().map(|tag| tag.as_u64()).collect::<Vec<_>>(), [Some(1)]);
    }
    // While there is an error, it alone is shown: which names are brought is not known then.
    client.change(&uri, "use tools\nuse other\nuse third\n\nvoid main() {\n    print(twice(missing))\n}\n");
    let found = client.diagnostics(&uri);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].get("severity").as_u64(), Some(1));
    // Every `use` brings a name: nothing is shown.
    client.change(&uri, "use tools\nuse other\nuse third\n\nvoid main() {\n    print(twice(2) + thrice(3) + once(1))\n}\n");
    assert!(client.diagnostics(&uri).is_empty());
    assert_eq!(client.finish(), 0);
}

/// The edits of a reply applied to `text`, the last first, as an editor applies them: each
/// range is of the text before any edit.
fn apply_all(text: &str, edits: &[Json]) -> String {
    let mut edits = edits.to_vec();
    edits.sort_by_key(|edit| std::cmp::Reverse(offset(text, edit.get("range").get("start"))));
    edits.iter().fold(text.to_string(), |text, edit| apply(&text, edit))
}

fn format_request(client: &mut Client, uri: &str, range: Option<(u64, u64)>) -> Json {
    let mut params = vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))])), ("options", Json::obj(vec![("tabSize", Json::num(4)), ("insertSpaces", Json::Bool(true))]))];
    let method = match range {
        Some((first, last)) => {
            let at = |line: u64| Json::obj(vec![("line", Json::num(line as f64)), ("character", Json::num(0))]);
            params.push(("range", Json::obj(vec![("start", at(first)), ("end", at(last))])));
            "textDocument/rangeFormatting"
        }
        None => "textDocument/formatting",
    };
    client.request(method, Json::obj(params))
}

#[test]
fn formats_a_file_with_edits_of_whole_lines() {
    // Choices 2462, 2464 and 2468: the edits lay the text out as `sg fmt` does, each of whole lines,
    // none for a line that does not change; the `use` that brings nothing goes once the check
    // has found it, and a range formats only the lines it meets.
    let dir = folder("format");
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("tools").join("tools.sg"), "public int twice(int x) {\n    return x * 2\n}\n").unwrap();
    std::fs::create_dir_all(dir.join("other")).unwrap();
    std::fs::write(dir.join("other").join("other.sg"), "public int thrice(int x) {\n    return x * 3\n}\n").unwrap();
    std::fs::write(dir.join("sg.format"), "indent 2\nremoveUnusedUses yes\n").unwrap();
    let main = dir.join("main.sg");
    let text = "use tools\nuse other\n\nvoid main() {\n        var x=twice(2)\n    print(x)\n\n\n    print(x+1)\n}\n";
    std::fs::write(&main, text).unwrap();
    let uri = sg::lsp::path_to_uri(&main);
    let mut client = Client::start();
    client.open(&uri, text);
    // The check, which finds the `use` that brings nothing.
    assert_eq!(client.diagnostics(&uri).len(), 1);
    let reply = format_request(&mut client, &uri, None);
    let edits = reply.get("result").as_array().to_vec();
    let formatted = apply_all(text, &edits);
    assert_eq!(formatted, "use tools\n\nvoid main() {\n  var x = twice(2)\n  print(x)\n\n  print(x + 1)\n}\n");
    for edit in &edits {
        assert_eq!(edit.get("range").get("start").get("character").as_u64(), Some(0), "{edit:?}");
        assert_eq!(edit.get("range").get("end").get("character").as_u64(), Some(0), "{edit:?}");
    }
    // `void main() {`, `}` and the empty line after the `use` lines are left alone.
    assert!(edits.iter().all(|edit| !matches!(edit.get("range").get("start").get("line").as_u64(), Some(2 | 3 | 9))), "{edits:?}");
    // Only the lines of the range: the line of `var x` alone.
    let reply = format_request(&mut client, &uri, Some((4, 5)));
    assert_eq!(apply_all(text, reply.get("result").as_array()), "use tools\nuse other\n\nvoid main() {\n  var x = twice(2)\n    print(x)\n\n\n    print(x+1)\n}\n");
    // A text that does not parse is an error, and nothing is changed.
    client.change(&uri, "void main() {\n    print(\n}\n");
    let reply = format_request(&mut client, &uri, None);
    assert!(!reply.get("error").is_null(), "{reply:?}");
    assert_eq!(client.finish(), 0);
}

#[test]
fn shows_a_name_against_the_rule_as_a_warning() {
    // Choice 2471: a name written against the naming rule is a warning of `sg fmt` on the name,
    // beside what the check finds; the program still runs.
    let dir = folder("naming");
    let main = dir.join("main.sg");
    let text = "int read_line() {\n    return 1\n}\n\nvoid main() {\n    print(read_line())\n}\n";
    std::fs::write(&main, text).unwrap();
    let uri = sg::lsp::path_to_uri(&main);
    let mut client = Client::start();
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].get("severity").as_u64(), Some(2));
    assert_eq!(found[0].get("source").as_str(), Some("sg fmt"));
    assert_eq!(found[0].get("message").as_str(), Some("the function `read_line` is named `readLine` (camelCase)"));
    let range = found[0].get("range");
    assert_eq!([range.get("start").get("line").as_u64(), range.get("start").get("character").as_u64(), range.get("end").get("character").as_u64()], [Some(0), Some(4), Some(13)]);
    client.change(&uri, "int readLine() {\n    return 1\n}\n\nvoid main() {\n    print(readLine())\n}\n");
    assert!(client.diagnostics(&uri).is_empty());
    assert_eq!(client.finish(), 0);
}

#[test]
fn shows_what_is_wrong_in_sg_format() {
    // Choice 2466: each line of an `sg.format` that is not taken is a warning on that line; the
    // file is no program, and nothing else is shown for it.
    let dir = folder("settings");
    let path = dir.join("sg.format");
    let text = "indent 2\nIndent 3\nsortUses maybe\n";
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    let lines: Vec<u64> = found.iter().map(|shown| shown.get("range").get("start").get("line").as_u64().unwrap()).collect();
    assert_eq!(lines, [1, 2], "{found:?}");
    assert!(found.iter().all(|shown| shown.get("severity").as_u64() == Some(2)));
    assert!(found[0].get("message").as_str().unwrap().contains("`indent`"), "{found:?}");
    client.change(&uri, "indent 2\n");
    assert!(client.diagnostics(&uri).is_empty());
    assert_eq!(client.finish(), 0);
}

/// The server reads no file of a project from its own input (choice 2606): an `sg.project` that is a
/// link to `/dev/stdin` would take the editor's messages, and the server answered nothing more.
/// An `sg.format` larger than `sg fmt` reads is one warning, not one for each line.
#[cfg(unix)]
#[test]
fn reads_no_file_of_a_project_from_its_input() {
    let dir = folder("reads_no_file_of_a_project_from_its_input");
    std::os::unix::fs::symlink("/dev/stdin", dir.join("sg.project")).unwrap();
    let path = dir.join("main.sg");
    let text = "void main() {\n    print(1)\n}\n";
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    let message = found.first().and_then(|diagnostic| diagnostic.get("message").as_str()).unwrap_or_default().to_string();
    assert!(message.contains("sg.project: it is not a file"), "{found:?}");
    let settings = dir.join("sg.format");
    let large = "wrong 1\n".repeat(10_000);
    std::fs::write(&settings, &large).unwrap();
    let settings_uri = sg::lsp::path_to_uri(&settings);
    client.open(&settings_uri, &large);
    let found = client.diagnostics(&settings_uri);
    assert_eq!(found.len(), 1, "{}", found.len());
    assert!(found[0].get("message").as_str().unwrap().contains("it has more than the 64 KB an `sg.format` may have"), "{found:?}");
    client.change(&settings_uri, &"wrong 1\n".repeat(1000));
    assert_eq!(client.diagnostics(&settings_uri).len(), 101);
    assert_eq!(client.finish(), 0);
}

#[test]
fn does_not_dim_a_use_a_test_of_a_module_needs() {
    // The tests of a module read only because the program names it are not checked, so what
    // their `use` brings is not known, and the `use` is not shown as bringing nothing.
    let dir = folder("unused_use_in_test");
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::create_dir_all(dir.join("other")).unwrap();
    std::fs::write(dir.join("other").join("other.sg"), "public int thrice(int x) {\n    return x * 3\n}\n").unwrap();
    std::fs::write(dir.join("tools").join("tools.sg"), "public int twice(int x) {\n    return x * 2\n}\n").unwrap();
    let tests = dir.join("tools").join("tests.sg");
    let text = "use other\n\ntest \"thrice is three times\" {\n    assert(thrice(2) == 6)\n}\n";
    std::fs::write(&tests, text).unwrap();
    std::fs::write(dir.join("main.sg"), "use tools\n\nvoid main() {\n    print(twice(2))\n}\n").unwrap();
    let uri = sg::lsp::path_to_uri(&tests);
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    assert_eq!(client.finish(), 0);
}

/// The mistake of each body is shown at once (choice 2477), each with the fix of its own: the
/// fixes are applied one after another, and the program then compiles.
#[test]
fn shows_the_mistake_of_each_body_and_fixes_each() {
    let dir = folder("several");
    let path = dir.join("prog.sg");
    let uri = sg::lsp::path_to_uri(&path);
    let mut text = "int widen() {\n    long big = 5\n    int small = big + 1\n    return small\n}\n\nstring own(read string name) {\n    return name\n}\n\nint answer() {\n    return 42\n}\n\nvoid main() {\n    answer()\n    print(own(\"ada\"))\n    print(widen())\n}\n".to_string();
    let mut client = Client::start();
    client.open(&uri, &text);
    let found = client.diagnostics(&uri);
    let lines: Vec<u64> = found.iter().map(|each| each.get("range").get("start").get("line").as_u64().unwrap()).collect();
    assert_eq!(lines, [2, 7, 15], "{found:?}");
    assert!(found.iter().all(|each| each.get("severity").as_u64() == Some(1)), "{found:?}");
    // Each has its own fix, on its own lines.
    for each in &found {
        let (edit, edited) = client.fix(&uri, each);
        assert_eq!(edited, uri);
        assert_eq!(edit.get("range").get("start").get("line"), each.get("range").get("start").get("line"), "{each:?}");
    }
    // Fixed one by one, the last first: the others stay shown, and at the end none is left.
    for left in (0..3).rev() {
        let found = client.diagnostics_after(&uri, &text);
        assert_eq!(found.len(), left + 1, "{found:?}");
        let (edit, _) = client.fix(&uri, &found[left]);
        text = apply(&text, &edit);
    }
    client.change(&uri, &text);
    assert!(client.diagnostics(&uri).is_empty(), "{text}");
    std::fs::write(&path, &text).unwrap();
    assert_eq!(checks(&path), Ok(()), "the fixed program\n{text}");
    assert_eq!(client.finish(), 0);
}

/// A name that is not known, with one near it: the editor offers to write the near one as a guess
/// (choice 2525), which is never the action it makes on its own, and the command line tells the
/// same hint as before.
#[test]
fn offers_the_nearest_name_as_a_guess() {
    let dir = folder("guess");
    let path = dir.join("prog.sg");
    let uri = sg::lsp::path_to_uri(&path);
    let text = "struct Point {\n    int x\n    int y\n}\n\nint sum(Point p) {\n    return p.x + p.yy\n}\n\nvoid main() {\n    int total = 2\n    print(totl + sum(Point { x = 1, y = 2 }))\n}\n";
    let mut client = Client::start();
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    assert_eq!(found.len(), 2, "{found:?}");
    let mut fixed = text.to_string();
    for (each, (wrong, near)) in found.iter().zip([("yy", "y"), ("totl", "total")]) {
        let actions = client.actions(&uri, each);
        assert_eq!(actions.len(), 1, "{actions:?}");
        assert_eq!(actions[0].get("title").as_str(), Some(format!("sg: did you mean `{near}`?").as_str()));
        assert!(matches!(actions[0].get("isPreferred"), Json::Bool(false)), "{actions:?}");
        let Json::Obj(changes) = actions[0].get("edit").get("changes").clone() else { panic!("no changes") };
        let edit = changes[0].1.as_array()[0].clone();
        assert_eq!(edit.get("newText").as_str(), Some(near));
        let message = each.get("message").as_str().unwrap();
        assert!(message.ends_with(&format!("hint: `{near}`")), "{message}");
        assert!(message.contains(wrong), "{message}");
        fixed = fixed.replacen(&format!("{wrong} "), &format!("{near} "), 1).replacen(&format!("{wrong}\n"), &format!("{near}\n"), 1);
    }
    client.change(&uri, &fixed);
    assert!(client.diagnostics(&uri).is_empty(), "{fixed}");
    assert_eq!(client.finish(), 0);
}

/// The mistakes of two files of a program are shown from one check, each in its file, the file
/// that is not open in the editor too; and a `use` that brings nothing is not looked for while
/// the program has a mistake.
#[test]
fn shows_the_mistakes_of_each_file() {
    let dir = folder("several_files");
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::create_dir_all(dir.join("spare")).unwrap();
    std::fs::write(dir.join("spare").join("spare.sg"), "public int thrice(int x) {\n    return x * 3\n}\n").unwrap();
    let module = dir.join("tools").join("math.sg");
    std::fs::write(&module, "public int twice(int x) {\n    return x * two\n}\n\npublic int half(int x) {\n    return x / 2\n}\n\npublic int quarter(int x) {\n    return half(half(x)) + \"1\"\n}\n").unwrap();
    let main = dir.join("main.sg");
    let text = "use spare\nuse tools\n\nint sum(int a, int b) {\n    return a + c\n}\n\nvoid main() {\n    print(sum(twice(2), nothing))\n}\n";
    std::fs::write(&main, text).unwrap();
    let (main_uri, module_uri) = (sg::lsp::path_to_uri(&main), sg::lsp::path_to_uri(&module));
    let mut client = Client::start();
    client.open(&main_uri, text);
    let places = |found: &[Json]| -> Vec<(u64, String)> { found.iter().map(|each| (each.get("range").get("start").get("line").as_u64().unwrap(), each.get("message").as_str().unwrap().lines().next().unwrap().to_string())).collect() };
    // The program's file first, as the two are published in the order of their names.
    assert_eq!(places(&client.diagnostics(&main_uri)), [(4, "there is no variable named `c`".to_string()), (8, "there is no variable named `nothing`".to_string())]);
    assert_eq!(places(&client.diagnostics(&module_uri)), [(1, "there is no variable named `two`".to_string()), (9, "operator `+` is not defined for `int` and `string`".to_string())]);
    // With the module put right its mistakes go, and those of the program's file stay.
    client.open(&module_uri, "public int twice(int x) {\n    return x * 2\n}\n");
    assert_eq!(client.diagnostics(&main_uri).len(), 2);
    assert!(client.diagnostics(&module_uri).is_empty());
    // With every body right, the `use` that brings no name is shown dimmed.
    client.change(&main_uri, "use spare\nuse tools\n\nvoid main() {\n    print(twice(2))\n}\n");
    let found = client.diagnostics(&main_uri);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].get("severity").as_u64(), found[0].get("range").get("start").get("line").as_u64()), (Some(4), Some(0)));
    assert_eq!(client.finish(), 0);
}

impl Client {
    /// Writes several messages at once, so that the server has them all before it answers the
    /// first.
    fn write_together(&mut self, messages: &[Json]) {
        let mut bytes = String::new();
        for message in messages {
            let body = message.to_string();
            bytes.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
        }
        self.input.write_all(bytes.as_bytes()).unwrap();
        self.input.flush().unwrap();
    }

    /// The reply to the request `id`, passing over what comes before it.
    fn reply_to(&mut self, id: u64) -> Json {
        loop {
            let message = self.read();
            if message.get("id").as_u64() == Some(id) {
                return message;
            }
        }
    }
}

fn notification(method: &str, params: Json) -> Json {
    Json::obj(vec![("jsonrpc", Json::str("2.0")), ("method", Json::str(method)), ("params", params)])
}

fn changed(uri: &str, version: u32, text: &str) -> Json {
    let doc = Json::obj(vec![("uri", Json::str(uri)), ("version", Json::num(version))]);
    notification("textDocument/didChange", Json::obj(vec![("textDocument", doc), ("contentChanges", Json::Arr(vec![Json::obj(vec![("text", Json::str(text))])]))]))
}

/// A request for the fixes of every line of a file.
fn fixes_asked(id: u64, uri: &str) -> Json {
    let at = |line: u32| Json::obj(vec![("line", Json::num(line)), ("character", Json::num(0))]);
    let params = Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))])), ("range", Json::obj(vec![("start", at(0)), ("end", at(1000))])), ("context", Json::obj(vec![("diagnostics", Json::Arr(vec![]))]))]);
    Json::obj(vec![("jsonrpc", Json::str("2.0")), ("id", Json::num(id as f64)), ("method", Json::str("textDocument/codeAction")), ("params", params)])
}

const RIGHT: &str = "int answer() {\n    return 42\n}\n\nvoid main() {\n    print(answer())\n}\n";
/// A value dropped: a mistake that has a fix.
const DROPPED: &str = "int answer() {\n    return 42\n}\n\nvoid main() {\n    answer()\n}\n";

/// A request answered from a check, asked while a change waits to be checked, is answered of
/// the text the editor has now: the check is done first, and the quiet time is not waited for.
#[test]
fn checks_first_when_a_change_waits() {
    let dir = folder("checks_first");
    let path = dir.join("count.sg");
    std::fs::write(&path, RIGHT).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, RIGHT);
    assert!(client.diagnostics(&uri).is_empty());
    let started = std::time::Instant::now();
    client.write_together(&[changed(&uri, 2, DROPPED), fixes_asked(70, &uri)]);
    let reply = client.reply_to(70);
    let actions = reply.get("result").as_array();
    assert_eq!(actions.len(), 1, "{reply:?}");
    assert!(actions[0].get("title").as_str().unwrap().contains("_ ="), "{reply:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
    assert_eq!(client.finish(), 0);
}

/// A request the editor takes back before the worker starts it is refused as cancelled, and
/// one whose text has changed since it was asked is refused as modified.
///
/// The server reads the next message while the worker checks, and a check of a small program
/// can end first on a busy machine; then the request is answered, as the protocol allows. So
/// each is tried again, up to `TRIES` times, until the refusal is seen, and every other reply
/// must be an answer.
#[test]
fn refuses_what_was_taken_back_and_what_has_changed() {
    const TRIES: u32 = 20;
    let dir = folder("taken_back");
    let path = dir.join("count.sg");
    std::fs::write(&path, RIGHT).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, RIGHT);
    assert!(client.diagnostics(&uri).is_empty());
    let mut version = 1;
    let mut id = 100;
    // The change makes the worker check before it answers; the editor takes the request back
    // meanwhile.
    let mut refused = None;
    for round in 0..TRIES {
        version += 1;
        id += 1;
        let text = if round % 2 == 0 { DROPPED } else { RIGHT };
        let cancel = notification("$/cancelRequest", Json::obj(vec![("id", Json::num(id as f64))]));
        client.write_together(&[changed(&uri, version, text), fixes_asked(id, &uri), cancel]);
        let reply = client.reply_to(id);
        if reply.get("error").get("code") == &Json::num(-32800) {
            refused = Some(id);
            break;
        }
        assert!(matches!(reply.get("result"), Json::Arr(_)), "{reply:?}");
    }
    let refused = refused.unwrap_or_else(|| panic!("no request was refused as taken back in {TRIES} tries"));
    // A change after the request: what it asked about is gone.
    let mut modified = false;
    for _ in 0..TRIES {
        id += 1;
        client.write_together(&[changed(&uri, version + 1, RIGHT), fixes_asked(id, &uri), changed(&uri, version + 2, DROPPED)]);
        version += 2;
        let reply = client.reply_to(id);
        if reply.get("error").get("code") == &Json::num(-32801) {
            modified = true;
            break;
        }
        assert!(matches!(reply.get("result"), Json::Arr(_)), "{reply:?}");
    }
    assert!(modified, "no request was refused as asked of a text that changed in {TRIES} tries");
    // Taking back what was answered, or what was never asked, is nothing.
    client.notify("$/cancelRequest", Json::obj(vec![("id", Json::num(refused as f64))]));
    client.notify("$/cancelRequest", Json::obj(vec![("id", Json::str("never"))]));
    client.write_together(&[fixes_asked(73, &uri)]);
    assert_eq!(client.reply_to(73).get("result").as_array().len(), 1);
    assert_eq!(client.finish(), 0);
}

/// Choice 2481: a program of a folder is read with every module of the folder, also one no
/// file names yet, and with the tests of each of its files.
#[test]
fn reads_every_module_of_the_folder_and_its_tests() {
    let dir = folder("every_module");
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::create_dir_all(dir.join("spare")).unwrap();
    let (spare, tools) = (dir.join("spare").join("later.sg"), dir.join("tools").join("math.sg"));
    // No file names `spare`; the test of `tools` is not the program's own.
    std::fs::write(&spare, "public int thrice(int x) {\n    return x * three\n}\n").unwrap();
    std::fs::write(&tools, "public int twice(int x) {\n    return x * 2\n}\n\ntest \"twice\" {\n    assert(twice(2) == four)\n}\n").unwrap();
    let main = dir.join("main.sg");
    let text = "use tools\n\nvoid main() {\n    print(twice(2))\n}\n";
    std::fs::write(&main, text).unwrap();
    let (main_uri, spare_uri, tools_uri) = (sg::lsp::path_to_uri(&main), sg::lsp::path_to_uri(&spare), sg::lsp::path_to_uri(&tools));
    let mut client = Client::start();
    client.open(&main_uri, text);
    let first = |found: &[Json]| found.first().map(|each| (each.get("range").get("start").get("line").as_u64().unwrap(), each.get("message").as_str().unwrap().lines().next().unwrap().to_string()));
    assert!(client.diagnostics(&main_uri).is_empty());
    assert_eq!(first(&client.diagnostics(&spare_uri)), Some((1, "there is no variable named `three`".to_string())));
    assert_eq!(first(&client.diagnostics(&tools_uri)), Some((5, "there is no variable named `four`".to_string())));
    // A name of a module that was read and is not named has the `use` line as its fix.
    std::fs::write(&spare, "public int thrice(int x) {\n    return x * 3\n}\n").unwrap();
    std::fs::write(&tools, "public int twice(int x) {\n    return x * 2\n}\n").unwrap();
    let found = client.diagnostics_after(&main_uri, "use tools\n\nvoid main() {\n    print(thrice(twice(2)))\n}\n");
    assert_eq!(found.len(), 1, "{found:?}");
    let (edit, _) = client.fix(&main_uri, &found[0]);
    assert_eq!(edit.get("newText").as_str(), Some("use spare\n"));
    assert_eq!(client.finish(), 0);
}

/// A file that is a program of its own by where it lies, and that a program with a file open
/// reads as a module, is checked in that program and not alone: alone it would lack the names
/// of the files beside it.
#[test]
fn a_module_of_an_open_program_is_not_checked_alone() {
    let dir = folder("not_alone");
    std::fs::create_dir_all(dir.join("stock")).unwrap();
    let (items, more) = (dir.join("stock").join("items.sg"), dir.join("stock").join("more.sg"));
    let items_text = "public int count() {\n    return base() + 1\n}\n";
    std::fs::write(&items, items_text).unwrap();
    std::fs::write(&more, "int base() {\n    return 2\n}\n").unwrap();
    let shop = dir.join("shop.sg");
    let shop_text = "use stock\n\nvoid main() {\n    print(count())\n}\n";
    std::fs::write(&shop, shop_text).unwrap();
    let (shop_uri, items_uri) = (sg::lsp::path_to_uri(&shop), sg::lsp::path_to_uri(&items));
    let mut client = Client::start();
    // Alone, the file of the module does not find what the file beside it declares.
    client.open(&items_uri, items_text);
    let found = client.diagnostics(&items_uri);
    assert!(found.len() == 1 && found[0].get("message").as_str().unwrap().contains("`base`"), "{found:?}");
    // With the program that reads it open, it is a part of the program, and right.
    client.open(&shop_uri, shop_text);
    assert!(client.diagnostics(&shop_uri).is_empty());
    assert!(client.diagnostics(&items_uri).is_empty());
    // A mistake in it is shown once, by the program.
    let found = client.diagnostics_after(&items_uri, "public int count() {\n    return base() + one\n}\n");
    assert!(found.len() == 1 && found[0].get("message").as_str().unwrap().contains("`one`"), "{found:?}");
    assert_eq!(client.finish(), 0);
}

/// The place of the `nth` time `word` is written in `text` (counted from 0), `inside` bytes
/// into the word, as the protocol tells a place.
fn place(text: &str, word: &str, nth: usize, inside: usize) -> Json {
    let at = text.match_indices(word).nth(nth).unwrap_or_else(|| panic!("`{word}` is not written {} times", nth + 1)).0 + inside;
    let line = text[..at].matches('\n').count();
    let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    Json::obj(vec![("line", Json::num(line as u32)), ("character", Json::num(text[start..at].encode_utf16().count() as u32))])
}

impl Client {
    /// What the server answers about a place of a file.
    fn asked_at(&mut self, method: &str, uri: &str, place: Json) -> Json {
        let params = Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))])), ("position", place)]);
        let reply = self.request(method, params);
        assert!(reply.get("error").is_null(), "{method}: {reply:?}");
        reply.get("result").clone()
    }

    /// What is shown for the `nth` time `word` is written: the line of SG, and the text of the
    /// range it is shown for. What the comment above the declaration tells is left out.
    fn shown(&mut self, uri: &str, text: &str, word: &str, nth: usize) -> Option<(String, String)> {
        let found = self.asked_at("textDocument/hover", uri, place(text, word, nth, 0));
        let value = found.get("contents").get("value").as_str()?;
        // The line of SG, before what the comment above its declaration tells.
        let line = value.strip_prefix("```sg\n")?.split("\n```").next()?.to_string();
        let range = found.get("range");
        Some((line, text[offset(text, range.get("start"))..offset(text, range.get("end"))].to_string()))
    }

    /// Where the server goes from the `nth` time `word` is written: the file, and the line and
    /// the columns of the name there.
    fn goes(&mut self, method: &str, uri: &str, text: &str, word: &str, nth: usize) -> Option<(String, u64, u64, u64)> {
        let found = self.asked_at(method, uri, place(text, word, nth, 0));
        let (start, end) = (found.get("range").get("start"), found.get("range").get("end"));
        Some((found.get("uri").as_str()?.to_string(), start.get("line").as_u64()?, start.get("character").as_u64()?, end.get("character").as_u64()?))
    }
}

/// A program with one of each kind of name.
const KINDS: &str = "use tools\n\nalias Count = int\n\nconst int Limit = 3\n\nstatic int Base = Limit + 1\n\nstruct Point {\n    int x\n    int y\n\n    int sum(read this) {\n        return this.x + this.y\n    }\n}\n\nunion Shape {\n    Circle(int radius)\n    Empty\n}\n\nint area(read Shape shape) {\n    match shape {\n        Circle(r) => return r * r * Limit\n        Empty => return Base\n    }\n}\n\nvoid main() {\n    var point = Point { x = 1, y = 2 }\n    Count total = point.sum() + twice(2)\n    var shape = Shape.Circle(2)\n    print($\"çö😀 {total} {area(read shape)}\")\n}\n";

/// The folder of `KINDS`, with the module it uses.
fn kinds(name: &str) -> (PathBuf, String, String) {
    let dir = folder(name);
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("tools").join("math.sg"), "public int twice(int x) {\n    return x * 2\n}\n").unwrap();
    std::fs::write(dir.join("main.sg"), KINDS).unwrap();
    (dir.clone(), sg::lsp::path_to_uri(&dir.join("main.sg")), sg::lsp::path_to_uri(&dir.join("tools").join("math.sg")))
}

/// The colours of the names of a file (choice 2546), as `word kind modifiers`, in the order of
/// the text.
fn colours(client: &mut Client, uri: &str, text: &str) -> Vec<String> {
    let reply = client.request("textDocument/semanticTokens/full", Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))]))]));
    assert!(reply.get("error").is_null(), "{reply:?}");
    let legend = client.capabilities.get("semanticTokensProvider").get("legend");
    let types: Vec<&str> = legend.get("tokenTypes").as_array().iter().map(|name| name.as_str().unwrap()).collect();
    let modifiers: Vec<&str> = legend.get("tokenModifiers").as_array().iter().map(|name| name.as_str().unwrap()).collect();
    let data: Vec<u64> = reply.get("result").get("data").as_array().iter().map(|number| number.as_u64().unwrap()).collect();
    assert_eq!(data.len() % 5, 0);
    let (mut line, mut column) = (0, 0);
    let mut shown = Vec::new();
    for token in data.chunks(5) {
        line += token[0];
        column = if token[0] == 0 { column + token[1] } else { token[1] };
        let at = |column: u64| offset(text, &Json::obj(vec![("line", Json::num(line as f64)), ("character", Json::num(column as f64))]));
        let said: Vec<&str> = (0..modifiers.len()).filter(|bit| token[4] & (1 << bit) != 0).map(|bit| modifiers[bit]).collect();
        shown.push(format!("{} {} {}", &text[at(column)..at(column + token[2])], types[token[3] as usize], said.join(",")).trim_end().to_string());
    }
    shown
}

/// The parts of a file that fold (choice 2549), as `first-last kind`.
fn folds(client: &mut Client, uri: &str) -> Vec<String> {
    let reply = client.request("textDocument/foldingRange", Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))]))]));
    assert!(reply.get("error").is_null(), "{reply:?}");
    reply.get("result").as_array().iter().map(|each| format!("{}-{} {}", each.get("startLine").as_u64().unwrap(), each.get("endLine").as_u64().unwrap(), each.get("kind").as_str().unwrap_or("region"))).collect()
}

#[test]
fn colours_the_names_of_a_file() {
    let (_, uri, module_uri) = kinds("colours_the_names_of_a_file");
    let mut client = Client::start();
    let provider = client.capabilities.get("semanticTokensProvider").clone();
    assert_eq!(provider.get("full"), &Json::Bool(true));
    assert_eq!(provider.get("legend").get("tokenTypes").as_array().len(), sg::semantic::TYPES.len());
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    let expected = [
        "tools namespace",
        "Count type declaration",
        "Limit variable declaration,readonly",
        "Base variable declaration,static",
        "Limit variable readonly",
        "Point struct declaration",
        "x property declaration",
        "y property declaration",
        "sum method declaration",
        "x property",
        "y property",
        "Shape enum declaration",
        "Circle enumMember declaration",
        "radius property declaration",
        "Empty enumMember declaration",
        "area function declaration",
        "Shape enum",
        "shape parameter declaration",
        "shape parameter",
        "Circle enumMember",
        "r variable declaration",
        "r variable",
        "r variable",
        "Limit variable readonly",
        "Empty enumMember",
        "Base variable static",
        "main function declaration",
        "point variable declaration",
        "Point struct",
        "x property",
        "y property",
        "Count type",
        "total variable declaration",
        "point variable",
        "sum method",
        "twice function",
        "shape variable declaration",
        "Shape enum",
        "Circle enumMember",
        "print function defaultLibrary",
        "total variable",
        "area function",
        "shape variable",
    ];
    assert_eq!(colours(&mut client, &uri, KINDS), expected);
    // A file of a module that is not open is coloured from the check of the program.
    let module = "public int twice(int x) {\n    return x * 2\n}\n";
    assert_eq!(colours(&mut client, &module_uri, module), ["twice function declaration", "x parameter declaration", "x parameter"]);
    // A line written above everything, with a mistake: what is shown comes from the check that
    // left the wrong declaration out (choice 2523), placed a line down, and every name shown
    // has the colour it had.
    let moved = format!("int broken(\n{KINDS}");
    assert!(!client.diagnostics_after(&uri, &moved).is_empty());
    let shown = colours(&mut client, &uri, &moved);
    assert!(shown.contains(&"Point struct declaration".to_string()) && shown.iter().all(|each| expected.contains(&each.as_str())), "{shown:#?}");
}

#[test]
fn folds_a_file_by_its_tokens() {
    let (_, uri, module_uri) = kinds("folds_a_file_by_its_tokens");
    let mut client = Client::start();
    assert_eq!(client.capabilities.get("foldingRangeProvider"), &Json::Bool(true));
    client.open(&uri, KINDS);
    assert_eq!(folds(&mut client, &uri), ["8-14 region", "12-13 region", "17-19 region", "22-26 region", "23-25 region", "29-33 region"]);
    // A file that is not open is read from the disk.
    assert_eq!(folds(&mut client, &module_uri), ["0-1 region"]);
    // A text with a mistake folds as it is, with no check: `use` lines and comments too.
    let text = "use tools\nuse std\n\n// one\n// two\nvoid main() {\n    var a = (\n        1\n";
    client.change(&uri, text);
    assert_eq!(folds(&mut client, &uri), ["0-1 imports", "3-4 comment"]);
    // No more parts than the editor shows.
    let told = Json::obj(vec![("capabilities", Json::obj(vec![("textDocument", Json::obj(vec![("foldingRange", Json::obj(vec![("rangeLimit", Json::num(2))]))]))]))]);
    let mut limited = Client::start_told(&[], &["lsp"], told);
    limited.open(&uri, KINDS);
    assert_eq!(folds(&mut limited, &uri), ["8-14 region", "12-13 region"]);
}

/// A text with the types the server shows in it (choice 2547) written in, each as `‹type› `
/// where the editor shows it; of a range of lines, when one is given.
fn with_types(client: &mut Client, uri: &str, text: &str, lines: Option<(u64, u64)>) -> String {
    let (first, last) = lines.unwrap_or((0, text.lines().count() as u64));
    let at = |line: u64| Json::obj(vec![("line", Json::num(line as f64)), ("character", Json::num(0))]);
    let range = Json::obj(vec![("start", at(first)), ("end", at(last))]);
    let reply = client.request("textDocument/inlayHint", Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))])), ("range", range)]));
    assert!(reply.get("error").is_null(), "{reply:?}");
    let mut shown = text.to_string();
    let mut hints: Vec<(usize, String)> = reply.get("result").as_array().iter().map(|hint| {
        assert_eq!((hint.get("kind"), hint.get("paddingRight")), (&Json::num(1), &Json::Bool(true)));
        (offset(text, hint.get("position")), hint.get("label").as_str().unwrap().to_string())
    }).collect();
    hints.sort();
    for (at, label) in hints.into_iter().rev() {
        shown.insert_str(at, &format!("‹{label}› "));
    }
    shown
}

#[test]
fn shows_the_types_of_variables() {
    let dir = folder("shows_the_types_of_variables");
    std::fs::create_dir_all(&dir).unwrap();
    let text = "struct Point {\n    int x\n}\n\nint? first(read List<int> xs) {\n    return xs.length() > 0 ? xs[0] : null\n}\n\nvoid main() {\n    var point = Point { x = 1 }\n    int size = 2\n    var  words = List<string>()\n    words.add(\"ö😀\")\n    for word in words {\n        var length = word.length()\n        print($\"{word} {length}\")\n    }\n    for i in 0..size {\n        print(i)\n    }\n    var found = first(read List<int>())\n    print((found ?? 0) + point.x)\n    var message = $\"{size}\"\n    print(message)\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    assert_eq!(client.capabilities.get("inlayHintProvider"), &Json::Bool(true));
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    // After `var` and `for`, and nowhere else: not where a type is written, not after the name
    // of a pattern; not the text `$"..."` makes, which is no type a program writes.
    let expected = text
        .replace("var point", "var ‹Point› point")
        .replace("var  words", "var  ‹List<string>› words")
        .replace("for word", "for ‹string› word")
        .replace("var length", "var ‹nint› length")
        .replace("for i", "for ‹int› i")
        .replace("var found", "var ‹int?› found");
    let shown = with_types(&mut client, &uri, text, None);
    assert_eq!(shown, expected, "{shown}");
    // Of the lines asked for only.
    let lines = with_types(&mut client, &uri, text, Some((13, 15)));
    assert_eq!(lines, text.replace("for word", "for ‹string› word").replace("var length", "var ‹nint› length"));
    // A line written above everything, with a mistake: the types are of the check before,
    // placed a line down.
    let moved = format!("int broken(\n{text}");
    assert!(!client.diagnostics_after(&uri, &moved).is_empty());
    assert_eq!(with_types(&mut client, &uri, &moved, None), format!("int broken(\n{expected}"));
    // A variable whose `var` was taken away since has none.
    let typed = moved.replace("var length = word.length()", "nint length = word.length()");
    client.change(&uri, &typed);
    let shown = with_types(&mut client, &uri, &typed, None);
    assert_eq!(shown, format!("int broken(\n{}", expected.replace("var ‹nint› length", "nint length")));
}

/// The declarations the server finds for a query (choice 2550), as `name kind file`.
fn symbols_for(client: &mut Client, query: &str) -> Vec<String> {
    let reply = client.request("workspace/symbol", Json::obj(vec![("query", Json::str(query))]));
    assert!(reply.get("error").is_null(), "{reply:?}");
    let named = |each: &Json| {
        let uri = each.get("location").get("uri").as_str().unwrap();
        let file = uri.rsplit('/').next().unwrap();
        format!("{} {} {}{}", each.get("name").as_str().unwrap(), each.get("kind").as_u64().unwrap(), file, each.get("containerName").as_str().map(|module| format!(" {module}")).unwrap_or_default())
    };
    reply.get("result").as_array().iter().map(named).collect()
}

#[test]
fn finds_the_declarations_of_every_program() {
    let (_, uri, _) = kinds("finds_the_declarations_of_every_program");
    let mut client = Client::start();
    assert_eq!(client.capabilities.get("workspaceSymbolProvider"), &Json::Bool(true));
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    // Every declaration of the program and its modules, with no parameter and no variable, and
    // nothing of the language's own module for an empty query.
    let mut every = symbols_for(&mut client, "");
    every.sort();
    let expected = ["Base 13 main.sg", "Count 26 main.sg", "Limit 14 main.sg", "Point 23 main.sg", "Point.sum 6 main.sg", "Point.x 8 main.sg", "Point.y 8 main.sg", "Shape 10 main.sg", "Shape.Circle 22 main.sg", "Shape.Circle.radius 8 main.sg", "Shape.Empty 22 main.sg", "area 12 main.sg", "main 12 main.sg", "twice 12 math.sg tools"];
    assert_eq!(every, expected);
    // The letters in their order, whatever their case; a name that starts with them first.
    assert_eq!(symbols_for(&mut client, "PNT"), ["Point 23 main.sg", "Point.x 8 main.sg", "Point.y 8 main.sg", "Point.sum 6 main.sg"]);
    assert_eq!(symbols_for(&mut client, "rad"), ["Shape.Circle.radius 8 main.sg"]);
    // Of a second program open too; and with a query, what the language's own module declares
    // in the files a program reads, in the file written for the editor (choice 2479).
    let other = folder("finds_the_declarations_of_every_program_too");
    let code = "void wait() {\n    var instant = Instant.now()\n    print(instant.elapsed())\n}\n\nvoid main() {\n    wait()\n}\n";
    std::fs::write(other.join("main.sg"), code).unwrap();
    let other_uri = sg::lsp::path_to_uri(&other.join("main.sg"));
    client.open(&other_uri, code);
    assert!(client.diagnostics(&other_uri).is_empty());
    let mut every = symbols_for(&mut client, "");
    every.sort();
    assert!(every.contains(&"wait 12 main.sg".to_string()) && every.len() == expected.len() + 2 && every.iter().all(|each| !each.contains("time.sg")), "{every:?}");
    let std = symbols_for(&mut client, "instant");
    assert!(std.first().is_some_and(|each| each == "Instant 23 time.sg std") && std.contains(&"Instant.elapsed 6 time.sg std".to_string()), "{std:?}");
    assert!(!std.iter().any(|each| each.starts_with("instant ")), "{std:?}");
    // No more than 200.
    assert!(symbols_for(&mut client, "e").len() <= 200);
}

/// A distinct type (choices 2705-2712) is shown as the line that declares it, and a value of
/// one by the name of the type, not by its base: the tree is given to the interpreter with the
/// base on it, and what the server shows is what the checker saw.
#[test]
fn shows_a_distinct_type() {
    const TEXT: &str = "public distinct UserId = long\n\nUserId next(UserId id) {\n    return id + 1\n}\n\nvoid main() {\n    var found = next(5)\n    print(found)\n}\n";
    let dir = folder("shows_a_distinct_type");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.sg"), TEXT).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, TEXT);
    assert!(client.diagnostics(&uri).is_empty());
    let mut shown = |word: &str, nth: usize| client.shown(&uri, TEXT, word, nth).unwrap_or_else(|| panic!("nothing is shown for `{word}` ({nth})")).0;
    assert_eq!(shown("UserId", 0), "public distinct UserId = long");
    assert_eq!(shown("UserId", 1), "public distinct UserId = long");
    assert_eq!(shown("found", 0), "UserId found");
    assert_eq!(shown("found", 1), "UserId found");
    assert_eq!(shown("id +", 0), "UserId id");
    assert_eq!(shown("next", 0), "UserId next(UserId id)");
}

/// A `flags enum` (choices 2715-2724) in the editor: the enum is shown as the line that declares
/// it, a flag where it is written by its name alone too (`All = Read | Write`), and what the
/// language gives the enum (`has`, `isEmpty`, `none`, `fromValue`) is shown, offered after the dot
/// and given its parameters. A flag is renamed everywhere, and the hint of a flag asked for with
/// `&` and of an enum that names no type is an edit.
#[test]
fn shows_and_completes_a_flags_enum() {
    const TEXT: &str = "public flags enum Access : uint {\n    Read\n    Write\n    All = Read | Write\n}\n\nvoid main() {\n    var access = Access.Read | Access.Write\n    print(access.has(Access.Write))\n    print(Access.none().isEmpty())\n    print(Access.fromValue(3) is null)\n}\n";
    let dir = folder("shows_and_completes_a_flags_enum");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.sg"), TEXT).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, TEXT);
    assert!(client.diagnostics(&uri).is_empty());
    let mut shown = |word: &str, nth: usize| client.shown(&uri, TEXT, word, nth).unwrap_or_else(|| panic!("nothing is shown for `{word}` ({nth})")).0;
    assert_eq!(shown("Access", 0), "public flags enum Access");
    assert_eq!(shown("Read", 0), "Access.Read");
    // `All = Read | Write`: the flag written by its name alone, and `Access.Read`.
    assert_eq!(shown("Read", 1), "Access.Read");
    assert_eq!(shown("Read", 2), "Access.Read");
    assert_eq!(shown("access", 0), "Access access");
    assert_eq!(shown("has", 0), "bool has(this, T flags)");
    assert_eq!(shown("isEmpty", 0), "bool isEmpty(this)");
    assert_eq!(shown("none", 0), "T T.none()");
    assert_eq!(shown("fromValue", 0), "T? T.fromValue(N value)");
    // The cursor is the first `|` of a text, so what is asked about stands above the enum.
    let with = |line: &str| format!("void probe(Access access) {{\n    {line}\n}}\n\n{TEXT}");
    assert_eq!(client.offered_names(&uri, &with("var a = access.|")), ["equals", "has", "isEmpty", "replace"]);
    assert_eq!(client.offered_names(&uri, &with("var b = Access.|")), ["All", "Read", "Write", "fromValue", "none"]);
    let parameters = |shown: Option<(Vec<Shown>, u64, u64)>| shown.map(|(signatures, _, _)| signatures);
    assert_eq!(parameters(signatures_at(&mut client, &uri, &with("var c = access.has(|"))), Some(vec![("bool has(this, T flags)".to_string(), vec!["T flags".to_string()])]));
    assert_eq!(parameters(signatures_at(&mut client, &uri, &with("var d = Access.fromValue(|"))), Some(vec![("T? T.fromValue(N value)".to_string(), vec!["N value".to_string()])]));
    client.change(&uri, TEXT);
    assert!(client.diagnostics(&uri).is_empty());
    // A flag renamed is renamed where a flag below it is made of it.
    let edit = client.rename(&uri, TEXT, "Read", 0, "Look").unwrap();
    let texts = make_edit(&edit);
    assert_eq!(texts.len(), 1, "{texts:?}");
    assert!(texts[0].1.contains("    Look\n") && texts[0].1.contains("All = Look | Write") && texts[0].1.contains("Access.Look | Access.Write") && !texts[0].1.contains("Read"), "{texts:?}");
    // The habit from C, with its edit.
    let asked = TEXT.replacen("    print(access.has(Access.Write))\n", "    if access & Access.Write {\n    }\n", 1);
    let found = client.diagnostics_after(&uri, &asked);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].get("message").as_str().unwrap().starts_with("expected `bool`, found `Access`"), "{found:?}");
    assert_eq!(client.fix(&uri, &found[0]).0.get("newText").as_str(), Some("access.has(Access.Write)"));
    // An enum of flags that names no integer type is given one.
    let untyped = TEXT.replacen("Access : uint {", "Access {", 1);
    let found = client.diagnostics_after(&uri, &untyped);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(client.fix(&uri, &found[0]).0.get("newText").as_str(), Some(" : uint"));
}

/// The type under the cursor: of each kind of name, as SG writes the line that declares it.
#[test]
fn shows_what_a_name_is() {
    let (_, uri, _) = kinds("shows_what_a_name_is");
    let mut client = Client::start();
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    let mut shown = |word: &str, nth: usize| client.shown(&uri, KINDS, word, nth).unwrap_or_else(|| panic!("nothing is shown for `{word}` ({nth})")).0;
    // A variable, where it is declared and where it is used; a parameter; `this`.
    assert_eq!(shown("point", 0), "Point point");
    assert_eq!(shown("point", 1), "Point point");
    assert_eq!(shown("shape", 1), "read Shape shape");
    assert_eq!(shown("this", 1), "read Point this");
    // A field after a value and in a value that is built; a method; a function.
    assert_eq!(shown("x +", 0), "int x");
    assert_eq!(shown("x = 1", 0), "int x");
    assert_eq!(shown("sum", 1), "int sum(read this)");
    assert_eq!(shown("area", 0), "int area(read Shape shape)");
    // A struct, an enum, a variant where a value is built and in a pattern, what it carries.
    assert_eq!(shown("Point", 1), "struct Point");
    assert_eq!(shown("Shape", 2), "union Shape");
    assert_eq!(shown("Circle", 2), "Shape.Circle(int radius)");
    assert_eq!(shown("Circle", 1), "Shape.Circle(int radius)");
    assert_eq!(shown("radius", 0), "int radius");
    // An alias, a const, a static, a module, and a function of the module.
    assert_eq!(shown("Count", 1), "alias Count = int");
    assert_eq!(shown("Limit", 2), "const int Limit");
    assert_eq!(shown("Base", 1), "static int Base");
    assert_eq!(shown("tools", 0), "module tools");
    assert_eq!(shown("twice", 0), "public int twice(int x)");
    // Inside the braces of a text, after letters of more than one byte and of two units.
    assert_eq!(shown("total}", 0), "int total");
    assert_eq!(shown("area(read", 0), "int area(read Shape shape)");
    assert_eq!(shown("shape)}", 0), "Shape shape");
    // What is not a name: the type of the smallest expression there.
    assert_eq!(shown("+ twice", 0), "int");
    assert_eq!(shown("2 }", 0), "int");
    // The range shown is the name, and a cursor at either end of a name is on it.
    assert_eq!(client.shown(&uri, KINDS, "sum", 1), Some(("int sum(read this)".to_string(), "sum".to_string())));
    let at_end = client.asked_at("textDocument/hover", &uri, place(KINDS, "sum", 1, 3));
    assert_eq!(at_end.get("contents").get("value").as_str(), Some("```sg\nint sum(read this)\n```"));
    // A word of the language, a place between two lines, a place past the end: nothing.
    assert!(client.asked_at("textDocument/hover", &uri, place(KINDS, "void", 0, 1)).is_null());
    assert!(client.asked_at("textDocument/hover", &uri, place(KINDS, "\n\nalias", 0, 1)).is_null());
    assert!(client.asked_at("textDocument/hover", &uri, Json::obj(vec![("line", Json::num(999)), ("character", Json::num(0))])).is_null());
    assert_eq!(client.finish(), 0);
}

/// Going to where a name is declared, and to where the type of a value is.
#[test]
fn goes_to_where_a_name_is_declared() {
    let (_, uri, module_uri) = kinds("goes_to_a_declaration");
    let mut client = Client::start();
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    // Where each name of the program is declared: the line and the columns of the name there.
    let line_of = |word: &str| (KINDS[..KINDS.find(word).unwrap()].matches('\n').count() as u64, (KINDS.find(word).unwrap() - KINDS[..KINDS.find(word).unwrap()].rfind('\n').map_or(0, |end| end + 1)) as u64);
    let here = |word: &str, name: &str| {
        let (line, column) = line_of(word);
        let column = column + word.find(name).unwrap() as u64;
        Some((uri.clone(), line, column, column + name.len() as u64))
    };
    let mut goes = |word: &str, nth: usize| client.goes("textDocument/definition", &uri, KINDS, word, nth);
    assert_eq!(goes("point", 1), here("var point", "point"));
    assert_eq!(goes("shape", 1), here("Shape shape", "shape"));
    assert_eq!(goes("x +", 0), here("int x", "x"));
    assert_eq!(goes("x = 1", 0), here("int x", "x"));
    assert_eq!(goes("sum", 1), here("int sum", "sum"));
    assert_eq!(goes("area", 1), here("int area", "area"));
    assert_eq!(goes("Point", 1), here("struct Point", "Point"));
    assert_eq!(goes("Shape", 2), here("union Shape", "Shape"));
    assert_eq!(goes("Circle", 2), here("Circle(int radius)", "Circle"));
    assert_eq!(goes("Circle", 1), here("Circle(int radius)", "Circle"));
    assert_eq!(goes("Count", 1), here("alias Count", "Count"));
    assert_eq!(goes("Limit", 2), here("const int Limit", "Limit"));
    assert_eq!(goes("Base", 1), here("static int Base", "Base"));
    assert_eq!(goes("total}", 0), here("Count total", "total"));
    // Into the file of a module, which is not open.
    assert_eq!(goes("twice", 0), Some((module_uri.clone(), 0, 11, 16)));
    // From where a name is declared: to itself. A module, a word of the language: nowhere.
    assert_eq!(goes("point", 0), here("var point", "point"));
    assert_eq!(goes("tools", 0), None);
    assert_eq!(goes("print", 0), None);
    // The type of a value: of a variable, of `this`, of an expression; by its alias when it
    // was written by one; a number has none to go to.
    // Where a name is declared is where it is defined (choice 2522).
    for (word, nth) in [("point", 1), ("x +", 0), ("sum", 1), ("Point", 1), ("Circle", 2), ("Count", 1), ("Limit", 2), ("Base", 1), ("twice", 0), ("tools", 0), ("print", 0)] {
        let defined = client.goes("textDocument/definition", &uri, KINDS, word, nth);
        assert_eq!(client.goes("textDocument/declaration", &uri, KINDS, word, nth), defined, "{word} ({nth})");
    }
    let mut type_of = |word: &str, nth: usize| client.goes("textDocument/typeDefinition", &uri, KINDS, word, nth);
    assert_eq!(type_of("point", 1), here("struct Point", "Point"));
    assert_eq!(type_of("this", 1), here("struct Point", "Point"));
    assert_eq!(type_of("shape)}", 0), here("union Shape", "Shape"));
    assert_eq!(type_of("Shape.Circle(2)", 0), here("union Shape", "Shape"));
    assert_eq!(type_of("total}", 0), here("alias Count", "Count"));
    assert_eq!(type_of("x +", 0), None);
    assert_eq!(client.finish(), 0);
}

/// A function and a type of C are declared, and as far as SG knows defined, by the lines of their
/// `extern` block (choice 2522): both requests go there.
#[test]
fn goes_to_the_extern_line_of_a_function_of_c() {
    let dir = folder("goes_to_the_extern_line");
    let text = "extern {\n    struct FILE\n    int abs(int x)\n    raw FILE tmpfile()\n}\n\nvoid main() {\n    unsafe {\n        print(abs(-3))\n        raw FILE file = tmpfile()\n        print(file == null)\n    }\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    let told = client.diagnostics(&uri);
    assert!(told.is_empty(), "{told:?}");
    for method in ["textDocument/definition", "textDocument/declaration"] {
        assert_eq!(client.goes(method, &uri, text, "abs", 1), Some((uri.clone(), 2, 8, 11)), "{method}");
        assert_eq!(client.goes(method, &uri, text, "tmpfile", 1), Some((uri.clone(), 3, 13, 20)), "{method}");
        assert_eq!(client.goes(method, &uri, text, "FILE", 2), Some((uri.clone(), 1, 11, 15)), "{method}");
    }
    assert_eq!(client.finish(), 0);
}

/// The hover of a declaration tells what the `//` lines right above it say (choice 2476), as
/// they are written: a link, an image or HTML in them shows as text.
#[test]
fn shows_the_comment_above_a_declaration() {
    let dir = folder("shows_the_comment");
    let text = "// A point on the plane.\n// Both count from the top left: `x` to the right.\n//\n// Made by `Point { x = 1, y = 2 }`.\nstruct Point {\n    // How far to the right; *not* below.\n    int x\n\n    int y\n}\n\n// Not this one: an empty line follows.\n\n// Adds `a` and [b](https://example.com) ![i](https://example.com/i.png) <b>bold</b> `open\nint add(int a, int b) {\n    return a + b\n}\n\nvoid main() {\n    // What is written over a variable is not told of it.\n    var p = Point { x = 1, y = 2 }\n    print(add(p.x, p.y))\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    let mut told = |word: &str, nth: usize| {
        let found = client.asked_at("textDocument/hover", &uri, place(text, word, nth, 0));
        found.get("contents").get("value").as_str().unwrap_or_else(|| panic!("nothing is shown for `{word}`")).to_string()
    };
    assert_eq!(told("Point", 2), "```sg\nstruct Point\n```\n\nA point on the plane\\.\nBoth count from the top left\\: `x` to the right\\.\n\nMade by `Point { x = 1, y = 2 }`\\.");
    assert_eq!(told("x, p", 0), "```sg\nint x\n```\n\nHow far to the right\\; \\*not\\* below\\.");
    assert_eq!(told("y))", 0), "```sg\nint y\n```");
    assert_eq!(told("add(p", 0), "```sg\nint add(int a, int b)\n```\n\nAdds `a` and \\[b\\]\\(https\\:\\/\\/example\\.com\\) \\!\\[i\\]\\(https\\:\\/\\/example\\.com\\/i\\.png\\) \\<b\\>bold\\<\\/b\\> \\`open");
    assert_eq!(told("p.x", 0), "```sg\nPoint p\n```");
    assert_eq!(told("main", 0), "```sg\nvoid main()\n```");
    assert_eq!(client.finish(), 0);
}

/// The hover of a declaration shows its example (choice 2806): the body of `test half { ... }`
/// as code under the comment, without the indent the lines share; one with no comment shows the
/// example alone. The name of the test goes to the declaration.
#[test]
fn shows_the_example_of_a_declaration() {
    let dir = folder("shows_the_example");
    let text = "struct Point {\n    int x\n\n    int sum(read this) {\n        return this.x\n    }\n}\n\n// Half of the value.\nint half(int value) {\n    return value / 2\n}\n\ntest half {\n    assert(half(7) == 3)\n\n    if half(1) == 0 {\n        print(\"``` in a text\")\n    }\n}\n\ntest Point.sum { assert(Point { x = 2 }.sum() == 2) }\n\nvoid main() {\n    print(half(Point { x = 4 }.sum()))\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    let mut told = |word: &str, nth: usize| {
        let found = client.asked_at("textDocument/hover", &uri, place(text, word, nth, 0));
        found.get("contents").get("value").as_str().unwrap_or_else(|| panic!("nothing is shown for `{word}`")).to_string()
    };
    let half = "```sg\nint half(int value)\n```\n\nHalf of the value\\.\n\nExample:\n\n````sg\nassert(half(7) == 3)\n\nif half(1) == 0 {\n    print(\"``` in a text\")\n}\n````";
    assert_eq!(told("half(Point", 0), half);
    assert_eq!(told("half {", 0), half);
    assert_eq!(told("sum()))", 0), "```sg\nint sum(read this)\n```\n\nExample:\n\n```sg\nassert(Point { x = 2 }.sum() == 2)\n```");
    assert_eq!(client.goes("textDocument/definition", &uri, text, "half {", 0), Some((uri.clone(), 9, 4, 8)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "sum {", 0), Some((uri.clone(), 3, 8, 11)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "Point.sum", 0), Some((uri.clone(), 0, 7, 12)));
    // The outline shows each test among the declarations, by what is written after `test`.
    let names: Vec<String> = outline(&mut client, &uri, text).iter().map(|line| line.split(':').next().unwrap().to_string()).collect();
    assert_eq!(names, ["0 23 Point", "1 8 x", "1 6 sum", "0 12 half", "0 12 half", "0 12 Point.sum", "0 12 main"]);
    // A rename of the declaration, from its example or from the declaration, renames the name of
    // its example with it (choice 2807).
    for (word, nth, to, written) in [("half {", 0, "halve", "test halve {"), ("sum(read", 0, "total", "test Point.total {"), ("Point.sum", 0, "Spot", "test Spot.sum {")] {
        let edit = client.rename(&uri, text, word, nth, to).unwrap();
        let Json::Obj(changes) = edit.get("changes").clone() else { panic!("no changes: {edit:?}") };
        let renamed = apply_all(text, changes[0].1.as_array());
        assert!(renamed.contains(written), "{renamed}");
        assert!(checks_text(&dir, &renamed), "{renamed}");
    }
    assert_eq!(client.finish(), 0);
}

/// A generic function is shown as it is written, with its type parameters and what each is
/// asked for, once: its copies are no declarations (choices 2827, 2834). A type parameter is
/// followed as a name is: to where it is declared, and renamed in every place, its `where` too.
#[test]
fn follows_the_type_parameters_of_a_generic_function() {
    let dir = folder("follows_the_type_parameters");
    let text = "// The larger of two values.\nT larger<T>(T a, T b) where T : IComparable {\n    T best = a < b ? b : a\n    return best\n}\n\nList<TItem> one<TItem>(TItem item) {\n    var items = List<TItem>()\n    items.add(item)\n    return items\n}\n\nvoid main() {\n    print(larger(1, 2))\n    print(larger<string>(\"a\", \"b\"))\n    print(one(larger(3, 4)))\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    let mut told = |word: &str, nth: usize| {
        let found = client.asked_at("textDocument/hover", &uri, place(text, word, nth, 0));
        found.get("contents").get("value").as_str().unwrap_or_else(|| panic!("nothing is shown for `{word}`")).to_string()
    };
    let larger = "```sg\nT larger<T>(T a, T b) where T : IComparable\n```\n\nThe larger of two values\\.";
    assert_eq!(told("larger(1", 0), larger);
    assert_eq!(told("larger<string>", 0), larger);
    assert_eq!(told("larger<T>", 0), larger);
    assert_eq!(told("T a", 0), "```sg\nT : IComparable\n```");
    assert_eq!(told("T best", 0), "```sg\nT : IComparable\n```");
    assert_eq!(told("best = ", 0), "```sg\nT best\n```");
    assert_eq!(told("TItem item", 0), "```sg\nTItem\n```");
    assert_eq!(told("one(larger", 0), "```sg\nList<TItem> one<TItem>(TItem item)\n```");
    // A type parameter goes to where it is declared, from its `where` too.
    assert_eq!(client.goes("textDocument/definition", &uri, text, "T best", 0), Some((uri.clone(), 1, 9, 10)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "T : IComparable", 0), Some((uri.clone(), 1, 9, 10)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "TItem>()", 0), Some((uri.clone(), 6, 16, 21)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "larger<string>", 0), Some((uri.clone(), 1, 2, 8)));
    // The outline has the function once, and none of its copies.
    let names: Vec<String> = outline(&mut client, &uri, text).iter().map(|line| line.split(':').next().unwrap().to_string()).collect();
    assert_eq!(names, ["0 12 larger", "0 12 one", "0 12 main"]);
    for (word, nth, to, written) in [("T best", 0, "TValue", "TValue larger<TValue>(TValue a, TValue b) where TValue : IComparable {\n    TValue best"), ("TItem item", 0, "T", "List<T> one<T>(T item) {\n    var items = List<T>()"), ("larger<string>", 0, "greater", "print(greater<string>(\"a\", \"b\"))")] {
        let edit = client.rename(&uri, text, word, nth, to).unwrap();
        let Json::Obj(changes) = edit.get("changes").clone() else { panic!("no changes: {edit:?}") };
        let renamed = apply_all(text, changes[0].1.as_array());
        assert!(renamed.contains(written), "{renamed}");
        assert!(checks_text(&dir, &renamed), "{renamed}");
    }
    // Inside the function its type parameters are offered where a name is written, in its head
    // and in its body, and outside it they are not; after `where T :` the interfaces are, alone.
    let offered = client.offered_names(&uri, &text.replacen("    T best = a", "    T| best = a", 1));
    assert!(offered.contains(&"T".to_string()) && !offered.contains(&"TItem".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("(TItem item)", "(TItem item, T| other)", 1));
    assert!(offered.contains(&"TItem".to_string()) && !offered.contains(&"T".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("    print(larger(1, 2))", "    T| x = 1", 1));
    assert!(!offered.contains(&"T".to_string()) && !offered.contains(&"TItem".to_string()), "{offered:?}");
    let interfaces = ["ICopyable", "IClonable", "IEquatable", "IHashable", "IComparable", "IFormattable", "ISendable"];
    assert_eq!(client.offered_names(&uri, &text.replacen("where T : IComparable {", "where T : C| {", 1)), interfaces);
    assert_eq!(client.offered_names(&uri, &text.replacen("where T : IComparable {", "where T : IComparable, | {", 1)), interfaces);
    // A call with its types written shows the function it calls, as one without them does.
    let shown = Some((vec![("T larger<T>(T a, T b) where T : IComparable".to_string(), vec!["T a".to_string(), "T b".to_string()])], 0, 1));
    assert_eq!(signatures_at(&mut client, &uri, &text.replacen("larger<string>(\"a\", \"b\")", "larger<string>(\"a\", |\"b\")", 1)), shown);
    assert_eq!(signatures_at(&mut client, &uri, &text.replacen("larger(1, 2)", "larger(1, |2)", 1)), shown);
    assert_eq!(client.finish(), 0);
}

/// A generic struct (choices 2813 to 2826): its type parameters are followed in its fields and its
/// methods as those of a function are, a value of the struct written with types shows what the
/// struct says, and its members are those of the struct as it is written.
#[test]
fn follows_the_type_parameters_of_a_generic_struct() {
    let dir = folder("follows_the_type_parameters_of_a_struct");
    let text = "// A stack of values.\nstruct Stack<T> where T : IClonable {\n    List<T> items\n\n    Stack<T> create() {\n        return Stack<T> { items = List<T>() }\n    }\n\n    // Puts one on top.\n    void push(ref this, T item) {\n        this.items.add(item)\n    }\n\n    bool has(read this, read T item) where T : IEquatable {\n        return this.items.contains(read item)\n    }\n}\n\nvoid main() {\n    var numbers = Stack<int>.create()\n    numbers.push(1)\n    print(numbers.has(read 1))\n    var names = Stack<string> { items = List<string>() }\n    names.push(\"a\")\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    let mut told = |word: &str, nth: usize| {
        let found = client.asked_at("textDocument/hover", &uri, place(text, word, nth, 0));
        found.get("contents").get("value").as_str().unwrap_or_else(|| panic!("nothing is shown for `{word}`")).to_string()
    };
    let stack = "```sg\nstruct Stack<T>\n```\n\nA stack of values\\.";
    assert_eq!(told("Stack<T> where", 0), stack);
    assert_eq!(told("Stack<int>", 0), stack);
    assert_eq!(told("Stack<string>", 0), stack);
    assert_eq!(told("T> items", 0), "```sg\nT : IClonable\n```");
    assert_eq!(told("T item) {", 0), "```sg\nT : IClonable\n```");
    assert_eq!(told("push(1)", 0), "```sg\nvoid push(ref this, T item)\n```\n\nPuts one on top\\.");
    assert_eq!(told("numbers = ", 0), "```sg\nStack<int> numbers\n```");
    // A type parameter goes to where the struct declares it, from a field, a method and a `where`.
    let declared = Some((uri.clone(), 1, 13, 14));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "T> items", 0), declared);
    assert_eq!(client.goes("textDocument/definition", &uri, text, "T item) {", 0), declared);
    assert_eq!(client.goes("textDocument/definition", &uri, text, "T : IClonable", 0), declared);
    assert_eq!(client.goes("textDocument/definition", &uri, text, "T : IEquatable", 0), declared);
    // A member of the struct written with types is the member of the struct as it is written.
    assert_eq!(client.goes("textDocument/definition", &uri, text, "push(1)", 0), Some((uri.clone(), 9, 9, 13)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "create()\n    numbers", 0), Some((uri.clone(), 4, 13, 19)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "Stack<string>", 0), Some((uri.clone(), 1, 7, 12)));
    // The outline has the struct once, and none of its copies.
    let names: Vec<String> = outline(&mut client, &uri, text).iter().map(|line| line.split(':').next().unwrap().to_string()).collect();
    assert_eq!(names, ["0 23 Stack", "1 8 items", "1 6 create", "1 6 push", "1 6 has", "0 12 main"]);
    // Renamed in the head of the struct, its fields, its methods and their `where`.
    let edit = client.rename(&uri, text, "T item) {", 0, "TItem").unwrap();
    let Json::Obj(changes) = edit.get("changes").clone() else { panic!("no changes: {edit:?}") };
    let renamed = apply_all(text, changes[0].1.as_array());
    assert!(renamed.contains("struct Stack<TItem> where TItem : IClonable {\n    List<TItem> items"), "{renamed}");
    assert!(renamed.contains("bool has(read this, read TItem item) where TItem : IEquatable {"), "{renamed}");
    assert!(!renamed.contains("T>") && checks_text(&dir, &renamed), "{renamed}");
    // Inside the struct its type parameter is offered where a type is written, and not outside
    // it; after the dot of a value of the struct written with types, its members are.
    let offered = client.offered_names(&uri, &text.replacen("    List<T> items", "    List<T> items\n    T| extra", 1));
    assert!(offered.contains(&"T".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("        this.items.add(item)", "        T| other = item", 1));
    assert!(offered.contains(&"T".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("    numbers.push(1)", "    T| x = 1", 1));
    assert!(!offered.contains(&"T".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("    numbers.push(1)", "    numbers.|", 1));
    assert!(offered.contains(&"push".to_string()) && offered.contains(&"has".to_string()) && offered.contains(&"items".to_string()), "{offered:?}");
    // A call of a method shows the method as it is written.
    let shown = Some((vec![("void push(ref this, T item)".to_string(), vec!["T item".to_string()])], 0, 0));
    assert_eq!(signatures_at(&mut client, &uri, &text.replacen("numbers.push(1)", "numbers.push(|1)", 1)), shown);
    assert_eq!(client.finish(), 0);
}

/// A generic union and a method with type parameters of its own (choice 2813) are followed as a
/// generic struct is: the union shown once as it is written, a type parameter of a method
/// declared at the method, a variant of the union written with types the variant as written.
/// An iterator function is shown with its `yield`, where it is declared and at the head of the
/// loop that goes over it; the name of the loop has the type the function gives, and the
/// call goes to the function.
#[test]
fn follows_an_iterator_function_and_the_loop_over_it() {
    let dir = folder("follows_an_iterator_function");
    let text = "// The multiples of 3.\nyield long multiples(read List<long> xs) {\n    for x in read xs {\n        if x % 3 == 0 {\n            yield x\n        }\n    }\n}\n\nstruct Shelf {\n    List<string> titles\n\n    // Each title.\n    yield read string all(read this) {\n        for title in read this.titles {\n            yield title\n        }\n    }\n}\n\nvoid main() {\n    var xs = List<long> { 3, 4 }\n    for found in multiples(read xs) {\n        print(found)\n    }\n    var shelf = Shelf { titles = List<string> { \"Emma\" } }\n    for name in shelf.all() {\n        print(name)\n    }\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    let mut told = |word: &str, nth: usize| {
        let found = client.asked_at("textDocument/hover", &uri, place(text, word, nth, 0));
        found.get("contents").get("value").as_str().unwrap_or_else(|| panic!("nothing is shown for `{word}`")).to_string()
    };
    let multiples = "```sg\nyield long multiples(read List<long> xs)\n```\n\nThe multiples of 3\\.";
    assert_eq!(told("multiples(read List", 0), multiples);
    assert_eq!(told("multiples(read xs)", 0), multiples);
    assert_eq!(told("all()", 0), "```sg\nyield read string all(read this)\n```\n\nEach title\\.");
    assert_eq!(told("found in", 0), "```sg\nlong found\n```");
    assert_eq!(told("name in", 0), "```sg\nread string name\n```");
    assert_eq!(client.goes("textDocument/definition", &uri, text, "multiples(read xs)", 0), Some((uri.clone(), 1, 11, 20)));
}

/// `for title in read shelf` over a type that has `readItems` (choice 2882): the loop is the
/// call of the method, which the program did not write. The name of the loop has the type of
/// an item, the value is shown as the variable it is, and the loop is no use of the method's
/// name. The method is not renamed: the language calls it by its name.
#[test]
fn a_for_over_a_type_goes_over_its_items_method() {
    let dir = folder("a_for_over_a_type");
    let text = "struct Shelf {\n    List<string> titles\n\n    // Each title.\n    yield read string readItems(read this) {\n        for title in read this.titles {\n            yield title\n        }\n    }\n}\n\nvoid show(read Shelf lent) {\n    for each in lent {\n        print(each)\n    }\n}\n\nvoid odd(read Shelf readItems) {\n    for last in readItems {\n        print(last)\n    }\n}\n\nvoid main() {\n    var shelf = Shelf { titles = List<string> { \"Emma\" } }\n    for name in read shelf {\n        print(name)\n    }\n    for again in shelf.readItems() {\n        print(again)\n    }\n    show(read shelf)\n    odd(read shelf)\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    let mut told = |word: &str, nth: usize| {
        let found = client.asked_at("textDocument/hover", &uri, place(text, word, nth, 0));
        found.get("contents").get("value").as_str().unwrap_or_else(|| panic!("nothing is shown for `{word}`")).to_string()
    };
    assert_eq!(told("name in", 0), "```sg\nread string name\n```");
    assert_eq!(told("each in", 0), "```sg\nread string each\n```");
    assert_eq!(told("shelf {", 0), "```sg\nShelf shelf\n```");
    assert_eq!(told("lent {", 0), "```sg\nread Shelf lent\n```");
    assert_eq!(told("readItems()", 0), "```sg\nyield read string readItems(read this)\n```\n\nEach title\\.");
    // A variable that has the name of the method is the variable, at the head of the loop too.
    assert_eq!(told("readItems {", 0), "```sg\nread Shelf readItems\n```");
    let at = |word: &str, name: &str| {
        let start = text.find(word).unwrap() + word.find(name).unwrap();
        let line = text[..start].matches('\n').count() as u64;
        let column = (start - text[..start].rfind('\n').map_or(0, |end| end + 1)) as u64;
        (uri.clone(), line, column, column + name.len() as u64)
    };
    // The uses of the method are where its name is written.
    assert_eq!(client.places("textDocument/references", &uri, text, "readItems(read this)", 0, true), vec![at("readItems(read this)", "readItems"), at("shelf.readItems()", "readItems")]);
    // And of the variable, each place it is written, the head of the loop among them.
    assert_eq!(client.places("textDocument/references", &uri, text, "shelf =", 0, true), vec![at("shelf =", "shelf"), at("read shelf {", "shelf"), at("shelf.readItems()", "shelf"), at("show(read shelf)", "shelf"), at("odd(read shelf)", "shelf")]);
    assert!(client.rename(&uri, text, "readItems(read this)", 0, "titlesOf").unwrap_err().contains("calls `readItems`"));
    assert_eq!(client.finish(), 0);
}

/// Only an interface is named with `I` and a capital letter (choice 2899): a type and a type
/// parameter are not renamed to such a name, a function and a field are, and a type is renamed
/// to a name whose `I` is followed by a small letter. The quick fix of the error writes the
/// name without its `I`.
#[test]
fn a_type_is_not_renamed_to_the_name_of_an_interface() {
    let dir = folder("a_type_named_as_an_interface");
    let text = "struct Shape {\n    int sides\n}\n\nenum Kind : IFormattable {\n    Round\n}\n\nalias Shapes = List<Shape>\n\nTItem first<TItem>(TItem item) {\n    return item\n}\n\nint count(read Shapes shapes) {\n    return (int)shapes.length()\n}\n\nvoid main() {\n    Shapes shapes = List<Shape> { Shape { sides = 3 } }\n    print(count(read shapes))\n    print(first(Kind.Round))\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    for (word, to) in [("Shape {", "IShape"), ("Kind :", "IKind"), ("Shapes =", "IShapes"), ("TItem first", "IItem"), ("Shape {", "IP")] {
        let why = client.rename(&uri, text, word, 0, to).unwrap_err();
        assert!(why.contains("is named as an interface is"), "{word} to {to}: {why}");
    }
    assert!(client.rename(&uri, text, "Shape {", 0, "Icon").is_ok());
    assert!(client.rename(&uri, text, "count(read Shapes", 0, "ICount").is_ok());
    assert!(client.rename(&uri, text, "sides\n", 0, "ISides").is_ok());
    // The error of a type named so offers the name without its `I`.
    let wrong = text.replace("Shape", "IShape");
    client.change(&uri, &wrong);
    let found = client.diagnostics(&uri);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].get("message").as_str().unwrap().contains("`IShape` is named as an interface is"));
    assert_eq!(client.finish(), 0);
}

#[test]
fn follows_the_type_parameters_of_a_generic_union_and_of_a_method() {
    let dir = folder("follows_the_type_parameters_of_a_union");
    let text = "// A value, or none.\nunion Option<T> where T : IClonable {\n    Some(T value)\n    None\n\n    // What it holds, changed.\n    Option<U> then<U>(this, Func<T, U> change) where U : IClonable {\n        match this {\n            Some(value) => { return Option<U>.Some(change(value)) }\n            None => { return Option<U>.None }\n        }\n    }\n}\n\nstruct Box {\n    int value\n\n    // One of the two.\n    U pick<U>(read this, U first, U second) {\n        U kept = first\n        return kept\n    }\n}\n\nstring text(int n) {\n    return \"n\"\n}\n\nvoid main() {\n    var some = Option.Some(1)\n    var none = Option<int>.None\n    var shown = some.then(text)\n    var box = Box { value = 1 }\n    print(box.pick<long>(1, 2))\n    print(box.pick(\"a\", \"b\"))\n    print(none is None)\n    print(shown is None)\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    let mut told = |word: &str, nth: usize| {
        let found = client.asked_at("textDocument/hover", &uri, place(text, word, nth, 0));
        found.get("contents").get("value").as_str().unwrap_or_else(|| panic!("nothing is shown for `{word}`")).to_string()
    };
    let option = "```sg\nunion Option<T>\n```\n\nA value\\, or none\\.";
    assert_eq!(told("Option<T> where", 0), option);
    assert_eq!(told("Option<int>", 0), option);
    assert_eq!(told("Option.Some(1)", 0), option);
    assert_eq!(told("T value", 0), "```sg\nT : IClonable\n```");
    assert_eq!(told("U> then", 0), "```sg\nU : IClonable\n```");
    assert_eq!(told("U>.None", 0), "```sg\nU : IClonable\n```");
    assert_eq!(told("U kept", 0), "```sg\nU\n```");
    assert_eq!(told("then(text)", 0), "```sg\nOption<U> then<U>(this, Func<T, U> change) where U : IClonable\n```\n\nWhat it holds\\, changed\\.");
    assert_eq!(told("pick<long>", 0), "```sg\nU pick<U>(read this, U first, U second)\n```\n\nOne of the two\\.");
    assert_eq!(told("pick(\"a\"", 0), "```sg\nU pick<U>(read this, U first, U second)\n```\n\nOne of the two\\.");
    assert_eq!(told("some = ", 0), "```sg\nOption<int> some\n```");
    assert_eq!(told("shown = ", 0), "```sg\nOption<string> shown\n```");
    // A type parameter goes to where it is declared: that of the union, that of the method.
    assert_eq!(client.goes("textDocument/definition", &uri, text, "T value", 0), Some((uri.clone(), 1, 13, 14)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "T, U> change", 0), Some((uri.clone(), 1, 13, 14)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "U> change", 0), Some((uri.clone(), 6, 19, 20)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "U : IClonable", 0), Some((uri.clone(), 6, 19, 20)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "U kept", 0), Some((uri.clone(), 18, 11, 12)));
    // A variant and a method of the union written with types are those of the union as written.
    assert_eq!(client.goes("textDocument/definition", &uri, text, "None\n    var shown", 0), Some((uri.clone(), 3, 4, 8)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "Some(1)", 0), Some((uri.clone(), 2, 4, 8)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "then(text)", 0), Some((uri.clone(), 6, 14, 18)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "pick<long>", 0), Some((uri.clone(), 18, 6, 10)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "Option<int>", 0), Some((uri.clone(), 1, 6, 12)));
    // The outline has the union and each method once, and none of their copies.
    let names: Vec<String> = outline(&mut client, &uri, text).iter().map(|line| line.split(':').next().unwrap().to_string()).collect();
    assert_eq!(names, ["0 10 Option", "1 22 Some", "2 8 value", "1 22 None", "1 6 then", "0 23 Box", "1 8 value", "1 6 pick", "0 12 text", "0 12 main"]);
    // Renamed in the head of the method, its parameters, its `where` and its body.
    let edit = client.rename(&uri, text, "U kept", 0, "TItem").unwrap();
    let Json::Obj(changes) = edit.get("changes").clone() else { panic!("no changes: {edit:?}") };
    let renamed = apply_all(text, changes[0].1.as_array());
    assert!(renamed.contains("TItem pick<TItem>(read this, TItem first, TItem second) {\n        TItem kept = first"), "{renamed}");
    assert!(renamed.contains("Option<U> then<U>(this, Func<T, U> change) where U : IClonable {") && checks_text(&dir, &renamed), "{renamed}");
    // Inside a method its own type parameter is offered where a type is written, beside that of
    // its type, and not in another method; after the dot of a union written with its types, its
    // variants and its functions are.
    let offered = client.offered_names(&uri, &text.replacen("        match this {", "        U| other = 1\n        match this {", 1));
    assert!(offered.contains(&"U".to_string()) && offered.contains(&"T".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("        U kept = first", "        U| kept = first", 1));
    assert!(offered.contains(&"U".to_string()) && !offered.contains(&"T".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("    var box = Box", "    U| x = 1\n    var box = Box", 1));
    assert!(!offered.contains(&"U".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("Option<int>.None", "Option<int>.|", 1));
    assert_eq!(offered, ["None", "Some"]);
    let offered = client.offered_names(&uri, &text.replacen("    print(box.pick(\"a\", \"b\"))", "    box.|", 1));
    assert!(offered.contains(&"pick".to_string()) && offered.contains(&"value".to_string()), "{offered:?}");
    // A call of a method shows the method as it is written, with its types written or found.
    let shown = Some((vec![("U pick<U>(read this, U first, U second)".to_string(), vec!["U first".to_string(), "U second".to_string()])], 0, 1));
    assert_eq!(signatures_at(&mut client, &uri, &text.replacen("box.pick<long>(1, 2)", "box.pick<long>(1, |2)", 1)), shown);
    assert_eq!(signatures_at(&mut client, &uri, &text.replacen("box.pick(\"a\", \"b\")", "box.pick(\"a\", |\"b\")", 1)), shown);
    assert_eq!(client.finish(), 0);
}

/// What a `where` gives a value of a type parameter by name (choices 2820, 2842) is shown with its
/// row of the library, and offered after the dot when the `where` asks for its interface.
#[test]
fn offers_what_a_where_gives_by_name() {
    let dir = folder("offers_what_a_where_gives");
    let text = "int order<T>(read T a, read T b) where T : IComparable, IEquatable {\n    if a.equals(read b) {\n        return 0\n    }\n    return a.compare(read b)\n}\n\nT copy<T>(read T a) where T : IClonable {\n    return a.clone()\n}\n\nint pass<T>(read T a) {\n    return 1\n}\n\nvoid main() {\n    print(order(read 1, read 2))\n    print(copy(read \"a\"))\n    print(pass(read 1))\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    let mut told = |word: &str| {
        let found = client.asked_at("textDocument/hover", &uri, place(text, word, 0, 0));
        found.get("contents").get("value").as_str().unwrap_or_else(|| panic!("nothing is shown for `{word}`")).to_string()
    };
    let library = "[`type parameter` in the library](https://sg-lang.org/library/types#a-value-of-a-type-parameter)";
    assert_eq!(told("compare(read b)"), format!("```sg\nint compare(read this, read T other)\n```\n\nWith IComparable\\: what \\< is short for\\, negative when this one comes first\\, 0 when they are equal\n\n{library}"));
    assert!(told("equals(read b)").starts_with("```sg\nbool equals(read this, read T other)\n```\n\nWith IEquatable"), "{}", told("equals(read b)"));
    assert!(told("clone()").starts_with("```sg\nT clone(read this)\n```\n\nWith IClonable or ICopyable"), "{}", told("clone()"));
    let by_name = |offered: &[String]| ["clone", "equals", "compare"].map(|name| offered.contains(&name.to_string()));
    let offered = client.offered_names(&uri, &text.replacen("    return a.compare(read b)", "    return a.|", 1));
    assert_eq!(by_name(&offered), [false, true, true], "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("    return a.clone()", "    return a.|", 1));
    assert_eq!(by_name(&offered), [true, false, false], "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("    return 1", "    return a.|", 1));
    assert_eq!(by_name(&offered), [false, false, false], "{offered:?}");
    assert_eq!(client.finish(), 0);
}

/// Whether a text, written as the `main.sg` of a folder of its own beside `dir`, checks with its
/// tests.
fn checks_text(dir: &Path, text: &str) -> bool {
    let other = dir.with_extension("renamed");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("main.sg"), text).unwrap();
    let sg = env!("CARGO_BIN_EXE_sg");
    std::process::Command::new(sg).arg("test").arg(other.join("main.sg")).output().is_ok_and(|out| out.status.success())
}

/// The hover of a member of the language's own tells its row of the library (choice 2480): the
/// signature, what it does, and the page that tells of it.
#[test]
fn shows_a_member_of_the_language() {
    let dir = folder("shows_a_member_of_the_language");
    let text = "void main() {\n    var items = List<int>()\n    items.add(1)\n    var parsed = int.parse(\"12\")\n    print(items.length() + (parsed is Ok(value) ? value : 0))\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    let mut told = |word: &str| {
        let found = client.asked_at("textDocument/hover", &uri, place(text, word, 0, 0));
        found.get("contents").get("value").as_str().unwrap_or_else(|| panic!("nothing is shown for `{word}`")).to_string()
    };
    assert_eq!(told("add"), "```sg\nvoid add(ref this, T item)\n```\n\nAdds the item at the end\n\n[`List` in the library](https://sg-lang.org/library/collections#listt)");
    assert_eq!(told("length"), "```sg\nnint length(read this)\n```\n\nThe number of items\n\n[`List` in the library](https://sg-lang.org/library/collections#listt)");
    let parse = told("parse(");
    assert!(parse.starts_with("```sg\nResult<T, NumberError> T.parse(read string text)\n```\n\nthe number the text writes"), "{parse}");
    assert_eq!(client.finish(), 0);
}

/// The outline of a file, each symbol as `depth kind name: range | selection`, where `range` is
/// the text the symbol reaches over with its line ends written `⏎`, and `selection` its name.
fn outline(client: &mut Client, uri: &str, text: &str) -> Vec<String> {
    fn walk(each: &Json, text: &str, depth: usize, into: &mut Vec<String>) {
        let span = |range: &Json| &text[offset(text, range.get("start"))..offset(text, range.get("end"))];
        let (whole, name) = (span(each.get("range")), span(each.get("selectionRange")));
        let kind = each.get("kind").as_u64().unwrap();
        into.push(format!("{depth} {kind} {}: {} | {name}", each.get("name").as_str().unwrap(), whole.replace('\n', "⏎")));
        assert_eq!(each.get("name").as_str(), Some(name), "the name is the text of the selection");
        for child in each.get("children").as_array() {
            walk(child, text, depth + 1, into);
        }
    }
    let reply = client.request("textDocument/documentSymbol", Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))]))]));
    assert!(reply.get("error").is_null(), "{reply:?}");
    let mut found = Vec::new();
    for each in reply.get("result").as_array() {
        walk(each, text, 0, &mut found);
    }
    found
}

/// The outline of a file: what it declares, in the order it is written, each type with its
/// members inside it, each reaching from its first word to its last character.
#[test]
fn outlines_what_a_file_declares() {
    let (_, uri, module_uri) = kinds("outlines_a_file");
    let mut client = Client::start();
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    let sum = "int sum(read this) {⏎        return this.x + this.y⏎    }";
    let point = format!("struct Point {{⏎    int x⏎    int y⏎⏎    {sum}⏎}}");
    let shape = "union Shape {⏎    Circle(int radius)⏎    Empty⏎}";
    let area = "int area(read Shape shape) {⏎    match shape {⏎        Circle(r) => return r * r * Limit⏎        Empty => return Base⏎    }⏎}";
    let main = &KINDS[KINDS.find("void main").unwrap()..KINDS.len() - 1].replace('\n', "⏎");
    let expected = vec![
        "0 26 Count: alias Count = int | Count".to_string(),
        "0 14 Limit: const int Limit = 3 | Limit".to_string(),
        "0 13 Base: static int Base = Limit + 1 | Base".to_string(),
        format!("0 23 Point: {point} | Point"),
        "1 8 x: int x | x".to_string(),
        "1 8 y: int y | y".to_string(),
        format!("1 6 sum: {sum} | sum"),
        format!("0 10 Shape: {shape} | Shape"),
        "1 22 Circle: Circle(int radius) | Circle".to_string(),
        "2 8 radius: radius | radius".to_string(),
        "1 22 Empty: Empty | Empty".to_string(),
        format!("0 12 area: {area} | area"),
        format!("0 12 main: {main} | main"),
    ];
    assert_eq!(outline(&mut client, &uri, KINDS), expected);
    // A file of a module that is not open is outlined from the check of the program; its
    // `public` is part of what it declares.
    let module = "public int twice(int x) {\n    return x * 2\n}\n";
    assert_eq!(outline(&mut client, &module_uri, module), vec!["0 12 twice: public int twice(int x) {⏎    return x * 2⏎} | twice".to_string()]);
    // A line written in a body that does not parse: the file is read to its end (choice 2517),
    // and the body reaches over the line, and over what it holds.
    let grown = KINDS.replace("        return this.x + this.y\n", "        var z = (\n        return this.x + this.y\n");
    assert!(!client.diagnostics_after(&uri, &grown).is_empty());
    let new_sum = "int sum(read this) {⏎        var z = (⏎        return this.x + this.y⏎    }";
    let grown_expected: Vec<String> = expected.iter().map(|line| line.replace(sum, new_sum)).collect();
    assert_eq!(outline(&mut client, &uri, &grown), grown_expected);
    // A name changed since: its declaration is left out until a check knows it again.
    let renamed = KINDS.replace("int area(read Shape shape)", "int areas(read Shape shape");
    assert!(!client.diagnostics_after(&uri, &renamed).is_empty());
    let without: Vec<String> = expected.iter().filter(|line| !line.starts_with("0 12 area:")).cloned().collect();
    assert_eq!(outline(&mut client, &uri, &renamed), without);
    assert_eq!(client.finish(), 0);
}

/// A file whose syntax is wrong in several places (choices 2516-2520): the first mistake of each
/// declaration and method is told, and the outline is that of the text as it is now, a function
/// written since the last check that read included.
#[test]
fn outlines_a_file_that_does_not_read() {
    let (_, uri, _) = kinds("outlines_a_file_that_does_not_read");
    let mut client = Client::start();
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    let broken = KINDS
        .replace("        return this.x + this.y\n", "        return this.x +\n")
        .replace("Circle(r) => return r * r * Limit", "Circle(r) => return (r * r * Limit")
        .replace("void main() {", "int added() {\n    return 1\n}\n\nvoid main() {");
    let told = client.diagnostics_after(&uri, &broken);
    let lines: Vec<u64> = told.iter().map(|diagnostic| diagnostic.get("range").get("start").get("line").as_u64().unwrap()).collect();
    assert_eq!(lines, [14, 24], "{told:?}");
    let names: Vec<String> = outline(&mut client, &uri, &broken).iter().map(|line| {
        let (depth, rest) = line.split_once(' ').unwrap();
        let name = rest.split_once(' ').unwrap().1.split(':').next().unwrap();
        format!("{depth} {name}")
    }).collect();
    assert_eq!(names, ["0 Count", "0 Limit", "0 Base", "0 Point", "1 x", "1 y", "1 sum", "0 Shape", "1 Circle", "2 radius", "1 Empty", "0 area", "0 added", "0 main"]);
    assert_eq!(client.finish(), 0);
}

/// The index outlives a mistake in a body, a mistake in a declaration (choice 2523), a mistake
/// no declaration is checked past, and a text that has changed since it was made: there a name is
/// answered where its text and the text beside it are as they were, at the place it has now
/// (choice 2484).
#[test]
fn answers_beside_a_mistake_and_after_a_change() {
    let (_, uri, _) = kinds("answers_after_a_change");
    let mut client = Client::start();
    // A mistake in the last body: what comes before it in that body, and every other body, is known.
    let wrong = KINDS.replace("    print($", "    print(missing)\n    print($");
    client.open(&uri, &wrong);
    assert_eq!(client.diagnostics(&uri).len(), 1);
    assert_eq!(client.shown(&uri, &wrong, "point", 1).map(|shown| shown.0).as_deref(), Some("Point point"));
    assert_eq!(client.shown(&uri, &wrong, "sum", 0).map(|shown| shown.0).as_deref(), Some("int sum(read this)"));
    // What follows the mistake in its body was not read.
    assert_eq!(client.shown(&uri, &wrong, "total}", 0), None);
    // The text is right again, and then a declaration is wrong at the top: it is told, and the
    // program is checked again without it (choice 2523). A name written since is known.
    assert!(client.diagnostics_after(&uri, KINDS).is_empty());
    let declared = KINDS.replace("point.sum()", "points.sum()").replace("var point", "var points").replacen("use tools\n\n", "use tools\n\nvoid broken(Missing m) {\n}\n\n", 1);
    assert_eq!(client.diagnostics_after(&uri, &declared).len(), 1);
    assert_eq!(client.shown(&uri, &declared, "points", 1), Some(("Point points".to_string(), "points".to_string())));
    assert_eq!(client.shown(&uri, &declared, "broken", 0), None);
    // A file `embed` names is missing: nothing is checked, and the names below it are answered
    // from the last check, where they are now.
    assert!(client.diagnostics_after(&uri, KINDS).is_empty());
    let head = "use tools\n\nconst byte[] Missing = embed(\"missing.txt\")\n\n";
    let broken = KINDS.replacen("use tools\n\n", head, 1);
    assert_eq!(client.diagnostics_after(&uri, &broken).len(), 1);
    assert_eq!(client.shown(&uri, &broken, "point", 1), Some(("Point point".to_string(), "point".to_string())));
    let found = client.goes("textDocument/definition", &uri, &broken, "sum", 1);
    assert_eq!(found.map(|(_, line, column, _)| (line, column)), Some((14, 8)));
    // In what changed, and at a name that touches it, nothing is answered.
    assert_eq!(client.shown(&uri, &broken, "Missing", 0), None);
    let touched = KINDS.replace("point.sum()", "points.sum()").replace("var point", "var points").replacen("use tools\n\n", head, 1);
    assert_eq!(client.diagnostics_after(&uri, &touched).len(), 1);
    assert_eq!(client.shown(&uri, &touched, "points", 1), None);
    // A mistake in the syntax leaves the rest to be checked (choice 2520): a name written since
    // is answered from the check of this text. The `use` line after the broken head is a
    // mistake of its own.
    let unread = format!("int broken( {{\n\n{}", touched.replacen(head, "use tools\n\n", 1));
    assert_eq!(client.diagnostics_after(&uri, &unread).len(), 2);
    assert_eq!(client.shown(&uri, &unread, "points", 1), Some(("Point points".to_string(), "points".to_string())));
    assert_eq!(client.finish(), 0);
}

/// A name of a package goes to the file of the package: one of a folder beside the program
/// (`local`), and one of the cache.
#[test]
fn goes_into_the_file_of_a_package() {
    let dir = folder("goes_into_a_package");
    let (cache, program, beside) = (dir.join("cache"), dir.join("program"), dir.join("utf"));
    std::fs::create_dir_all(&program).unwrap();
    std::fs::create_dir_all(&beside).unwrap();
    std::fs::write(beside.join("sg.project"), "package example.com/bob/utf\n").unwrap();
    std::fs::write(beside.join("utf.sg"), "public int one() {\n    return 1\n}\n").unwrap();
    let (library, line) = cached(&cache, "example.com/bo/zlib", "zlib", "public struct Level {\n    public int value\n}\n\npublic Level seven() {\n    return Level { value = 7 }\n}\n");
    std::fs::write(program.join("sg.lock"), &line).unwrap();
    std::fs::write(program.join("sg.project"), "require utf example.com/bob/utf 1.0.0\nlocal utf ../utf\nrequire zlib example.com/bo/zlib 1.0.0\n").unwrap();
    let main = program.join("main.sg");
    let text = "use utf\nuse zlib\n\nvoid main() {\n    var level = seven()\n    print(one() + level.value)\n}\n";
    std::fs::write(&main, text).unwrap();
    let uri = sg::lsp::path_to_uri(&main);
    let mut client = Client::start_with(&[("SG_CACHE", &cache)]);
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(client.shown(&uri, text, "one", 0).map(|shown| shown.0).as_deref(), Some("public int one()"));
    assert_eq!(client.shown(&uri, text, "seven", 0).map(|shown| shown.0).as_deref(), Some("public zlib.Level seven()"));
    let local = std::fs::canonicalize(beside.join("utf.sg")).unwrap();
    let found = client.goes("textDocument/definition", &uri, text, "one", 0).expect("the function of the package beside");
    assert_eq!((sg::lsp::uri_to_path(&found.0).map(|path| std::fs::canonicalize(path).unwrap()), found.1, found.2), (Some(local), 0, 11));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "seven", 0), Some((sg::lsp::path_to_uri(&library), 4, 13, 18)));
    assert_eq!(client.goes("textDocument/definition", &uri, text, "value", 0), Some((sg::lsp::path_to_uri(&library), 1, 15, 20)));
    assert_eq!(client.goes("textDocument/typeDefinition", &uri, text, "level", 1), Some((sg::lsp::path_to_uri(&library), 0, 14, 19)));
    assert_eq!(client.finish(), 0);
}

/// A file of a package opened with no program that uses it is checked with its package: the
/// files beside it and the modules they use, not the programs of its tests (choice 2511). With
/// a program that uses it open, it is checked as that program uses it.
#[test]
fn checks_a_file_of_a_package_with_its_package() {
    let dir = folder("checks_with_its_package");
    let (program, package) = (dir.join("program"), dir.join("utf"));
    for folder in [&program, &package.join("tests"), &package.join("extra")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(package.join("sg.project"), "package example.com/bob/utf\n").unwrap();
    let utf = "public int one() {\n    return twice(1) - 1\n}\n";
    std::fs::write(package.join("utf.sg"), utf).unwrap();
    std::fs::write(package.join("helpers.sg"), "int twice(int x) {\n    return x * 2\n}\n").unwrap();
    // A test of the package is a program of its own, with its own `main`: not one of its modules.
    std::fs::write(package.join("tests").join("ok_one.sg"), "use utf\n\nvoid main() {\n    print(one())\n}\n").unwrap();
    let utf_path = std::fs::canonicalize(package.join("utf.sg")).unwrap();
    let utf_uri = sg::lsp::path_to_uri(&utf_path);
    let mut client = Client::start();
    client.open(&utf_uri, utf);
    let found = client.diagnostics(&utf_uri);
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(client.shown(&utf_uri, utf, "twice", 0).map(|shown| shown.0).as_deref(), Some("int twice(int x)"));
    let helpers = sg::lsp::path_to_uri(&std::fs::canonicalize(package.join("helpers.sg")).unwrap());
    assert_eq!(client.goes("textDocument/definition", &utf_uri, utf, "twice", 0), Some((helpers, 0, 4, 9)));
    // A mistake in it is shown, in its place.
    let wrong = utf.replace("twice(1)", "twice(\"1\")");
    assert_eq!(client.diagnostics_after(&utf_uri, &wrong).len(), 1);
    assert!(client.diagnostics_after(&utf_uri, utf).is_empty());
    // A program that uses it is opened: both are checked together, and nothing is wrong.
    std::fs::write(program.join("sg.project"), "require utf example.com/bob/utf 1.0.0\nlocal utf ../utf\n").unwrap();
    let main = std::fs::canonicalize(&program).unwrap().join("main.sg");
    let text = "use utf\n\nvoid main() {\n    print(one())\n}\n";
    std::fs::write(&main, text).unwrap();
    let main_uri = sg::lsp::path_to_uri(&main);
    client.open(&main_uri, text);
    let mut seen = std::collections::HashMap::new();
    while !seen.contains_key(&main_uri) {
        let message = client.read();
        if message.get("method").as_str() == Some("textDocument/publishDiagnostics") {
            seen.insert(message.get("params").get("uri").as_str().unwrap().to_string(), message.get("params").get("diagnostics").as_array().len());
        }
    }
    assert_eq!(seen.get(&main_uri), Some(&0), "{seen:?}");
    assert_eq!(seen.get(&utf_uri).copied().unwrap_or(0), 0, "{seen:?}");
    assert_eq!(client.finish(), 0);
}

/// A package in the cache, put there by hand as `sg` keeps one: the folder of its files, and
/// its line of the lock.
fn cached(cache: &Path, address: &str, name: &str, code: &str) -> (PathBuf, String) {
    let sum = format!("sha256-{}", "0".repeat(64));
    let (before, last) = address.rsplit_once('/').unwrap();
    let folder = cache.join(before).join(format!("{last}@1.0.0")).join(&sum);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("sg.project"), format!("package {address}\n")).unwrap();
    std::fs::write(folder.join(format!("{name}.sg")), code).unwrap();
    (folder.join(format!("{name}.sg")), format!("{address} 1.0.0 {sum}\n"))
}

/// A file of a package in the cache is no program, whoever opens it, and nothing is shown in
/// it: what is wrong there is shown in the program's file, with a link to where it lies.
#[test]
fn shows_nothing_in_a_file_of_the_cache() {
    let dir = folder("cache_file");
    let cache = dir.join("cache");
    let program = dir.join("program");
    std::fs::create_dir_all(&program).unwrap();
    // A name against the naming rule, and `unsafe`: alone, the file would be told of both.
    let code = "public int get_seven() {\n    var cells = Memory.allocate<int>(1)\n    var seen = 0\n    unsafe {\n        cells[0] = 7\n        seen = cells[0]\n        Memory.free(cells)\n    }\n    return seen\n}\n";
    let (library, line) = cached(&cache, "example.com/bo/zlib", "zlib", code);
    std::fs::write(program.join("sg.lock"), &line).unwrap();
    std::fs::write(program.join("sg.project"), "require zlib example.com/bo/zlib 1.0.0 unsafe\n").unwrap();
    let main = program.join("main.sg");
    let text = "use zlib\n\nvoid main() {\n    print(get_seven())\n}\n";
    std::fs::write(&main, text).unwrap();
    let (main_uri, library_uri) = (sg::lsp::path_to_uri(&main), sg::lsp::path_to_uri(&library));
    let mut client = Client::start_with(&[("SG_CACHE", &cache)]);
    // Everything the server says until it has shown the program's file.
    let said_until_main = |client: &mut Client| loop {
        let message = client.read();
        let uri = message.get("params").get("uri").as_str().unwrap_or_default().to_string();
        assert_ne!(uri, library_uri, "nothing is shown in a file of the cache: {message:?}");
        if uri == main_uri {
            return message.get("params").get("diagnostics").as_array().to_vec();
        }
    };
    // Opened alone, and checked by itself before the program is opened.
    client.open(&library_uri, code);
    std::thread::sleep(std::time::Duration::from_millis(900));
    client.open(&main_uri, text);
    let found = said_until_main(&mut client);
    assert!(found.is_empty(), "{found:?}");
    // The program no longer allows the package its `unsafe`: the mistake lies in the package's
    // file, and is shown at the top of the program's, with the place as a link.
    std::fs::write(program.join("sg.project"), "require zlib example.com/bo/zlib 1.0.0\n").unwrap();
    client.change(&main_uri, text);
    let found = said_until_main(&mut client);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].get("message").as_str().unwrap().contains("`unsafe` is in the package example.com/bo/zlib"), "{found:?}");
    assert_eq!(found[0].get("range").get("start").get("line").as_u64(), Some(0));
    let related = found[0].get("relatedInformation").as_array();
    assert_eq!(related.len(), 1, "{found:?}");
    assert_eq!(related[0].get("location").get("uri").as_str(), Some(library_uri.as_str()));
    assert_eq!(related[0].get("location").get("range").get("start").get("line").as_u64(), Some(3));
    assert_eq!(client.finish(), 0);
}

/// Every folder under `dir` made writable again, so that a run can clear what an earlier one
/// left: the cache seals what it keeps. On Windows nothing is to be done: `remove_dir_all`
/// removes a read-only file there.
fn unsealed(dir: &Path) {
    #[cfg(not(unix))]
    let _ = dir;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut folders = vec![dir.to_path_buf()];
        while let Some(folder) = folders.pop() {
            let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755));
            if let Ok(read) = std::fs::read_dir(&folder) {
                folders.extend(read.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()));
            }
        }
    }
}

/// A name of the language's own module is gone to in its file, which is written into the cache
/// for the editor, read only, under the SHA-256 of the texts (choice 2479). Opened there, the
/// file shows nothing and is answered about as the one the check read.
#[test]
fn goes_into_the_language_own_module() {
    let earlier = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lsp").join("std_on_disk");
    unsealed(&earlier);
    let dir = folder("std_on_disk");
    let cache = dir.join("cache");
    let main = dir.join("main.sg");
    let text = "void main() {\n    print(Path.join(\"logs\", \"today.txt\"))\n}\n";
    std::fs::write(&main, text).unwrap();
    let uri = sg::lsp::path_to_uri(&main);
    let mut client = Client::start_with(&[("SG_CACHE", &cache)]);
    client.open(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    // A hover writes nothing.
    assert!(client.shown(&uri, text, "join", 0).is_some());
    assert!(!cache.join("std").exists(), "a hover wrote the files");
    let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("std").join("path.sg")).unwrap();
    let (line, column) = {
        let at = source.find("public string join(").unwrap() + "public string ".len();
        (source[..at].matches('\n').count() as u64, (at - source[..at].rfind('\n').map_or(0, |end| end + 1)) as u64)
    };
    // The method and the type, in the file of the module.
    let found = client.goes("textDocument/definition", &uri, text, "join", 0).expect("the method of the module");
    let path = sg::lsp::uri_to_path(&found.0).unwrap();
    assert_eq!((found.1, found.2, found.3), (line, column, column + 4));
    assert_eq!(path.file_name().and_then(|name| name.to_str()), Some("path.sg"));
    let folder_of_std = path.parent().unwrap().to_path_buf();
    // On Windows the cache is named verbatim, `\\?\D:\...`, and the editor gets it without that.
    assert_eq!(folder_of_std.parent(), Some(sg::lsp::without_verbatim(&cache).join("std").as_path()));
    assert!(folder_of_std.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("sha256-") && name.len() == 7 + 64));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
    let struct_at = source.find("public struct Path").unwrap() + "public struct ".len();
    let struct_line = source[..struct_at].matches('\n').count() as u64;
    assert_eq!(client.goes("textDocument/definition", &uri, text, "Path", 0).map(|found| (found.0, found.1)), Some((found.0.clone(), struct_line)));
    // Every file of the module is there, and a second going-to writes nothing again.
    let names: std::collections::HashSet<String> = std::fs::read_dir(&folder_of_std).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    assert!(["time.sg", "files.sg", "path.sg", "process.sg", "log.sg"].iter().all(|name| names.contains(*name)), "{names:?}");
    assert_eq!(std::fs::read_dir(cache.join("std")).unwrap().count(), 1);
    assert_eq!(client.goes("textDocument/definition", &uri, text, "join", 0).map(|found| found.0), Some(found.0.clone()));
    // Opened in the editor, the file of the module shows nothing, and is answered about.
    let std_uri = found.0.clone();
    client.open(&std_uri, &source);
    client.change(&uri, &text.replace("today", "now"));
    loop {
        let message = client.read();
        let about = message.get("params").get("uri").as_str().unwrap_or_default().to_string();
        assert_ne!(about, std_uri, "nothing is shown in a file of the language's own module: {message:?}");
        if about == uri {
            break;
        }
    }
    let shown = client.shown(&std_uri, &source, "join(read", 0).map(|shown| shown.0);
    assert!(shown.as_deref().is_some_and(|line| line.contains("join(read string first, read string second)")), "{shown:?}");
    assert_eq!(client.finish(), 0);
    unsealed(&dir);
}

/// The sources of the language's own module, opened from the repository of SG, are checked as
/// the module (choice 2512): what only the module may call (`System`, `Clock`, `Entropy`) and
/// what its files keep to it are allowed, a name is gone to in the file beside that declares it,
/// and a mistake written there is shown there. A folder named `std` that does not hold the
/// module is read as any other.
#[test]
fn checks_the_sources_of_the_language_own_module_as_the_module() {
    let std_sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("std");
    let uri_of = |name: &str| sg::lsp::path_to_uri(&std_sources.join(name));
    let text_of = |name: &str| std::fs::read_to_string(std_sources.join(name)).unwrap();
    let mut client = Client::start();
    let mut names: Vec<String> = std::fs::read_dir(&std_sources).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.ends_with(".sg")).collect();
    names.sort();
    assert!(names.len() >= 14, "{names:?}");
    for name in &names {
        client.open(&uri_of(name), &text_of(name));
        let found = client.diagnostics(&uri_of(name));
        assert!(found.is_empty(), "{name}: {found:?}");
    }
    let (log, time) = (text_of("log.sg"), text_of("time.sg"));
    let declared = time.find("long floorDivide(").unwrap() + "long ".len();
    let found = client.goes("textDocument/definition", &uri_of("log.sg"), &log, "floorDivide", 0).expect("the function in time.sg");
    assert_eq!((found.0, found.1), (uri_of("time.sg"), time[..declared].matches('\n').count() as u64));
    let signals = text_of("signals.sg");
    let broken = format!("{signals}\nvoid broken() {{\n    int count = \"many\"\n}}\n");
    let found = client.diagnostics_after(&uri_of("signals.sg"), &broken);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].get("range").get("start").get("line").as_u64(), Some(signals.matches('\n').count() as u64 + 2));
    assert_eq!(client.finish(), 0);

    let other = folder("std_elsewhere").join("std");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("signals.sg"), &signals).unwrap();
    let uri = sg::lsp::path_to_uri(&other.join("signals.sg"));
    let mut client = Client::start();
    client.open(&uri, &signals);
    assert!(client.diagnostics(&uri).iter().any(|found| found.get("message").as_str().is_some_and(|message| message.contains("`System`"))));
    assert_eq!(client.finish(), 0);
}

impl Client {
    /// The places the server gives for the `nth` time `word` is written: each file, and the
    /// line and the columns there.
    fn places(&mut self, method: &str, uri: &str, text: &str, word: &str, nth: usize, with_declaration: bool) -> Vec<(String, u64, u64, u64)> {
        let mut params = vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))])), ("position", place(text, word, nth, 0))];
        params.push(("context", Json::obj(vec![("includeDeclaration", Json::Bool(with_declaration))])));
        let reply = self.request(method, Json::obj(params));
        assert!(reply.get("error").is_null(), "{method}: {reply:?}");
        let mut found: Vec<(String, u64, u64, u64)> = reply
            .get("result")
            .as_array()
            .iter()
            .map(|place| {
                let (start, end) = (place.get("range").get("start"), place.get("range").get("end"));
                (place.get("uri").as_str().unwrap_or(uri).to_string(), start.get("line").as_u64().unwrap(), start.get("character").as_u64().unwrap(), end.get("character").as_u64().unwrap())
            })
            .collect();
        found.sort();
        found
    }

    /// Asks to rename the `nth` time `word` is written to `to`: the edit, or why not.
    fn rename(&mut self, uri: &str, text: &str, word: &str, nth: usize, to: &str) -> Result<Json, String> {
        let params = Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))])), ("position", place(text, word, nth, 0)), ("newName", Json::str(to))]);
        let reply = self.request("textDocument/rename", params);
        match reply.get("error").is_null() {
            true => Ok(reply.get("result").clone()),
            false => Err(reply.get("error").get("message").as_str().unwrap_or("").to_string()),
        }
    }

    /// The code actions on the lines of `diagnostic`.
    fn actions(&mut self, uri: &str, diagnostic: &Json) -> Vec<Json> {
        let params = Json::obj(vec![
            ("textDocument", Json::obj(vec![("uri", Json::str(uri))])),
            ("range", diagnostic.get("range").clone()),
            ("context", Json::obj(vec![("diagnostics", Json::Arr(vec![diagnostic.clone()]))])),
        ]);
        let reply = self.request("textDocument/codeAction", params);
        reply.get("result").as_array().to_vec()
    }
}

/// Makes the edits of a rename in the files they name, on the disk, and gives each file's new
/// text by its URI.
fn make_edit(edit: &Json) -> Vec<(String, String)> {
    let Json::Obj(changes) = edit.get("changes").clone() else { panic!("no changes: {edit:?}") };
    changes
        .into_iter()
        .map(|(uri, edits)| {
            let path = sg::lsp::uri_to_path(&uri).unwrap();
            let text = apply_all(&std::fs::read_to_string(&path).unwrap(), edits.as_array());
            std::fs::write(&path, &text).unwrap();
            (uri, text)
        })
        .collect()
}

/// The places a name is written with the meaning it has, across the files of the program, and
/// in the file the cursor is in.
#[test]
fn finds_every_place_a_name_is_written() {
    let (_, uri, module_uri) = kinds("finds_every_place");
    let mut client = Client::start();
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    let line_column = |word: &str, nth: usize| {
        let at = KINDS.match_indices(word).nth(nth).unwrap().0;
        (KINDS[..at].matches('\n').count() as u64, (at - KINDS[..at].rfind('\n').map_or(0, |end| end + 1)) as u64)
    };
    let at = |word: &str, nth: usize, name: &str| {
        let (line, column) = line_column(word, nth);
        let column = column + word.find(name).unwrap() as u64;
        (uri.clone(), line, column, column + name.len() as u64)
    };
    // A variable, from where it is used: where it is declared and each use.
    assert_eq!(client.places("textDocument/references", &uri, KINDS, "point", 1, true), vec![at("var point", 0, "point"), at("point.sum", 0, "point")]);
    // Without the declaration.
    assert_eq!(client.places("textDocument/references", &uri, KINDS, "point", 0, false), vec![at("point.sum", 0, "point")]);
    // A const, a field written after a value and in a value that is built.
    assert_eq!(client.places("textDocument/references", &uri, KINDS, "Limit", 0, true), vec![at("Limit = 3", 0, "Limit"), at("Limit + 1", 0, "Limit"), at("Limit\n", 0, "Limit")]);
    assert_eq!(client.places("textDocument/references", &uri, KINDS, "x +", 0, true), vec![at("int x", 0, "x"), at("x +", 0, "x"), at("x = 1", 0, "x")]);
    // A function of a module: its declaration in the module's file, which is not open.
    assert_eq!(client.places("textDocument/references", &uri, KINDS, "twice", 0, true), vec![at("twice", 0, "twice"), (module_uri.clone(), 0, 11, 16)]);
    assert_eq!(client.places("textDocument/references", &uri, KINDS, "twice", 0, false), vec![at("twice", 0, "twice")]);
    // A variant where a value is built and in a pattern; a module.
    assert_eq!(client.places("textDocument/references", &uri, KINDS, "Circle", 2, true), vec![at("Circle(int", 0, "Circle"), at("Circle(r)", 0, "Circle"), at("Circle(2)", 0, "Circle")]);
    assert_eq!(client.places("textDocument/references", &uri, KINDS, "tools", 0, true), vec![at("tools", 0, "tools")]);
    // The places in the file, to be shown alike.
    assert_eq!(client.places("textDocument/documentHighlight", &uri, KINDS, "Limit", 1, true), vec![at("Limit = 3", 0, "Limit"), at("Limit + 1", 0, "Limit"), at("Limit\n", 0, "Limit")]);
    // A word of the language, a place with no name: nothing.
    assert!(client.places("textDocument/references", &uri, KINDS, "void", 0, true).is_empty());
    assert!(client.places("textDocument/documentHighlight", &uri, KINDS, "= 3", 0, true).is_empty());
    assert_eq!(client.finish(), 0);
}

/// A rename edits every place the program writes the name, also in a file that is not open,
/// and leaves a program that checks (choice 2482).
#[test]
fn renames_a_name_everywhere_the_program_writes_it() {
    let (dir, uri, module_uri) = kinds("renames_a_name");
    let mut client = Client::start();
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    // What is renamed, and how it is written now.
    let params = Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(&uri))])), ("position", place(KINDS, "Limit", 2, 2))]);
    let prepared = client.request("textDocument/prepareRename", params).get("result").clone();
    assert_eq!(prepared.get("placeholder").as_str(), Some("Limit"));
    assert_eq!(&KINDS[offset(KINDS, prepared.get("range").get("start"))..offset(KINDS, prepared.get("range").get("end"))], "Limit");
    // A function of a module, from where it is used: both files are edited.
    let edit = client.rename(&uri, KINDS, "twice", 0, "double").unwrap();
    let texts = make_edit(&edit);
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts.iter().any(|(edited, text)| *edited == module_uri && text.starts_with("public int double(int x)")), "{texts:?}");
    let renamed = texts.iter().find(|(edited, _)| *edited == uri).unwrap().1.clone();
    assert!(renamed.contains("+ double(2)") && !renamed.contains("twice"), "{renamed}");
    assert_eq!(checks(&dir), Ok(()));
    // A field, a variant, a parameter, a type: each checks after.
    client.change(&uri, &renamed);
    assert!(client.diagnostics(&uri).is_empty());
    let mut text = renamed;
    for (word, nth, to) in [("x +", 0, "across"), ("Circle", 0, "Round"), ("shape", 0, "form"), ("Point", 0, "Spot"), ("Count", 0, "Number"), ("r)", 0, "radius")] {
        let edit = client.rename(&uri, &text, word, nth, to).unwrap_or_else(|why| panic!("`{word}` to `{to}`: {why}"));
        text = make_edit(&edit).into_iter().find(|(edited, _)| *edited == uri).unwrap().1;
        assert_eq!(checks(&dir), Ok(()), "`{word}` to `{to}`:\n{text}");
        client.change(&uri, &text);
        assert!(client.diagnostics(&uri).is_empty(), "`{word}` to `{to}`");
    }
    assert!(text.contains("struct Spot {\n    int across") && text.contains("this.across + this.y") && text.contains("Spot { across = 1"), "{text}");
    assert!(text.contains("Round(radius) => return radius * radius") && text.contains("read Shape form") && text.contains("Number total"), "{text}");
    // A name another already has where it is used, or that is no name: refused with why.
    let refused = |client: &mut Client, word: &str, nth: usize, to: &str| client.rename(&uri, &text, word, nth, to).expect_err(&format!("`{word}` to `{to}` is refused"));
    assert!(refused(&mut client, "Limit", 0, "Base").contains("would not check"));
    assert!(refused(&mut client, "point", 0, "total").contains("would not check"));
    assert!(refused(&mut client, "point", 0, "return").contains("not a name"));
    assert!(refused(&mut client, "point", 0, "two words").contains("not a name"));
    // What the program does not declare, or that is called by its name.
    assert!(client.rename(&uri, &text, "print", 0, "show").is_err());
    assert!(refused(&mut client, "tools", 0, "helpers").contains("module"));
    assert!(refused(&mut client, "this.across", 0, "self").contains("`this`"));
    assert!(refused(&mut client, "main", 0, "start").contains("`main`"));
    // A program with a mistake is not renamed.
    let wrong = text.replace("print($", "print(missing, $");
    client.change(&uri, &wrong);
    assert!(!client.diagnostics(&uri).is_empty());
    assert!(client.rename(&uri, &wrong, "point", 0, "spot").unwrap_err().contains("mistake"));
    assert_eq!(client.finish(), 0);
}

/// What C knows by its name, and the methods the language calls by theirs, are not renamed.
#[test]
fn does_not_rename_what_is_called_by_its_name() {
    let dir = folder("does_not_rename_c");
    let text = "extern {\n    nuint strlen(read CString text)\n}\n\nstruct Version : IComparable {\n    int number\n\n    int compare(read this, read Version other) {\n        return this.number - other.number\n    }\n\n    int next(read this) {\n        return this.number + 1\n    }\n}\n\nvoid main() {\n    var one = Version { number = 1 }\n    var two = Version { number = 2 }\n    print(one.next())\n    print(one < two)\n}\n";
    let path = dir.join("main.sg");
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, text);
    assert_eq!(client.diagnostics(&uri), Vec::<Json>::new());
    assert!(client.rename(&uri, text, "strlen", 0, "length").unwrap_err().contains("C"));
    assert!(client.rename(&uri, text, "compare", 0, "order").unwrap_err().contains("calls `compare`"));
    assert!(client.rename(&uri, text, "next", 0, "equals").unwrap_err().contains("calls a method named `equals`"));
    assert!(client.rename(&uri, text, "next", 0, "readItems").unwrap_err().contains("calls a method named `readItems`"));
    assert!(client.rename(&uri, text, "next", 0, "following").is_ok());
    assert_eq!(client.finish(), 0);
}

/// The name of an item of a tuple is renamed where the type is written and where `.name` reads
/// it; a variable `var (q, r)` takes apart keeps its own name (choice 2775).
#[test]
fn renames_the_name_of_an_item_of_a_tuple() {
    let dir = folder("renames_a_tuple_item");
    let text = "(int quotient, int remainder) divide(int a, int b) {\n    return (a / b, a % b)\n}\n\nvoid main() {\n    (int quotient, int remainder) r = divide(7, 2)\n    print(r.quotient)\n    var (quotient, remainder) = divide(9, 4)\n    print(quotient + remainder)\n    var pair = (1, 2)\n    print(pair.0)\n}\n";
    let path = dir.join("main.sg");
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, text);
    assert_eq!(client.diagnostics(&uri), Vec::<Json>::new());
    // From where the item is read: both places that write the type, and the read.
    let at = |word: &str, nth: usize, name: &str| {
        let at = text.match_indices(word).nth(nth).unwrap().0 + word.find(name).unwrap();
        (uri.clone(), text[..at].matches('\n').count() as u64, (at - text[..at].rfind('\n').map_or(0, |end| end + 1)) as u64, (at - text[..at].rfind('\n').map_or(0, |end| end + 1) + name.len()) as u64)
    };
    assert_eq!(client.places("textDocument/references", &uri, text, "quotient)", 0, true), vec![at("int quotient", 0, "quotient"), at("int quotient", 1, "quotient"), at("r.quotient", 0, "quotient")]);
    let edit = client.rename(&uri, text, "quotient)", 0, "whole").unwrap();
    let renamed = make_edit(&edit).into_iter().find(|(edited, _)| *edited == uri).unwrap().1;
    assert_eq!(renamed.matches("int whole, int remainder").count(), 2, "{renamed}");
    assert!(renamed.contains("print(r.whole)") && renamed.contains("var (quotient, remainder) = divide(9, 4)") && renamed.contains("print(quotient + remainder)"), "{renamed}");
    assert_eq!(checks(&dir), Ok(()), "{renamed}");
    // From where the type is written, to a name the other item has: refused, with why.
    client.change(&uri, &renamed);
    assert!(client.diagnostics(&uri).is_empty());
    assert!(client.rename(&uri, &renamed, "remainder) ", 0, "whole").unwrap_err().contains("would not check"));
    assert!(client.rename(&uri, &renamed, "remainder) ", 1, "rest").is_ok());
    assert_eq!(client.finish(), 0);
}

/// A distinct type in a vector and in the cast of one to an array (choice 2790) is renamed
/// there too.
#[test]
fn renames_a_distinct_type_in_a_vector() {
    let dir = folder("renames_a_distinct_in_a_vector");
    let text = "distinct Cents = int\n\nvoid main() {\n    var v = (vector Cents[4])Cents[4](5)\n    var items = (Cents[4])v\n    print(items[0])\n}\n";
    let path = dir.join("main.sg");
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, text);
    assert_eq!(client.diagnostics(&uri), Vec::<Json>::new());
    let edit = client.rename(&uri, text, "Cents = int", 0, "Pennies").unwrap();
    let renamed = make_edit(&edit).into_iter().find(|(edited, _)| *edited == uri).unwrap().1;
    assert!(!renamed.contains("Cents") && renamed.contains("(Pennies[4])v"), "{renamed}");
    assert_eq!(checks(&dir), Ok(()), "{renamed}");
    assert_eq!(client.finish(), 0);
}

/// A flag written by the name of its enum inside the enum (choice 2784): the enum and the flag
/// are renamed there too, and the program still checks.
#[test]
fn renames_a_flag_written_by_the_name_of_its_enum() {
    let dir = folder("renames_a_flag_by_its_enum");
    let text = "flags enum Access : uint {\n    Read\n    Write\n    Both = Access.Read | Access.Write\n}\n\nvoid main() {\n    print(Access.Both.has(Access.Read))\n}\n";
    let path = dir.join("main.sg");
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, text);
    assert_eq!(client.diagnostics(&uri), Vec::<Json>::new());
    let edit = client.rename(&uri, text, "Access.Read", 0, "Rights").unwrap();
    let renamed = make_edit(&edit).into_iter().find(|(edited, _)| *edited == uri).unwrap().1;
    assert!(renamed.contains("Both = Rights.Read | Rights.Write") && !renamed.contains("Access"), "{renamed}");
    assert_eq!(checks(&dir), Ok(()), "{renamed}");
    client.change(&uri, &renamed);
    assert!(client.diagnostics(&uri).is_empty());
    let edit = client.rename(&uri, &renamed, "Read |", 0, "Look").unwrap();
    let renamed = make_edit(&edit).into_iter().find(|(edited, _)| *edited == uri).unwrap().1;
    assert!(renamed.contains("    Look\n") && renamed.contains("Both = Rights.Look | Rights.Write") && renamed.contains("has(Rights.Look)"), "{renamed}");
    assert_eq!(checks(&dir), Ok(()), "{renamed}");
    assert_eq!(client.finish(), 0);
}

/// A name against the naming rule has a fix that renames it as the rule writes it, everywhere
/// the program writes it; the file and the program have one that renames every such name, and
/// leaves out a name whose rename would not check (choice 2485).
#[test]
fn renames_a_name_against_the_naming_rule() {
    let dir = folder("renames_by_the_rule");
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("tools").join("math.sg"), "public int add_one(int x) {\n    return x + 1\n}\n").unwrap();
    let text = "use tools\n\nint read_line(int max_size) {\n    return max_size\n}\n\nvoid main() {\n    var my_count = read_line(2)\n    var myTotal = add_one(my_count)\n    var my_total = 1\n    print(my_count + myTotal + my_total)\n}\n";
    let path = dir.join("main.sg");
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start();
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    assert_eq!(found.len(), 4, "{found:?}");
    // One name: renamed where it is declared and where it is used.
    let actions = client.actions(&uri, &found[0]);
    let titles: Vec<&str> = actions.iter().filter_map(|action| action.get("title").as_str()).collect();
    assert_eq!(titles, ["sg: rename `read_line` to `readLine`", "sg: rename `max_size` to `maxSize`", "sg: rename every name of this file against the naming rule", "sg: rename every name of the program against the naming rule"]);
    let texts = make_edit(actions[0].get("edit"));
    assert_eq!(texts.len(), 1);
    assert!(texts[0].1.contains("int readLine(int max_size)") && texts[0].1.contains("= readLine(2)"), "{}", texts[0].1);
    assert_eq!(checks(&dir), Ok(()));
    // Every name of the file: `my_total` would be `myTotal`, which the function has: left as it is.
    let text = texts[0].1.clone();
    let found = client.diagnostics_after(&uri, &text);
    assert_eq!(found.len(), 3, "{found:?}");
    let actions = client.actions(&uri, &found[0]);
    let every = actions.iter().find(|action| action.get("title").as_str() == Some("sg: rename every name of this file against the naming rule")).expect("the file's");
    let texts = make_edit(every.get("edit"));
    assert!(texts[0].1.contains("int readLine(int maxSize) {\n    return maxSize") && texts[0].1.contains("var myCount = readLine(2)") && texts[0].1.contains("var my_total = 1"), "{}", texts[0].1);
    assert_eq!(checks(&dir), Ok(()));
    // The program: the module's function too, with the file that uses it.
    std::fs::write(&path, &text).unwrap();
    let found = client.diagnostics_after(&uri, &text);
    let actions = client.actions(&uri, &found[0]);
    let every = actions.iter().find(|action| action.get("title").as_str() == Some("sg: rename every name of the program against the naming rule")).expect("the program's");
    let texts = make_edit(every.get("edit"));
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts.iter().any(|(_, text)| text.starts_with("public int addOne(int x)")), "{texts:?}");
    assert!(texts.iter().any(|(_, text)| text.contains("var myTotal = addOne(myCount)")), "{texts:?}");
    assert_eq!(checks(&dir), Ok(()));
    assert_eq!(client.finish(), 0);
}

/// An editor that asks for the edit of an action only when it is chosen gets the renames by the
/// naming rule without it, and the edit when it asks.
#[test]
fn makes_a_rename_by_the_rule_when_it_is_chosen() {
    let dir = folder("renames_when_chosen");
    let text = "int read_line(int max_size) {\n    return max_size\n}\n\nvoid main() {\n    print(read_line(2))\n}\n";
    let path = dir.join("main.sg");
    std::fs::write(&path, text).unwrap();
    let uri = sg::lsp::path_to_uri(&path);
    let mut client = Client::start_resolving();
    client.open(&uri, text);
    let found = client.diagnostics(&uri);
    assert_eq!(found.len(), 2, "{found:?}");
    let actions = client.actions(&uri, &found[0]);
    assert!(actions.iter().all(|action| action.get("edit").is_null()), "{actions:?}");
    let reply = client.request("codeAction/resolve", actions[0].clone());
    assert!(reply.get("error").is_null(), "{reply:?}");
    let texts = make_edit(reply.get("result").get("edit"));
    assert_eq!(texts[0].1, "int readLine(int max_size) {\n    return max_size\n}\n\nvoid main() {\n    print(readLine(2))\n}\n");
    assert_eq!(checks(&dir), Ok(()));
    // Asked again of a text where it is no longer: refused.
    client.change(&uri, &texts[0].1);
    let _ = client.diagnostics(&uri);
    let reply = client.request("codeAction/resolve", actions[0].clone());
    assert!(!reply.get("error").is_null(), "{reply:?}");
    assert_eq!(client.finish(), 0);
}

impl Client {
    /// What is offered at the `|` of `text`, given to the server as the text of `uri`: the names,
    /// each with what it is.
    fn offered(&mut self, uri: &str, text: &str) -> Vec<(String, String)> {
        let at = text.find('|').expect("a cursor");
        let text = text.replacen('|', "", 1);
        self.change(uri, &text);
        let line = text[..at].matches('\n').count();
        let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
        let place = Json::obj(vec![("line", Json::num(line as u32)), ("character", Json::num(text[start..at].encode_utf16().count() as u32))]);
        let found = self.asked_at("textDocument/completion", uri, place);
        assert!(!found.is_null(), "no list at {at}");
        let items = found.get("items").as_array();
        let mut items: Vec<(String, String, String)> = items.iter().map(|item| (item.get("sortText").as_str().unwrap().to_string(), item.get("label").as_str().unwrap().to_string(), item.get("detail").as_str().unwrap_or("").to_string())).collect();
        items.sort();
        items.into_iter().map(|(_, label, detail)| (label, detail)).collect()
    }

    fn offered_names(&mut self, uri: &str, text: &str) -> Vec<String> {
        self.offered(uri, text).into_iter().map(|(label, _)| label).collect()
    }
}

/// `KINDS` with `line` written in `main` after the line that declares `shape`.
fn in_main(line: &str) -> String {
    KINDS.replacen("    var shape = Shape.Circle(2)\n", &format!("    var shape = Shape.Circle(2)\n    {line}\n"), 1)
}

/// A signature shown: its label, and the parameters in it as written there.
type Shown = (String, Vec<String>);

/// The signatures shown at the cursor, the active signature and the active parameter; `None` when
/// nothing is shown.
fn signatures_at(client: &mut Client, uri: &str, text: &str) -> Option<(Vec<Shown>, u64, u64)> {
    let at = text.find('|').expect("a cursor");
    let text = text.replacen('|', "", 1);
    client.change(uri, &text);
    let line = text[..at].matches('\n').count();
    let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let place = Json::obj(vec![("line", Json::num(line as u32)), ("character", Json::num(text[start..at].encode_utf16().count() as u32))]);
    let found = client.asked_at("textDocument/signatureHelp", uri, place);
    if found.is_null() {
        return None;
    }
    let signatures = found
        .get("signatures")
        .as_array()
        .iter()
        .map(|signature| {
            let label = signature.get("label").as_str().unwrap().to_string();
            let units: Vec<u16> = label.encode_utf16().collect();
            let parameters = signature
                .get("parameters")
                .as_array()
                .iter()
                .map(|parameter| match parameter.get("label") {
                    Json::Arr(place) => String::from_utf16(&units[place[0].as_u64().unwrap() as usize..place[1].as_u64().unwrap() as usize]).unwrap(),
                    written => written.as_str().unwrap().to_string(),
                })
                .collect();
            (label, parameters)
        })
        .collect();
    Some((signatures, found.get("activeSignature").as_u64().unwrap(), found.get("activeParameter").as_u64().unwrap()))
}

/// The parameters of the call the cursor is in (choice 2532): of a function, a method, a variant
/// and a member of the language's own, counted by the commas of the call itself.
#[test]
fn shows_the_parameters_of_a_call() {
    let (_, uri, _) = kinds("shows_the_parameters_of_a_call");
    // An editor that reads where a parameter is by its place in the signature.
    let places = Json::obj(vec![("labelOffsetSupport", Json::Bool(true))]);
    let capabilities = Json::obj(vec![("textDocument", Json::obj(vec![("signatureHelp", Json::obj(vec![("signatureInformation", Json::obj(vec![("parameterInformation", places)]))]))]))]);
    let mut client = Client::start_told(&[], &["lsp"], Json::obj(vec![("capabilities", capabilities)]));
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    let one = |label: &str, parameters: &[&str]| vec![(label.to_string(), parameters.iter().map(|each| each.to_string()).collect::<Vec<_>>())];
    // A function of another module, right after the `(`, and with the `)` the editor wrote.
    assert_eq!(signatures_at(&mut client, &uri, &in_main("var a = twice(|")), Some((one("public int twice(int x)", &["int x"]), 0, 0)));
    assert_eq!(signatures_at(&mut client, &uri, &in_main("var a = twice(|)")), Some((one("public int twice(int x)", &["int x"]), 0, 0)));
    // The commas of the call itself, not those of a call or a text in it.
    let area = one("int area(read Shape shape)", &["read Shape shape"]);
    assert_eq!(signatures_at(&mut client, &uri, &in_main("var a = area(read shape, |")), Some((area.clone(), 0, 1)));
    assert_eq!(signatures_at(&mut client, &uri, &in_main("var a = twice(area(read sh|")), Some((area, 0, 0)));
    assert_eq!(signatures_at(&mut client, &uri, &in_main("var a = twice(twice(1) + 2, \"a, b\".length(), |")).map(|(found, _, at)| (found[0].0.clone(), at)), Some(("public int twice(int x)".to_string(), 2)));
    // A method, whose `this` the call does not write; a variant.
    assert_eq!(signatures_at(&mut client, &uri, &in_main("var a = point.sum(|")), Some((one("int sum(read this)", &[]), 0, 0)));
    assert_eq!(signatures_at(&mut client, &uri, &in_main("var b = Shape.Circle(|")), Some((one("Shape.Circle(int radius)", &["int radius"]), 0, 0)));
    // A member of the language's own, from the row of its page.
    assert_eq!(signatures_at(&mut client, &uri, &in_main("var c = \"a b\".split(|")), Some((one("split(read this, x)", &["x"]), 0, 0)));
    // With fewer arguments than the call takes yet: a function, a method, a function of a type,
    // a member of the language's own.
    let more = "struct Pair {\n    int a\n    int b\n\n    int put(ref this, int a, int b) {\n        this.a = a\n        this.b = b\n        return a + b\n    }\n\n    Pair make(int a, int b) {\n        return Pair { a = a, b = b }\n    }\n}\n\nint add(int a, int b) {\n    return a + b\n}\n";
    let with_more = |line: &str| format!("{}{more}", in_main(line));
    let add = one("int add(int a, int b)", &["int a", "int b"]);
    assert_eq!(signatures_at(&mut client, &uri, &with_more("var a = add(|")), Some((add.clone(), 0, 0)));
    assert_eq!(signatures_at(&mut client, &uri, &with_more("var a = add(1,|")), Some((add, 0, 1)));
    assert_eq!(signatures_at(&mut client, &uri, &with_more("var p = Pair.make(1, |")), Some((one("Pair make(int a, int b)", &["int a", "int b"]), 0, 1)));
    assert_eq!(signatures_at(&mut client, &uri, &with_more("var q = Pair.make(1, 2)\n    var r = q.put(|")), Some((one("int put(ref this, int a, int b)", &["int a", "int b"]), 0, 0)));
    let write = one("Result<void, IoError> File.writeText(read string path, read string text)", &["read string path", "read string text"]);
    assert_eq!(signatures_at(&mut client, &uri, &in_main("var w = File.writeText(|")), Some((write, 0, 0)));
    // Not in a call: after it, in brackets, in parentheses with no name, where a function is declared.
    for line in ["var a = twice(1)|", "var a = (1 + |", "var a = [twice(1), |]"] {
        assert_eq!(signatures_at(&mut client, &uri, &in_main(line)), None, "{line}");
    }
    assert_eq!(signatures_at(&mut client, &uri, &format!("{KINDS}\nint other(int a, |")), None);
    assert_eq!(client.finish(), 0);
}

/// What may be written at the cursor (choices 2527-2535): after a dot, the members of what
/// stands in front of it; a name alone, what is seen there, the innermost first.
#[test]
fn offers_what_may_be_written_there() {
    let (_, uri, _) = kinds("offers_what_may_be_written_there");
    let mut client = Client::start();
    client.open(&uri, KINDS);
    assert!(client.diagnostics(&uri).is_empty());
    // The fields and the methods of a value, also while the line does not read yet, then `replace`,
    // which the language has for every place (choice 2537).
    assert_eq!(client.offered(&uri, &in_main("var a = point.|")), vec![("sum".to_string(), "int sum(read this)".to_string()), ("x".to_string(), "int x".to_string()), ("y".to_string(), "int y".to_string()), ("replace".to_string(), "T replace(ref this, T value)".to_string())]);
    assert_eq!(client.offered_names(&uri, &in_main("var a = point.s|")), ["sum", "x", "y", "replace"]);
    assert_eq!(client.offered_names(&uri, &in_main("print(point.|)")), ["sum", "x", "y", "replace"]);
    // The variants of an enum named, the names of a module, the members of a type of the language.
    assert_eq!(client.offered_names(&uri, &in_main("var b = Shape.|")), ["Circle", "Empty"]);
    assert_eq!(client.offered_names(&uri, &in_main("var c = tools.|")), ["twice"]);
    let of_text = client.offered_names(&uri, &in_main("var d = \"word\".|"));
    assert!(of_text.iter().any(|name| name == "length") && of_text.iter().any(|name| name == "startsWith"), "{of_text:?}");
    // A name alone: the variables seen there first, the innermost first, then the program's names,
    // then the language's.
    let names = client.offered_names(&uri, &in_main("var e = |"));
    assert_eq!(names[..3], ["shape", "total", "point"], "{names:?}");
    for name in ["area", "main", "Point", "Shape", "Limit", "Base", "Count", "twice", "print", "while", "string", "List", "true"] {
        assert!(names.iter().any(|each| each == name), "`{name}` is not offered: {names:?}");
    }
    assert!(!names.iter().any(|each| each == "radius" || each == "x" || each == "sgCompletionHere_7f3a"), "{names:?}");
    // A line before it that is wrong does not hide what is seen.
    let names = client.offered_names(&uri, &in_main("int wrong = \"no\"\n    var f = |"));
    assert_eq!(names[..4], ["wrong", "shape", "total", "point"], "{names:?}");
    // In a comment, a text or a number nothing is offered; where a name is declared, nothing.
    for line in ["// point.|", "var g = \"point.|\"", "var h = 1.|", "var po| = 1"] {
        let text = in_main(line);
        let at = text.find('|').unwrap();
        client.change(&uri, &text.replacen('|', "", 1));
        let line_no = text[..at].matches('\n').count();
        let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
        let found = client.asked_at("textDocument/completion", &uri, Json::obj(vec![("line", Json::num(line_no as u32)), ("character", Json::num((at - start) as u32))]));
        let empty = found.is_null() || found.get("items").as_array().is_empty();
        assert!(empty, "{line}: {found:?}");
    }
    // After `use`, the modules.
    assert_eq!(client.offered_names(&uri, &KINDS.replacen("use tools", "use t|", 1)), ["tools"]);
    assert_eq!(client.finish(), 0);
}

impl Client {
    /// Sends a request and gives its reply with what came before it.
    fn request_seeing(&mut self, method: &str, params: Json) -> (Json, Vec<Json>) {
        let id = self.next_id;
        self.next_id += 1;
        self.write(Json::obj(vec![("jsonrpc", Json::str("2.0")), ("id", Json::num(id as f64)), ("method", Json::str(method)), ("params", params)]));
        let mut before = Vec::new();
        loop {
            let message = self.read();
            if message.get("id").as_u64() == Some(id) && message.get("method").is_null() {
                return (message, before);
            }
            before.push(message);
        }
    }
}

/// The lenses of a file (choices 2552-2556), each as `line: title command`, with the test it
/// runs, and the messages that came before the reply.
fn lenses(client: &mut Client, uri: &str, root: &Path) -> (Vec<String>, Vec<Json>) {
    let (reply, before) = client.request_seeing("textDocument/codeLens", Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri))]))]));
    assert!(reply.get("error").is_null(), "{reply:?}");
    // The path as an editor has it, without the `\\?\` that `canonicalize` puts before it on Windows.
    let root = sg::lsp::without_verbatim(root).to_string_lossy().into_owned();
    let shown = reply.get("result").as_array().iter().map(|lens| {
        let (range, command) = (lens.get("range"), lens.get("command"));
        assert_eq!(range.get("start").get("line"), range.get("end").get("line"));
        let line = range.get("start").get("line").as_u64().unwrap();
        let (title, name) = (command.get("title").as_str().unwrap(), command.get("command").as_str().unwrap());
        let arguments = command.get("arguments").as_array();
        let more = match name {
            "sg.run" | "sg.test" => {
                assert_eq!(arguments.len(), 1);
                let program = &arguments[0];
                assert_eq!((program.get("program").as_str(), program.get("folder").as_str()), (Some(root.as_str()), Some(root.as_str())));
                program.get("test").as_str().map_or(String::new(), |test| format!(" {test}"))
            }
            "sg.showReferences" => {
                // The place of the name, which the references are asked of.
                assert_eq!(arguments[0].as_str(), Some(uri));
                assert_eq!(arguments[1], range.get("start").clone());
                String::new()
            }
            other => panic!("{other}"),
        };
        format!("{line}: {title} {name}{more}")
    });
    (shown.collect(), before)
}

#[test]
fn shows_lenses_to_run_and_to_count_the_places_of_names() {
    let dir = folder("shows_lenses_to_run_and_to_count_the_places_of_names");
    let root = dir.join("shop");
    std::fs::create_dir_all(root.join("stock")).unwrap();
    let main = "use stock\n\nconst int Limit = 3\n\nstruct Point {\n    int x\n\n    int twice(read this) {\n        return this.x * 2\n    }\n}\n\nvoid main() {\n    var point = Point { x = 1 }\n    print(point.twice() + half(4) + Limit)\n}\n\ntest \"twice\" {\n    assert(Point { x = 2 }.twice() == 4)\n}\n\ntest \"half\" {\n    assert(half(2) == 1)\n}\n";
    let stock = "public int half(int x) {\n    return x / 2\n}\n\ntest \"halves\" {\n    assert(half(4) == 2)\n}\n";
    std::fs::write(root.join("main.sg"), main).unwrap();
    std::fs::write(root.join("stock/stock.sg"), stock).unwrap();
    let uri = sg::lsp::path_to_uri(&root.join("main.sg"));
    let stock_uri = sg::lsp::path_to_uri(&root.join("stock/stock.sg"));
    let mut client = Client::start();
    assert_eq!(client.capabilities.get("codeLensProvider").get("resolveProvider"), &Json::Bool(false));
    client.open(&uri, main);
    assert!(client.diagnostics(&uri).is_empty());
    let expected = [
        "2: 1 reference sg.showReferences",
        "4: 2 references sg.showReferences",
        "7: 2 references sg.showReferences",
        "12: ▶ Run sg.run",
        "17: ▶ Run all tests sg.test",
        "17: ▶ Run test sg.test twice",
        "21: ▶ Run test sg.test half",
    ];
    let (shown, before) = lenses(&mut client, &uri, &root);
    assert_eq!(shown, expected);
    // An editor that does not say it asks again is not told to.
    assert!(before.iter().all(|message| message.get("method").as_str() != Some("workspace/codeLens/refresh")), "{before:?}");
    // A file of a module, which is not open: the places of `half` in every file.
    let (shown, _) = lenses(&mut client, &stock_uri, &root);
    assert_eq!(shown, ["0: 3 references sg.showReferences", "4: ▶ Run all tests sg.test", "4: ▶ Run test sg.test halves"]);
    // A line written above everything, with a mistake: the places are counted in the check
    // before, which found nothing wrong (choice 2562), and each lens is placed a line down.
    let moved = format!("int broken(\n{main}");
    assert!(!client.diagnostics_after(&uri, &moved).is_empty());
    let (shown, _) = lenses(&mut client, &uri, &root);
    let down: Vec<String> = expected.iter().map(|lens| {
        let (line, rest) = lens.split_once(':').unwrap();
        format!("{}:{rest}", line.parse::<u32>().unwrap() + 1)
    }).collect();
    assert_eq!(shown, down);
    // A name changed since that check has no count; the others keep theirs, though the newest
    // check stopped where `Point` is written.
    let renamed = main.replace("struct Point {", "struct Poin {");
    assert!(!client.diagnostics_after(&uri, &renamed).is_empty());
    let (shown, _) = lenses(&mut client, &uri, &root);
    assert_eq!(shown, expected.iter().filter(|lens| !lens.starts_with("4:")).copied().collect::<Vec<_>>());
    // A file no check has read has none.
    let (reply, _) = client.request_seeing("textDocument/codeLens", Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(sg::lsp::path_to_uri(&dir.join("none.sg"))))]))]));
    assert_eq!(reply.get("result"), &Json::Null);
    assert_eq!(client.finish(), 0);

    // An editor that asks again is told to after each check, and its answer is taken quietly.
    let refresh = Json::obj(vec![("codeLens", Json::obj(vec![("refreshSupport", Json::Bool(true))]))]);
    let mut client = Client::start_told(&[], &["lsp"], Json::obj(vec![("capabilities", Json::obj(vec![("workspace", refresh)]))]));
    client.open(&uri, main);
    let asked = loop {
        let message = client.read();
        if message.get("method").as_str() == Some("workspace/codeLens/refresh") {
            break message.get("id").clone();
        }
    };
    assert!(!asked.is_null());
    client.write(Json::obj(vec![("jsonrpc", Json::str("2.0")), ("id", asked.clone()), ("result", Json::Null)]));
    let (shown, before) = lenses(&mut client, &uri, &root);
    assert_eq!(shown, expected);
    assert!(before.iter().all(|message| message.get("id") != &asked), "{before:?}");
    assert_eq!(client.finish(), 0);
}

/// A program whose functions call each other in every way the call hierarchy shows: a static's
/// value, a method, a `Func`, a function of C, a module, the language's own module and a test;
/// with types that say interfaces of the language, one of them in the module.
const CALLS: &str = "use stock\n\nextern {\n    int abs(int x)\n}\n\nstatic int Base = seed()\n\nint seed() {\n    return 3\n}\n\nstruct Point : IEquatable, IFormattable {\n    int x\n\n    int twice(read this) {\n        return double(this.x)\n    }\n\n    void format(read this, ref Formatter f) {\n        f.write($\"{double(this.x)}\")\n    }\n}\n\nenum Shade : IEquatable {\n    Light\n    Dark\n}\n\nint double(int x) {\n    return x * 2\n}\n\nint apply(Func<int, int> f, int x) {\n    return f(x)\n}\n\nvoid main() {\n    var point = Point { x = Base }\n    print(point.twice() + apply(double, 4) + half(2))\n    print(Path.join(\"a\", \"b\"))\n    print(point.equals(read Point { x = 1 }) || Shade.Light == Shade.Dark)\n    unsafe {\n        print(abs(-2))\n    }\n}\n\ntest \"twice\" {\n    assert(Point { x = 2 }.twice() == double(2))\n}\n";

/// The module of `CALLS`.
const STOCK: &str = "public struct Box : IEquatable {\n    int size\n}\n\npublic int half(int x) {\n    return x / 2\n}\n";

/// The folder of `CALLS`, with its module: the URIs of the two files.
fn calls_folder(name: &str) -> (String, String) {
    let dir = folder(name);
    std::fs::create_dir_all(dir.join("stock")).unwrap();
    std::fs::write(dir.join("main.sg"), CALLS).unwrap();
    std::fs::write(dir.join("stock/stock.sg"), STOCK).unwrap();
    (sg::lsp::path_to_uri(&dir.join("main.sg")), sg::lsp::path_to_uri(&dir.join("stock/stock.sg")))
}

/// The item of the hierarchy at the `nth` time `word` is written, or `null`.
fn call_item(client: &mut Client, uri: &str, text: &str, word: &str, nth: usize) -> Json {
    match client.asked_at("textDocument/prepareCallHierarchy", uri, place(text, word, nth, 0)) {
        Json::Arr(items) if items.len() == 1 => items[0].clone(),
        found => found,
    }
}

/// An item of the hierarchy, as `name file line-of-its-name:last-line-of-it`.
fn item_shown(item: &Json) -> String {
    let file = item.get("uri").as_str().unwrap().rsplit('/').next().unwrap();
    format!("{} {file} {}:{}", item.get("name").as_str().unwrap(), item.get("selectionRange").get("start").get("line").as_u64().unwrap(), item.get("range").get("end").get("line").as_u64().unwrap())
}

/// The calls into an item or out of it, as `name file line:last-line [line:column ...]`, the
/// places in the file of the caller.
fn calls_of(client: &mut Client, method: &str, item: &Json) -> Vec<String> {
    let reply = client.request(method, Json::obj(vec![("item", item.clone())]));
    assert!(reply.get("error").is_null(), "{method}: {reply:?}");
    let Json::Arr(calls) = reply.get("result") else { panic!("{method}: {reply:?}") };
    let key = if method == "callHierarchy/incomingCalls" { "from" } else { "to" };
    calls.iter().map(|call| {
        let Json::Arr(ranges) = call.get("fromRanges") else { panic!("{call:?}") };
        let places: Vec<String> = ranges.iter().map(|range| format!("{}:{}", range.get("start").get("line").as_u64().unwrap(), range.get("start").get("character").as_u64().unwrap())).collect();
        format!("{} [{}]", item_shown(call.get(key)), places.join(" "))
    }).collect()
}

#[test]
fn shows_the_calls_into_a_function_and_out_of_it() {
    let (uri, stock_uri) = calls_folder("shows_the_calls_into_a_function_and_out_of_it");
    let mut client = Client::start();
    assert_eq!(client.capabilities.get("callHierarchyProvider"), &Json::Bool(true));
    client.open(&uri, CALLS);
    let told = client.diagnostics(&uri);
    assert!(told.is_empty(), "{told:?}");
    let into = |client: &mut Client, item: &Json| calls_of(client, "callHierarchy/incomingCalls", item);
    let out_of = |client: &mut Client, item: &Json| calls_of(client, "callHierarchy/outgoingCalls", item);
    // From its declaration and from a place it is taken as a `Func`: one item. It is called by
    // two methods, `main` and a test, each shown with the places it calls it from.
    let double = call_item(&mut client, &uri, CALLS, "double", 0);
    assert_eq!(item_shown(&double), "double main.sg 29:31");
    assert_eq!(double.get("kind").as_u64(), Some(12));
    assert_eq!(double.get("detail").as_str(), Some("int double(int x)"));
    assert_eq!(call_item(&mut client, &uri, CALLS, "double", 4), double);
    let callers = ["Point.twice main.sg 15:17 [16:15]", "Point.format main.sg 19:21 [20:19]", "main main.sg 37:45 [39:32]", "test \"twice\" main.sg 47:49 [48:38]"];
    assert_eq!(into(&mut client, &double), callers);
    // What a function calls, in the order of the first calls: of the program, a `Func` taken,
    // of a module, of the language's own module (in its file written for the editor) and of C;
    // `print` and `write`, which no file declares, are left out.
    let main = call_item(&mut client, &uri, CALLS, "main", 0);
    assert_eq!(out_of(&mut client, &main), ["Point.twice main.sg 15:17 [39:16]", "apply main.sg 33:35 [39:26]", "double main.sg 29:31 [39:32]", "half stock.sg 4:6 [39:45]", "Path.join path.sg 14:32 [40:15]", "abs main.sg 3:3 [43:14]"]);
    assert!(into(&mut client, &main).is_empty());
    // A method, shown with its type; a test, as it is shown among the callers.
    let twice = call_item(&mut client, &uri, CALLS, "twice", 1);
    assert_eq!((item_shown(&twice), twice.get("kind").as_u64()), ("Point.twice main.sg 15:17".to_string(), Some(6)));
    assert_eq!(into(&mut client, &twice), ["main main.sg 37:45 [39:16]", "test \"twice\" main.sg 47:49 [48:27]"]);
    let reply = client.request("callHierarchy/incomingCalls", Json::obj(vec![("item", double.clone())]));
    let Json::Arr(calls) = reply.get("result") else { panic!("{reply:?}") };
    let test = calls[3].get("from").clone();
    assert_eq!(out_of(&mut client, &test), ["Point.twice main.sg 15:17 [48:27]", "double main.sg 29:31 [48:38]"]);
    assert!(into(&mut client, &test).is_empty());
    // A call outside every body: under the declaration it is in. A function of C.
    let seed = call_item(&mut client, &uri, CALLS, "seed", 0);
    assert_eq!(into(&mut client, &seed), ["Base main.sg 6:6 [6:18]"]);
    let abs = call_item(&mut client, &uri, CALLS, "abs", 1);
    assert_eq!((item_shown(&abs), into(&mut client, &abs)), ("abs main.sg 3:3".to_string(), vec!["main main.sg 37:45 [43:14]".to_string()]));
    // A file of a module, which is not open.
    let half = call_item(&mut client, &stock_uri, STOCK, "half", 0);
    assert_eq!(into(&mut client, &half), ["main main.sg 37:45 [39:45]"]);
    // A variable, a type, a function of the language: nothing.
    for (word, nth) in [("point", 0), ("Point", 1), ("print", 0), ("x", 0)] {
        assert_eq!(call_item(&mut client, &uri, CALLS, word, nth), Json::Null, "{word}");
    }
    // Two lines written above everything, one with a mistake: each item and place is where it
    // is now, two lines down.
    let moved = format!("int broken(\n\n{CALLS}");
    assert!(!client.diagnostics_after(&uri, &moved).is_empty());
    let double = call_item(&mut client, &uri, &moved, "double", 0);
    assert_eq!(item_shown(&double), "double main.sg 31:33");
    let down = ["Point.twice main.sg 17:19 [18:15]", "Point.format main.sg 21:23 [22:19]", "main main.sg 39:47 [41:32]", "test \"twice\" main.sg 49:51 [50:38]"];
    assert_eq!(into(&mut client, &double), down);
    // An item of a file no check has read has no calls.
    let mut lost = double.clone();
    if let Json::Obj(members) = &mut lost {
        for (key, value) in members.iter_mut() {
            if key == "uri" {
                *value = Json::str(uri.replace("main.sg", "none.sg"));
            }
        }
    }
    let reply = client.request("callHierarchy/incomingCalls", Json::obj(vec![("item", lost)]));
    assert_eq!(reply.get("result"), &Json::Null);
    assert_eq!(client.finish(), 0);
}

#[test]
fn goes_to_the_types_that_say_an_interface_and_their_methods() {
    let (uri, stock_uri) = calls_folder("goes_to_the_types_that_say_an_interface");
    let mut client = Client::start();
    assert_eq!(client.capabilities.get("implementationProvider"), &Json::Bool(true));
    client.open(&uri, CALLS);
    let told = client.diagnostics(&uri);
    assert!(told.is_empty(), "{told:?}");
    let goes_in = |client: &mut Client, (uri, text): (&str, &str), word: &str, nth: usize, inside: usize| -> Vec<String> {
        let found = client.asked_at("textDocument/implementation", uri, place(text, word, nth, inside));
        let Json::Arr(places) = found else { panic!("{word}: {found:?}") };
        places.iter().map(|place| {
            let file = place.get("uri").as_str().unwrap().rsplit('/').next().unwrap().to_string();
            let start = place.get("range").get("start");
            format!("{file} {}:{}", start.get("line").as_u64().unwrap(), start.get("character").as_u64().unwrap())
        }).collect()
    };
    let goes = |client: &mut Client, word: &str, nth: usize, inside: usize| goes_in(client, (&uri, CALLS), word, nth, inside);
    // From an interface after `:`: the types of the program and its module that say it, from
    // any letter of its name.
    let equatable = ["main.sg 12:7", "main.sg 24:5", "stock.sg 0:14"];
    assert_eq!(goes(&mut client, "IEquatable", 0, 0), equatable);
    assert_eq!(goes(&mut client, "IEquatable", 1, 9), equatable);
    assert_eq!(goes(&mut client, "IFormattable", 0, 3), ["main.sg 12:7"]);
    assert_eq!(goes_in(&mut client, (&stock_uri, STOCK), "IEquatable", 0, 0), equatable);
    // From a method an interface asks for: the method a type writes; for one the language makes,
    // the type.
    assert_eq!(goes(&mut client, "format", 0, 0), ["main.sg 19:9"]);
    assert_eq!(goes(&mut client, "equals", 0, 0), equatable);
    // From anything else, nothing.
    for (word, nth) in [("double", 0), ("twice", 1), ("Point", 0), ("point", 1), ("x", 0)] {
        assert!(goes(&mut client, word, nth, 0).is_empty(), "{word}");
    }
    assert_eq!(client.finish(), 0);
}

/// An interface of the program's own (choices 2904 to 2913) is a declaration as any other to the
/// server: shown, outlined, coloured, gone to and from, offered where an interface is named, and
/// renamed with the methods written for it.
#[test]
fn follows_an_interface_of_the_program() {
    let dir = folder("follows_an_interface_of_the_program");
    let text = "// What a shape does.\ninterface IShape {\n    double area(read this)\n}\n\ninterface ISolid : IShape {\n    bool larger(read this, read Self other)\n}\n\nstruct Square : IShape {\n    double side\n\n    double area(read this) {\n        return this.side * this.side\n    }\n}\n\nstruct Cube : ISolid {\n    double side\n\n    double area(read this) {\n        return 6.0 * this.side * this.side\n    }\n\n    bool larger(read this, read Cube other) {\n        return this.side > other.side\n    }\n}\n\ndouble twice<T>(read T shape) where T : IShape {\n    return shape.area() * 2.0\n}\n\nvoid main() {\n    print(twice(read Square { side = 1.0 }))\n    print(twice(read Cube { side = 1.0 }))\n}\n";
    std::fs::write(dir.join("main.sg"), text).unwrap();
    let uri = sg::lsp::path_to_uri(&dir.join("main.sg"));
    let mut client = Client::start();
    client.open(&uri, text);
    let told = client.diagnostics(&uri);
    assert!(told.is_empty(), "{told:?}");
    // What it is, where it is declared and where it is named; a method through a type parameter
    // is the one the interface declares.
    assert_eq!(client.shown(&uri, text, "IShape {", 0), Some(("interface IShape".to_string(), "IShape".to_string())));
    assert_eq!(client.shown(&uri, text, "ISolid :", 0), Some(("interface ISolid : IShape".to_string(), "ISolid".to_string())));
    assert_eq!(client.shown(&uri, text, "IShape {", 2).map(|(line, _)| line), Some("interface IShape".to_string()));
    assert_eq!(client.shown(&uri, text, "area() * 2.0", 0).map(|(line, _)| line), Some("double area(read this)".to_string()));
    assert_eq!(client.shown(&uri, text, "larger(read this, read Self", 0).map(|(line, _)| line), Some("bool larger(read this, read Self other)".to_string()));
    for (word, nth, line) in [("IShape", 1, 1), ("IShape", 2, 1), ("IShape", 3, 1), ("ISolid", 1, 5), ("area() * 2.0", 0, 2)] {
        let went = client.goes("textDocument/definition", &uri, text, word, nth).unwrap_or_else(|| panic!("`{word}` goes nowhere"));
        assert_eq!(went.1, line, "{word} {nth}");
    }
    // The colours: an interface is an `interface`, its methods are methods.
    let colours = colours(&mut client, &uri, text);
    for expected in ["IShape interface declaration", "IShape interface", "ISolid interface declaration", "area method declaration", "area method"] {
        assert!(colours.iter().any(|shown| shown == expected), "{expected} in {colours:?}");
    }
    // The outline: the interface with its methods in it.
    let outline = outline(&mut client, &uri, text);
    assert!(outline.contains(&"0 11 IShape: interface IShape {⏎    double area(read this)⏎} | IShape".to_string()), "{outline:?}");
    assert!(outline.contains(&"1 6 area: double area(read this) | area".to_string()), "{outline:?}");
    // The types that have an interface, by naming it or one over it, and the methods they write.
    let mut goes = |word: &str, nth: usize| -> Vec<String> {
        let found = client.asked_at("textDocument/implementation", &uri, place(text, word, nth, 0));
        found.as_array().iter().map(|place| format!("{}:{}", place.get("range").get("start").get("line").as_u64().unwrap(), place.get("range").get("start").get("character").as_u64().unwrap())).collect()
    };
    assert_eq!(goes("IShape", 0), ["9:7", "17:7"]);
    assert_eq!(goes("IShape", 3), ["9:7", "17:7"]);
    assert_eq!(goes("ISolid", 0), ["17:7"]);
    assert_eq!(goes("area(read this)", 0), ["12:11", "20:11"]);
    assert_eq!(goes("larger", 0), ["24:9"]);
    assert!(goes("Square", 0).is_empty());
    // After `where T :` and after the `:` of a head, the interfaces; after a dot behind a value
    // of a type parameter, the methods of those it is asked for.
    let offered = client.offered_names(&uri, &text.replacen("where T : IShape {", "where T : | {", 1));
    assert!(offered.contains(&"IShape".to_string()) && offered.contains(&"ISolid".to_string()) && offered.contains(&"IComparable".to_string()) && !offered.contains(&"Square".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("struct Square : IShape {", "struct Square : | {", 1));
    assert!(offered.contains(&"IShape".to_string()) && offered.contains(&"IFormattable".to_string()) && !offered.contains(&"Cube".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("interface ISolid : IShape {", "interface ISolid : | {", 1));
    assert!(offered.contains(&"IShape".to_string()) && !offered.contains(&"IFormattable".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &text.replacen("return shape.area() * 2.0", "return shape.|", 1));
    assert!(offered.contains(&"area".to_string()) && !offered.contains(&"larger".to_string()), "{offered:?}");
    // Where only a value is written, an interface is not offered.
    let offered = client.offered_names(&uri, &text.replacen("return shape.area() * 2.0", "return |", 1));
    assert!(offered.contains(&"twice".to_string()) && !offered.contains(&"IShape".to_string()), "{offered:?}");
    // An interface as the type of a value (choices 2915, 2920): offered where a type starts,
    // and after a dot behind a value of it, lent or owned, the methods it declares with those
    // of the interfaces it is over.
    let forms = text.replacen("void main() {", "interface IBody : IShape {\n    double volume(read this)\n}\n\ndouble held(read IShape shape, IBody* body) {\n    return shape.area() + body.area()\n}\n\nvoid main() {", 1);
    client.change(&uri, &forms);
    let told = client.diagnostics(&uri);
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(client.shown(&uri, &forms, "area() + body", 0).map(|(line, _)| line), Some("double area(read this)".to_string()));
    assert_eq!(client.shown(&uri, &forms, "IShape shape, IBody", 0).map(|(line, _)| line), Some("interface IShape".to_string()));
    let offered = client.offered_names(&uri, &forms.replacen("return shape.area() + body.area()", "return shape.|", 1));
    assert!(offered.contains(&"area".to_string()) && !offered.contains(&"volume".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &forms.replacen("return shape.area() + body.area()", "return body.|", 1));
    assert!(offered.contains(&"area".to_string()) && offered.contains(&"volume".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &forms.replacen("    return shape.area() + body.area()", "    |", 1));
    assert!(offered.contains(&"IShape".to_string()) && offered.contains(&"Square".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &forms.replacen("    return shape.area() + body.area()", "    var shapes = List<|", 1));
    assert!(offered.contains(&"IBody".to_string()), "{offered:?}");
    let offered = client.offered_names(&uri, &forms.replacen("double held(read IShape shape, IBody* body) {", "double held(read IShape shape, | body) {", 1));
    assert!(offered.contains(&"IBody".to_string()), "{offered:?}");
    // A method an interface declares is renamed with the methods written for it, from any of
    // them, and the program checks after.
    client.change(&uri, text);
    assert!(client.diagnostics(&uri).is_empty());
    for (word, nth) in [("area(read this)", 0), ("area(read this)", 2), ("area() * 2.0", 0)] {
        let edit = client.rename(&uri, text, word, nth, "surface").unwrap_or_else(|why| panic!("`{word}` {nth}: {why}"));
        let renamed = make_edit(&edit).into_iter().find(|(edited, _)| *edited == uri).unwrap().1;
        assert_eq!(renamed.matches("surface").count(), 4, "{renamed}");
        assert!(!renamed.contains("area"), "{renamed}");
    }
    // An interface is renamed everywhere it is named, and only to a name with its `I`.
    let edit = client.rename(&uri, text, "IShape", 0, "IFigure").unwrap();
    let renamed = make_edit(&edit).into_iter().find(|(edited, _)| *edited == uri).unwrap().1;
    assert_eq!(renamed.matches("IFigure").count(), 4, "{renamed}");
    assert!(!renamed.contains("IShape"), "{renamed}");
    let why = client.rename(&uri, text, "IShape", 0, "Figure").unwrap_err();
    assert!(why.contains("the name of an interface starts with `I` and a capital letter"), "{why}");
    assert_eq!(client.finish(), 0);
}

/// A module of a program with a mistake on each of its lines, which no one opened, shows the
/// first thousand and how many more, soon; the parts of a long text that fold are answered at
/// once, also while a check runs (C2-F1, C2-F2).
#[test]
fn many_mistakes_and_long_texts_are_answered_soon() {
    let limit = std::time::Duration::from_secs(20);
    let dir = folder("many_mistakes_and_long_texts_are_answered_soon");
    let program = dir.join("program");
    std::fs::create_dir_all(&program).unwrap();
    let text = "void main() {\n    print(1)\n}\n";
    std::fs::write(program.join("main.sg"), text).unwrap();
    std::fs::write(program.join("junk.sg"), "x\n".repeat(500_000)).unwrap();
    let mut client = Client::start();
    let started = std::time::Instant::now();
    client.open(&sg::lsp::path_to_uri(&program.join("main.sg")), text);
    let found = client.diagnostics(&sg::lsp::path_to_uri(&program.join("junk.sg")));
    assert_eq!(found.len(), 1001);
    assert_eq!(found[1000].get("message").as_str(), Some("499000 more errors are not shown"));
    assert!(started.elapsed() < limit, "{:?}", started.elapsed());
    let long = dir.join("long.sg");
    let text = format!("void main() {{\n    print(1)\n{}}}\n", "\n".repeat(1 << 20));
    let uri = sg::lsp::path_to_uri(&long);
    let started = std::time::Instant::now();
    client.open(&uri, &text);
    let folded = client.request("textDocument/foldingRange", Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri.clone()))]))]));
    assert_eq!(folded.get("result").as_array().len(), 1, "{folded:?}");
    assert!(client.diagnostics(&uri).is_empty());
    assert!(started.elapsed() < limit, "{:?}", started.elapsed());
    assert_eq!(client.finish(), 0);
}
