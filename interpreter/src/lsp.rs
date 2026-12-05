//! The language server, `sg lsp` (choices 1369-1376): an editor starts it and talks to it on its
//! input and output in the Language Server Protocol. It shows what is wrong in the program a
//! file belongs to as the file is written, every mistake the check finds (choice 2477), and
//! applies a hint that has a fix with one click.
//!
//! A file belongs to the program `sg` would read it in: the nearest folder above it with a
//! `main.sg` is a program of a folder, and otherwise the file is a program of its own, its
//! modules in the folders beside it. A program of a folder is read with every module of the
//! folder and with the tests of each of its files (choice 2481), so a file nothing names yet
//! is checked too. What the editor holds and has not saved is read instead of the disk. The
//! program is checked 300 ms after the last change, on a thread of its own, and only checked:
//! it is not run.
//!
//! Two threads: the one that reads what the editor says, and one worker, which has a queue of
//! jobs. A change of a text is a job (the check, once the texts have been quiet), and so is a
//! request whose answer comes from a check. Such a request, asked while a change waits to be
//! checked, has the check done first, without the wait; it is refused when the editor has
//! taken it back (`$/cancelRequest`), or when the text it asks about has changed since.
//!
//! Each check of a program leaves an `Analysis`: what was read and in which version, what was
//! found, and, when the declarations are right, the index of the program: what each name means
//! and the type of each expression. What is shown comes from there, and a check whose texts
//! are no longer the newest shows nothing. The type under the cursor and the place a name is
//! defined are answered from the index. When a file has changed since its index was made (the
//! newest check has none, its declarations being wrong), a place is carried over the change:
//! what lies before or after the stretch that changed is answered as it was found, and a name
//! that touches the stretch is not answered (choice 2484). A file of a package in the cache is no program, whoever opens it, and
//! nothing is shown in it. A name of the language's own module is gone to in its file, which is
//! written into the cache the first time one is (`<cache>/std/<sha256>/`, choice 2479); opened
//! there, the file is answered about as the one the check read, and shows nothing.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::diag::{Diag, Span};
use crate::index::{Index, Origin, Ref, Symbol, SymbolKind, Target};
use crate::json::{self, Json};
use crate::rename::{self, Edits};
use crate::semantic;
use crate::source::Sources;
use crate::text::{Lines, Shift};

/// How long the text must stay as it is before it is checked.
const QUIET: Duration = Duration::from_millis(300);

/// The most bytes one message may have.
const MAX_MESSAGE: usize = 64 << 20;
/// The longest line of a header, its end included: `Content-Length` and `Content-Type` take
/// far less.
const MAX_HEADER_LINE: usize = 8192;

/// How many folders up a `main.sg` is looked for.
const MAX_UP: usize = 32;

/// How long the server, told to end, waits for the threads that check and answer to finish
/// what they are doing: a check that takes longer is left, and ends with the server.
const LAST_WAIT: Duration = Duration::from_secs(1);

/// How many mistakes are shown of one check, in all its files: past it, and past
/// `diag::MOST_TOLD` in a file, a file shows how many more it has.
const MOST_SHOWN: usize = 10 * crate::diag::MOST_TOLD;

/// A text the editor has open.
struct Doc {
    uri: String,
    text: String,
    /// The version the editor gave with the text.
    version: i64,
    /// Which of all the texts the server was given this one is: a number no two have, also
    /// when an editor gives a version twice.
    revision: u64,
}

/// A file a check read.
pub struct Input {
    pub path: PathBuf,
    /// The version of the text the editor held; `None` for a file read from the disk.
    pub version: Option<i64>,
}

/// What one check of one program read and found: the picture the server shows from and
/// answers from. It is made in one go, on the thread that checks, and not changed after.
pub struct Analysis {
    /// The folder of the program, or its file.
    pub root: PathBuf,
    /// Which check of the server made it: a later one has a larger number.
    pub generation: u64,
    /// The files of the program and of what it uses, in the order they were read; the
    /// language's own are left out.
    pub inputs: Vec<Input>,
    /// The texts as they were read; `None` when the program could not be read.
    pub sources: Option<Sources>,
    /// What is wrong, in the order it is shown.
    pub wrong: Vec<Diag>,
    /// With nothing wrong, the `use` lines that bring no name (choice 2256).
    pub unused_uses: Vec<Span>,
    /// What each name means and the type of each expression; `None` when a declaration or the
    /// syntax is wrong, since the reading stops there.
    pub index: Option<Index>,
    /// The files open in the editor that belong to the program.
    open: Vec<PathBuf>,
}

/// The texts open in the editor when a check started, and which each was.
struct Opened {
    texts: HashMap<PathBuf, String>,
    marks: HashMap<PathBuf, Mark>,
    generation: u64,
    /// The folder of the cache of packages, as written and as the system names it.
    cache: Vec<PathBuf>,
}

#[derive(Clone, PartialEq)]
struct Mark {
    uri: String,
    version: i64,
    revision: u64,
}

/// A request the worker answers.
struct Ask {
    id: Json,
    method: String,
    params: Json,
    /// The file it asks about and which text of it the editor held then.
    about: Option<(PathBuf, Option<u64>)>,
}

enum Job {
    /// A text changed, or was opened, closed or saved.
    Changed,
    Ask(Ask),
}

/// The `use` lines of a file that bring nothing, with the text they were found in.
type Unused = (String, Vec<Span>);

/// A fix the editor may ask for: the range of its diagnostic, the diagnostic, and the edit.
struct Fixable {
    range: Range,
    diagnostic: Json,
    title: String,
    edit: Json,
    /// A fix the editor may make on its own; a guess at a name (choice 2525) is not.
    preferred: bool,
}

#[derive(Default)]
struct State {
    docs: HashMap<PathBuf, Doc>,
    /// The fixes of each file whose diagnostics were last published, by its URI.
    fixes: HashMap<String, Vec<Fixable>>,
    /// The files that have diagnostics in the editor now.
    shown: HashSet<String>,
    /// The `use` lines that bring nothing of each file, from the last check that found no
    /// error, with the text it checked: `sg fmt` takes them away (2462, 2464) when the text is
    /// still that one, and checks nothing again.
    unused: HashMap<PathBuf, Unused>,
    /// How many texts the editor has given so far.
    revision: u64,
    /// How many checks have started.
    generation: u64,
    /// The last check of each program that has a file open, by its root.
    latest: HashMap<PathBuf, Arc<Analysis>>,
    /// The last check of each of them that has an index: the same one, unless the newest
    /// stopped at a declaration.
    indexed: HashMap<PathBuf, Arc<Analysis>>,
    /// The last check of each of them that found nothing wrong, whose counts of the places of
    /// names are whole (choice 2562).
    clean: HashMap<PathBuf, Arc<Analysis>>,
    /// The requests the worker has not answered yet, and those of them the editor took back.
    waiting: HashSet<String>,
    cancelled: HashSet<String>,
    /// Where the files of the language's own module were written for the editor to open
    /// (choice 2479): `None` until a request first needs them, then the folder, or `None` in it
    /// when they could not be written.
    std_folder: Option<Option<PathBuf>>,
    /// Whether the editor asks for the edit of a code action only when one is chosen
    /// (`codeAction/resolve`): the renames by the naming rule are then made only then.
    resolves_edits: bool,
    /// Whether the editor reads where a parameter is in a signature by its place in it
    /// (`labelOffsetSupport`), not by its text.
    parameter_places: bool,
    /// The most parts of a file the editor shows folded (`rangeLimit`), when it says.
    folding_limit: Option<usize>,
    /// Whether the editor asks for the lenses again when told to (`workspace/codeLens/refresh`):
    /// it is told after each check, whose counts of the places of names may have changed
    /// though the file shown has not (choice 2556).
    refreshes_lenses: bool,
    /// How many requests the server has sent the editor: each has a number of its own.
    sent: u64,
}

impl State {
    /// Keeps a text the editor gave, as the newest of its file.
    fn hold(&mut self, path: PathBuf, uri: &str, text: &str, version: i64) {
        self.revision += 1;
        self.docs.insert(path, Doc { uri: uri.to_string(), text: text.to_string(), version, revision: self.revision });
    }
}

type Out = Arc<Mutex<Box<dyn Write + Send>>>;

fn send(out: &Out, message: &Json) {
    let body = message.to_string();
    let mut out = out.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _ = write!(out, "Content-Length: {}\r\n\r\n{body}", body.len());
    let _ = out.flush();
}

/// Reads one message: its headers, then as many bytes as `Content-Length` says. `None` at the end
/// of the input.
fn read_message(input: &mut impl BufRead) -> Result<Option<String>, String> {
    let mut length = None;
    loop {
        let mut line = String::new();
        // A line of a header is read only as far as its limit (1596): one without an end would
        // be kept whole in memory, however long.
        match std::io::Read::take(&mut *input, MAX_HEADER_LINE as u64).read_line(&mut line) {
            Ok(0) => return Ok(None),
            Ok(_) if !line.ends_with('\n') && line.len() == MAX_HEADER_LINE => return Err(format!("a line of a header longer than {MAX_HEADER_LINE} bytes")),
            Ok(_) => {}
            Err(error) => return Err(error.to_string()),
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                // Digits too many for a number are told as a length too large (choice 2236), not
                // as a header that is not there.
                let value = value.trim();
                length = match value.parse::<usize>() {
                    Ok(length) => Some(length),
                    Err(_) if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => return Err(format!("a message whose Content-Length, {value}, is more than {MAX_MESSAGE} bytes")),
                    Err(_) => return Err(format!("a Content-Length that is not a number of bytes: `{value}`")),
                };
            }
        }
    }
    let length = length.ok_or("a message without a Content-Length")?;
    if length > MAX_MESSAGE {
        return Err(format!("a message of {length} bytes, more than {MAX_MESSAGE}"));
    }
    let mut body = vec![0; length];
    std::io::Read::read_exact(input, &mut body).map_err(|error| error.to_string())?;
    String::from_utf8(body).map(Some).map_err(|_| "a message that is not UTF-8".to_string())
}

/// Serves until the editor says `exit` or closes the input. The exit code: 0 after `shutdown`.
pub fn serve(mut input: impl BufRead, output: impl Write + Send + 'static) -> i32 {
    // A file opened in an editor is no reason to reach the network: packages come from the
    // cache alone (choice 1591).
    crate::fetch::fetch_nothing();
    let out: Out = Arc::new(Mutex::new(Box::new(output)));
    let state = Arc::new(Mutex::new(State::default()));
    let (changed, jobs) = mpsc::channel::<Job>();
    let checker = {
        let (state, out) = (state.clone(), out.clone());
        std::thread::spawn(move || work(&jobs, &state, &out))
    };
    // The requests answered from the text alone, with no check (the parts that fold, the
    // layout), are answered on a thread of their own: a long text keeps no message waiting
    // behind it here, not even `exit` (C2-F1).
    let (asked, quick_jobs) = mpsc::channel::<(Json, String, Json, Option<u64>)>();
    let quick = {
        let (state, out) = (state.clone(), out.clone());
        std::thread::spawn(move || {
            for (id, method, params, revision) in quick_jobs {
                send(&out, &answer_from_text(&state, id, &method, &params, revision));
            }
        })
    };
    let mut shut_down = false;
    let code = loop {
        let message = match read_message(&mut input) {
            Ok(Some(message)) => message,
            Ok(None) => break if shut_down { 0 } else { 1 },
            Err(error) => {
                let _ = writeln!(std::io::stderr(), "sg lsp: {}", crate::plain::message(&error.to_string()));
                break 1;
            }
        };
        let Ok(message) = json::parse(&message) else {
            send(&out, &error_reply(Json::Null, -32700, "the message is not JSON"));
            continue;
        };
        let method = message.get("method").as_str().unwrap_or("").to_string();
        let id = message.get("id").clone();
        let params = message.get("params");
        let is_request = !id.is_null();
        let version_of = |doc: &Json| match doc.get("version") {
            Json::Num(version) => *version as i64,
            _ => 0,
        };
        match method.as_str() {
            "initialize" => {
                let properties = params.get("capabilities").get("textDocument").get("codeAction").get("resolveSupport").get("properties");
                let places = params.get("capabilities").get("textDocument").get("signatureHelp").get("signatureInformation").get("parameterInformation").get("labelOffsetSupport");
                let mut locked = lock(&state);
                locked.resolves_edits = properties.as_array().iter().any(|property| property.as_str() == Some("edit"));
                locked.parameter_places = matches!(places, Json::Bool(true));
                // The most parts an editor shows folded, when it says (choice 2549).
                let folds = params.get("capabilities").get("textDocument").get("foldingRange").get("rangeLimit").as_u64();
                locked.folding_limit = folds.map(|limit| usize::try_from(limit).unwrap_or(usize::MAX));
                locked.refreshes_lenses = matches!(params.get("capabilities").get("workspace").get("codeLens").get("refreshSupport"), Json::Bool(true));
                drop(locked);
                send(&out, &reply(id, capabilities()));
            }
            "shutdown" => {
                shut_down = true;
                send(&out, &reply(id, Json::Null));
            }
            "exit" => break if shut_down { 0 } else { 1 },
            "textDocument/didOpen" => {
                let doc = params.get("textDocument");
                if let (Some(uri), Some(text)) = (doc.get("uri").as_str(), doc.get("text").as_str()) {
                    if let Some(path) = uri_to_path(uri) {
                        if is_settings(&path) {
                            publish_settings(&out, uri, text);
                        }
                        lock(&state).hold(path, uri, text, version_of(doc));
                        let _ = changed.send(Job::Changed);
                    }
                }
            }
            "textDocument/didChange" => {
                let uri = params.get("textDocument").get("uri").as_str().unwrap_or("");
                // The whole text comes with each change (`textDocumentSync` 1): the last is kept.
                let text = params.get("contentChanges").as_array().iter().rev().find_map(|change| change.get("text").as_str());
                if let (Some(path), Some(text)) = (uri_to_path(uri), text) {
                    if is_settings(&path) {
                        publish_settings(&out, uri, text);
                    }
                    let mut state = lock(&state);
                    if state.docs.contains_key(&path) {
                        state.hold(path, uri, text, version_of(params.get("textDocument")));
                    }
                    drop(state);
                    let _ = changed.send(Job::Changed);
                }
            }
            "textDocument/didClose" => {
                if let Some(path) = params.get("textDocument").get("uri").as_str().and_then(uri_to_path) {
                    // What was shown in an `sg.format` goes with it.
                    if is_settings(&path) {
                        publish_settings(&out, params.get("textDocument").get("uri").as_str().unwrap_or(""), "");
                    }
                    lock(&state).docs.remove(&path);
                    let _ = changed.send(Job::Changed);
                }
            }
            "textDocument/didSave" => {
                let _ = changed.send(Job::Changed);
            }
            // The editor takes a request back: one the worker has not started is not answered
            // but refused, as the protocol asks.
            "$/cancelRequest" => {
                let key = params.get("id").to_string();
                let mut state = lock(&state);
                if state.waiting.contains(&key) {
                    state.cancelled.insert(key);
                }
            }
            // What is answered from a check goes to the worker, which checks first if a change
            // waits: the fixes are those of the text the editor has now.
            "textDocument/codeAction" | "codeAction/resolve" | "textDocument/hover" | "textDocument/definition" | "textDocument/declaration" | "textDocument/typeDefinition" | "textDocument/documentSymbol" | "textDocument/references" | "textDocument/documentHighlight" | "textDocument/prepareRename" | "textDocument/rename" | "textDocument/completion" | "textDocument/signatureHelp" | "textDocument/semanticTokens/full" | "textDocument/inlayHint" | "textDocument/codeLens" | "textDocument/prepareCallHierarchy" | "callHierarchy/incomingCalls" | "callHierarchy/outgoingCalls" | "textDocument/implementation" | "workspace/symbol" if is_request => {
                // The calls of a function are asked of an item of the hierarchy, which has a URI.
                let uri = params.get("textDocument").get("uri").as_str().or_else(|| params.get("item").get("uri").as_str());
                let about = uri.and_then(uri_to_path);
                let mut locked = lock(&state);
                let about = about.map(|path| {
                    let revision = locked.docs.get(&path).map(|doc| doc.revision);
                    (path, revision)
                });
                locked.waiting.insert(id.to_string());
                drop(locked);
                let _ = changed.send(Job::Ask(Ask { id, method, params: params.clone(), about }));
            }
            // The parts that fold are found by the tokens of the text, with no check (choice 2549).
            // Answered of the text as it is now: one changed before the answer is refused.
            "textDocument/foldingRange" | "textDocument/formatting" | "textDocument/rangeFormatting" if is_request || method != "textDocument/foldingRange" => {
                let path = params.get("textDocument").get("uri").as_str().and_then(uri_to_path);
                let revision = path.and_then(|path| lock(&state).docs.get(&path).map(|doc| doc.revision));
                let _ = asked.send((id, method, params.clone(), revision));
            }
            // The editor's answer to a request of the server (`workspace/codeLens/refresh`), which
            // needs nothing more.
            _ if message.get("method").is_null() && matches!(&message, Json::Obj(members) if members.iter().any(|(key, _)| key == "result" || key == "error")) => {}
            _ if is_request => send(&out, &error_reply(id, -32601, &format!("`{method}` is not served"))),
            _ => {}
        }
    };
    drop(changed);
    drop(asked);
    // What is being done is finished, but a long check is not waited for (C2-F2).
    let waited = std::time::Instant::now();
    while !(checker.is_finished() && quick.is_finished()) && waited.elapsed() < LAST_WAIT {
        std::thread::sleep(Duration::from_millis(5));
    }
    code
}

/// The reply to a request answered from the text alone: the parts that fold (found by the
/// tokens of the text, with no check, choice 2549) or the edits that lay it out.
fn answer_from_text(state: &Arc<Mutex<State>>, id: Json, method: &str, params: &Json, revision: Option<u64>) -> Json {
    let path = params.get("textDocument").get("uri").as_str().and_then(uri_to_path);
    if path.and_then(|path| lock(state).docs.get(&path).map(|doc| doc.revision)) != revision {
        return error_reply(id, -32801, "the text has changed since this was asked");
    }
    if method == "textDocument/foldingRange" {
        let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| folding_ranges(state, params)));
        return reply(id, found.ok().flatten().unwrap_or(Json::Null));
    }
    let lines = (method == "textDocument/rangeFormatting").then(|| {
        let range = params.get("range");
        let (start, end) = (range.get("start"), range.get("end"));
        let first = start.get("line").as_u64().unwrap_or(0) as usize;
        let mut last = end.get("line").as_u64().unwrap_or(0) as usize;
        // A range that ends at the start of a line leaves that line out.
        if end.get("character").as_u64() == Some(0) && last > first {
            last -= 1;
        }
        (first, last)
    });
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| format_edits(state, params, lines))) {
        Ok(Ok(edits)) => reply(id, edits),
        Ok(Err(message)) => error_reply(id, -32803, &message),
        Err(_) => error_reply(id, -32803, "the layout stopped: this is a mistake in sg"),
    }
}

/// The worker: the checks, each once the texts have been quiet for a while, and the requests
/// answered from a check, in the order they came.
fn work(jobs: &mpsc::Receiver<Job>, state: &Arc<Mutex<State>>, out: &Out) {
    // Whether a change waits to be checked.
    let mut unchecked = false;
    loop {
        let job = match unchecked {
            // Changes that come close together are checked once.
            true => match jobs.recv_timeout(QUIET) {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => {
                    check_open(state, out);
                    unchecked = false;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            },
            false => match jobs.recv() {
                Ok(job) => job,
                Err(_) => return,
            },
        };
        match job {
            Job::Changed => unchecked = true,
            Job::Ask(ask) => {
                // The answer is of the texts as they are now: the quiet time is not waited for.
                // What may be written at the cursor is found by a check of its own (choice
                // 2527): the one of the change still waits for the quiet time.
                if unchecked && !matches!(ask.method.as_str(), "textDocument/completion" | "textDocument/signatureHelp") {
                    check_open(state, out);
                    unchecked = false;
                }
                answer(state, out, ask);
            }
        }
    }
}

/// The reply to a request the worker answers, or its refusal: taken back by the editor
/// (`RequestCancelled`), or asked about a text that is no longer the one the editor holds
/// (`ContentModified`).
fn answer(state: &Arc<Mutex<State>>, out: &Out, ask: Ask) {
    let key = ask.id.to_string();
    let (cancelled, modified) = {
        let mut state = lock(state);
        state.waiting.remove(&key);
        let modified = ask.about.as_ref().is_some_and(|(path, revision)| state.docs.get(path).map(|doc| doc.revision) != *revision);
        (state.cancelled.remove(&key), modified)
    };
    let message = match (cancelled, modified, ask.method.as_str()) {
        (true, _, _) => error_reply(ask.id, -32800, "the request was taken back"),
        (false, true, _) => error_reply(ask.id, -32801, "the text has changed since this was asked"),
        (false, false, "textDocument/codeAction") => {
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| code_actions(state, &ask.params)));
            reply(ask.id, found.unwrap_or(Json::Arr(Vec::new())))
        }
        // An edit that cannot be made is refused with why, which the editor shows.
        (false, false, method @ ("textDocument/prepareRename" | "textDocument/rename" | "codeAction/resolve")) => {
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match method {
                "textDocument/prepareRename" => prepare_rename(state, &ask.params),
                "textDocument/rename" => rename_at(state, &ask.params),
                _ => resolve_action(state, &ask.params),
            }));
            match found {
                Ok(Ok(found)) => reply(ask.id, found),
                Ok(Err(why)) => error_reply(ask.id, -32803, &why),
                Err(_) => error_reply(ask.id, -32803, "the rename stopped: this is a mistake in sg"),
            }
        }
        (false, false, "workspace/symbol") => {
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| workspace_symbols(state, &ask.params)));
            reply(ask.id, found.unwrap_or(Json::Arr(Vec::new())))
        }
        // A mistake in what answers must not end the worker: such a request has no answer.
        (false, false, method @ ("textDocument/references" | "textDocument/documentHighlight" | "textDocument/hover" | "textDocument/definition" | "textDocument/declaration" | "textDocument/typeDefinition" | "textDocument/completion" | "textDocument/signatureHelp" | "textDocument/semanticTokens/full" | "textDocument/inlayHint" | "textDocument/prepareCallHierarchy" | "callHierarchy/incomingCalls" | "callHierarchy/outgoingCalls" | "textDocument/implementation" | "textDocument/codeLens" | "textDocument/documentSymbol")) => {
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match method {
                "textDocument/references" | "textDocument/documentHighlight" => references(state, &ask.params, method == "textDocument/documentHighlight"),
                "textDocument/completion" => completion(state, &ask.params),
                "textDocument/signatureHelp" => signature_help(state, &ask.params),
                "textDocument/semanticTokens/full" => semantic_tokens(state, &ask.params),
                "textDocument/inlayHint" => inlay_hints(state, &ask.params),
                "textDocument/prepareCallHierarchy" | "callHierarchy/incomingCalls" | "callHierarchy/outgoingCalls" => call_hierarchy(state, method, &ask.params),
                "textDocument/implementation" => implementation(state, &ask.params),
                "textDocument/codeLens" => code_lenses(state, &ask.params),
                "textDocument/documentSymbol" => document_symbols(state, &ask.params),
                _ => at_cursor(state, method, &ask.params),
            }));
            reply(ask.id, found.ok().flatten().unwrap_or(Json::Null))
        }
        (false, false, method) => error_reply(ask.id, -32601, &format!("`{method}` is not served")),
    };
    send(out, &message);
}

fn lock(state: &Arc<Mutex<State>>) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn reply(id: Json, result: Json) -> Json {
    Json::obj(vec![("jsonrpc", Json::str("2.0")), ("id", id), ("result", result)])
}

fn error_reply(id: Json, code: i32, message: &str) -> Json {
    Json::obj(vec![("jsonrpc", Json::str("2.0")), ("id", id), ("error", Json::obj(vec![("code", Json::num(code)), ("message", Json::str(message))]))])
}

fn capabilities() -> Json {
    Json::obj(vec![
        (
            "capabilities",
            Json::obj(vec![
                // The one way a column is counted here (choice 2486): the protocol's own.
                ("positionEncoding", Json::str("utf-16")),
                ("textDocumentSync", Json::obj(vec![("openClose", Json::Bool(true)), ("change", Json::num(1)), ("save", Json::Bool(true))])),
                ("codeActionProvider", Json::obj(vec![("codeActionKinds", Json::Arr(vec![Json::str("quickfix")])), ("resolveProvider", Json::Bool(true))])),
                ("documentFormattingProvider", Json::Bool(true)),
                ("documentRangeFormattingProvider", Json::Bool(true)),
                ("hoverProvider", Json::Bool(true)),
                ("definitionProvider", Json::Bool(true)),
                ("declarationProvider", Json::Bool(true)),
                ("implementationProvider", Json::Bool(true)),
                ("callHierarchyProvider", Json::Bool(true)),
                ("typeDefinitionProvider", Json::Bool(true)),
                ("documentSymbolProvider", Json::Bool(true)),
                ("referencesProvider", Json::Bool(true)),
                ("documentHighlightProvider", Json::Bool(true)),
                ("renameProvider", Json::obj(vec![("prepareProvider", Json::Bool(true))])),
                ("completionProvider", Json::obj(vec![("triggerCharacters", Json::Arr(vec![Json::str(".")])), ("resolveProvider", Json::Bool(false))])),
                ("signatureHelpProvider", Json::obj(vec![("triggerCharacters", Json::Arr(vec![Json::str("("), Json::str(",")])), ("retriggerCharacters", Json::Arr(vec![Json::str(")")]))])),
                // The colours of the names, of a whole file at a time (choice 2546).
                (
                    "semanticTokensProvider",
                    Json::obj(vec![
                        ("legend", Json::obj(vec![("tokenTypes", Json::Arr(semantic::TYPES.iter().map(|name| Json::str(*name)).collect())), ("tokenModifiers", Json::Arr(semantic::MODIFIERS.iter().map(|name| Json::str(*name)).collect()))])),
                        ("full", Json::Bool(true)),
                        ("range", Json::Bool(false)),
                    ]),
                ),
                ("foldingRangeProvider", Json::Bool(true)),
                // The types of the variables `var` and `for` declare (choice 2547).
                ("inlayHintProvider", Json::Bool(true)),
                ("codeLensProvider", Json::obj(vec![("resolveProvider", Json::Bool(false))])),
                // The declarations of the programs checked (choice 2550).
                ("workspaceSymbolProvider", Json::Bool(true)),
            ]),
        ),
        ("serverInfo", Json::obj(vec![("name", Json::str("sg")), ("version", Json::str(env!("CARGO_PKG_VERSION")))])),
    ])
}

/// Whether the file is an `sg.format` (2466).
fn is_settings(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == crate::fmt::FILE)
}

/// The lines of an `sg.format` that could not be taken, shown in it as warnings (2466).
fn publish_settings(out: &Out, uri: &str, text: &str) {
    // As `sg fmt` reads it: past its limit it is not read, and one warning says so (choice 2606).
    let warnings = match text.len() as u64 > crate::fmt::MAX_SETTINGS_BYTES {
        true => vec![crate::fmt::too_large()],
        false => crate::fmt::parse_settings(text).1,
    };
    let lines: Vec<&str> = text.lines().collect();
    let diagnostics = warnings
        .iter()
        .map(|warning| {
            let line = warning.line.saturating_sub(1) as u64;
            let width = lines.get(line as usize).map_or(0, |text| text.encode_utf16().count()) as u64;
            Json::obj(vec![("range", range_json((line, 0, line, width))), ("severity", Json::num(2)), ("source", Json::str("sg fmt")), ("message", Json::str(warning.message.clone()))])
        })
        .collect();
    let params = Json::obj(vec![("uri", Json::str(uri)), ("diagnostics", Json::Arr(diagnostics))]);
    send(out, &Json::obj(vec![("jsonrpc", Json::str("2.0")), ("method", Json::str("textDocument/publishDiagnostics")), ("params", params)]));
}

/// The edits that lay out an open file as its `sg.format` says (2462): one for each piece of
/// lines that changes, whole lines, so that what did not change is not touched. `lines`: only
/// the pieces that meet these lines.
fn format_edits(state: &Arc<Mutex<State>>, params: &Json, lines: Option<(usize, usize)>) -> Result<Json, String> {
    let uri = params.get("textDocument").get("uri").as_str().unwrap_or("");
    let path = uri_to_path(uri).ok_or_else(|| format!("`{uri}` is not a file"))?;
    let (text, unused) = {
        let state = lock(state);
        let text = match state.docs.get(&path) {
            Some(doc) => doc.text.clone(),
            None => crate::reading::source(&path, None)?,
        };
        // The `use` lines the last check found, if it checked this text.
        let unused = state.unused.get(&path).filter(|(checked, _)| *checked == text).map(|(_, spans)| spans.clone()).unwrap_or_default();
        (text, unused)
    };
    let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let settings = crate::fmt::find_settings(&folder).map_or_else(crate::fmt::Settings::default, |file| crate::fmt::read_settings(&file).0);
    let pieces = crate::fmt::changed(&text, &settings, &unused).map_err(|diag| diag.shown_msg())?;
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    let line_count = if text.ends_with('\n') || text.is_empty() { starts.len() - 1 } else { starts.len() };
    let edits = pieces
        .into_iter()
        .filter(|piece| lines.is_none_or(|(first, last)| piece.first <= last && piece.last > first))
        .map(|piece| {
            let start = (piece.first as u64, 0);
            // The end of the file, when its last line has no end.
            let end = if piece.last >= line_count && !text.ends_with('\n') && !text.is_empty() {
                let last = line_count - 1;
                (last as u64, text[starts[last]..].trim_end_matches('\r').encode_utf16().count() as u64)
            } else {
                (piece.last as u64, 0)
            };
            Json::obj(vec![("range", range_json((start.0, start.1, end.0, end.1))), ("newText", Json::str(piece.text))])
        })
        .collect();
    Ok(Json::Arr(edits))
}

/// What a file is checked as part of: the folder of the program it belongs to, the nearest
/// above it with a `main.sg`; or, when a package comes first, the folder of the package, whose
/// `sg.project` has a `package` line (choice 2511); or else the file itself.
pub(crate) fn program_of(file: &Path) -> PathBuf {
    let mut folder = file.parent();
    for _ in 0..MAX_UP {
        let Some(dir) = folder else { break };
        if dir.join("main.sg").is_file() || is_package(dir) {
            return dir.to_path_buf();
        }
        folder = dir.parent();
    }
    file.to_path_buf()
}

/// Whether the folder is a package's own: its `sg.project` says where the package is fetched
/// from.
fn is_package(dir: &Path) -> bool {
    dir.join(crate::project::FILE).is_file() && matches!(crate::project::read(dir), Ok(Some(project)) if project.package.is_some())
}

/// Whether every module of what `program_of` gave is read with it (choice 2481): of a program's
/// folder, yes; of a package, only those its files use, since the folders of a package hold its
/// tests as programs of their own; of a file, those it uses.
pub(crate) fn reads_every_module(root: &Path) -> bool {
    root.join("main.sg").is_file()
}

/// The folder of the cache of packages, as it is written and, when that differs, as the system
/// names it: a file in it is the code of a library, which no one edits (its folders are
/// sealed).
fn cache_folders() -> Vec<PathBuf> {
    let Ok(cache) = crate::fetch::cache() else { return Vec::new() };
    let real = std::fs::canonicalize(&cache).ok();
    // On Windows the system's name is verbatim (`\\?\C:\...`), and the editor names a file
    // without it: both are kept.
    let mut folders = vec![cache];
    for folder in real.iter().flat_map(|real| [real.clone(), without_verbatim(real)]).chain([without_verbatim(&folders[0])]) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// The folder the files of the language's own module are in for the editor (choice 2479),
/// written into the cache the first time a request needs it.
fn std_folder(state: &mut State) -> Option<PathBuf> {
    if state.std_folder.is_none() {
        state.std_folder = Some(crate::fetch::std_on_disk(&crate::source::std_files()).ok());
    }
    state.std_folder.clone().flatten()
}

/// The name a file has in a check. A file of the language's own module that the editor opened
/// from the cache (`<cache>/std/<sha256>/time.sg`, choice 2479) is read as `<built-in>/std/time.sg`,
/// of whichever version of `sg` wrote it: what differs from the text read is not answered.
fn read_as(path: &Path, cache: &[PathBuf]) -> PathBuf {
    let of_std = cache.iter().any(|folder| path.parent().and_then(Path::parent) == Some(folder.join("std").as_path()));
    match (of_std, path.file_name().and_then(|name| name.to_str())) {
        (true, Some(name)) => PathBuf::from(format!("<built-in>/std/{name}")),
        _ => path.to_path_buf(),
    }
}

/// Whether a file lies in the cache of packages.
fn in_cache(path: &Path, cache: &[PathBuf]) -> bool {
    cache.iter().any(|folder| path.starts_with(folder)) || std::fs::canonicalize(path).is_ok_and(|real| cache.iter().any(|folder| real.starts_with(folder)))
}

/// The texts the editor has open now, for a check that starts.
fn opened(state: &Arc<Mutex<State>>) -> Opened {
    let mut state = lock(state);
    state.generation += 1;
    Opened {
        texts: state.docs.iter().map(|(path, doc)| (path.clone(), doc.text.clone())).collect(),
        marks: state.docs.iter().map(|(path, doc)| (path.clone(), Mark { uri: doc.uri.clone(), version: doc.version, revision: doc.revision })).collect(),
        generation: state.generation,
        cache: cache_folders(),
    }
}

/// Checks the program of every open file and shows what was found.
fn check_open(state: &Arc<Mutex<State>>, out: &Out) {
    let open = opened(state);
    let found = analyse(&open);
    publish(state, out, &open, found);
}

/// A program with a file open, read and not yet checked.
struct Read {
    root: PathBuf,
    /// The open files that belong to it.
    open: Vec<PathBuf>,
    /// The program, or why it could not be read; `None` when the reading itself stopped.
    sources: Option<Result<Sources, String>>,
}

impl Read {
    /// Whether the program reads `file` as one of its own.
    fn reads(&self, file: &Path) -> bool {
        matches!(&self.sources, Some(Ok(sources)) if sources.files.iter().any(|read| Path::new(&read.path) == file))
    }
}

/// Reads and checks the program of every open file. An `sg.format` is no program, and neither
/// is a file of a package in the cache. A file that is a program of its own by where it lies,
/// and that another program with a file open reads as one of its modules, belongs to that
/// program and is not checked alone.
fn analyse(open: &Opened) -> Vec<Analysis> {
    let mut programs: Vec<Read> = Vec::new();
    let mut paths: Vec<&PathBuf> = open.texts.keys().filter(|path| !is_settings(path) && !in_cache(path, &open.cache)).collect();
    paths.sort();
    for path in paths {
        // A file of the sources of the language's own module is read with the whole module
        // (choice 2512).
        let root = match path.parent() {
            Some(folder) if crate::source::is_std_source_folder(folder) => folder.to_path_buf(),
            _ => program_of(path),
        };
        match programs.iter_mut().find(|program| program.root == root) {
            Some(program) => program.open.push(path.clone()),
            None => programs.push(Read { root, open: vec![path.clone()], sources: None }),
        }
    }
    for program in &mut programs {
        // Every module of the folder, and the tests of each file (choice 2481).
        program.sources = std::panic::catch_unwind(|| match crate::source::is_std_source_folder(&program.root) {
            true => crate::source::load_std_over(&program.root, &open.texts),
            false => crate::load_over(&program.root, reads_every_module(&program.root), &open.texts),
        })
        .ok();
    }
    // An open file of a package that the package's own files do not reach is read alone.
    let mut unread: Vec<PathBuf> = Vec::new();
    for program in programs.iter_mut().filter(|program| program.root.is_dir() && !reads_every_module(&program.root) && program.sources.as_ref().is_some_and(|read| read.is_ok())) {
        let (read, left): (Vec<PathBuf>, Vec<PathBuf>) = std::mem::take(&mut program.open).into_iter().partition(|file| program.reads(file));
        program.open = read;
        unread.extend(left);
    }
    programs.retain(|program| !program.open.is_empty());
    for file in unread {
        let sources = std::panic::catch_unwind(|| crate::load_over(&file, false, &open.texts)).ok();
        programs.push(Read { root: file.clone(), open: vec![file], sources });
    }
    // A file read alone, or a package read on its own, is read with a program that reads it, when
    // one is open: there it is checked as that program uses it (choice 2511).
    let own_roots: Vec<PathBuf> = programs.iter().filter(|program| !reads_every_module(&program.root)).map(|program| program.root.clone()).collect();
    for root in own_roots {
        let own = programs.iter().find(|program| program.root == root).expect("it was listed");
        // Two files that read each other stay two programs.
        let Some(owner) = programs.iter().position(|program| program.root != root && own.open.iter().all(|file| program.reads(file)) && !own.reads(&program.root)) else { continue };
        let moved = own.open.clone();
        programs[owner].open.extend(moved);
        programs.retain(|program| program.root != root);
    }
    programs.into_iter().map(|program| examined(program, open)).collect()
}

/// What is shown when the check itself stopped.
fn stopped() -> Diag {
    Diag::error(Span::new(0, 0), "the checker stopped: this is a mistake in sg").note("please report it, with the program it was checking")
}

/// Checks a program that was read, and keeps what was found.
fn examined(program: Read, open: &Opened) -> Analysis {
    let mut analysis = Analysis { root: program.root, generation: open.generation, inputs: Vec::new(), sources: None, wrong: Vec::new(), unused_uses: Vec::new(), index: None, open: program.open };
    let version = |path: &Path| open.marks.get(path).map(|mark| mark.version);
    match program.sources {
        None => analysis.wrong.push(stopped()),
        Some(Err(message)) => analysis.wrong.push(Diag::error(Span::new(0, 0), message)),
        Some(Ok(sources)) => {
            analysis.inputs = sources.files.iter().filter(|file| !file.path.starts_with("<built-in>")).map(|file| Input { path: PathBuf::from(&file.path), version: version(Path::new(&file.path)) }).collect();
            // A mistake in the checker must not end the thread that checks, which would leave
            // what it showed last for ever (1596).
            // The index is built there too, while the checked tree is at hand; a mistake in
            // building it leaves the check with no index, and what is wrong is shown all the same.
            let indexed = |prog: &crate::ast::Program, decls: &crate::check::Decls| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Index::build(prog, decls, &sources, &open.cache))).ok();
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::examine(&sources, indexed))) {
                Ok(found) => (analysis.wrong, analysis.unused_uses, analysis.index) = (found.wrong, found.unused_uses, found.seen.flatten()),
                Err(_) => analysis.wrong.push(stopped()),
            }
            analysis.sources = Some(sources);
        }
    }
    if analysis.inputs.is_empty() {
        analysis.inputs = analysis.open.iter().map(|path| Input { path: path.clone(), version: version(path) }).collect();
    }
    analysis
}

/// Keeps what the checks found, and shows it unless a text has changed since they started:
/// the check of the newer texts is on its way, and what is shown is never of a text the editor
/// no longer has.
fn publish(state: &Arc<Mutex<State>>, out: &Out, open: &Opened, analyses: Vec<Analysis>) {
    let uri_of = |path: &Path| open.marks.get(path).map_or_else(|| path_to_uri(path), |mark| mark.uri.clone());
    let mut found: HashMap<String, Vec<(Json, Vec<Fixable>)>> = HashMap::new();
    let mut checked: Vec<String> = Vec::new();
    let mut unused: Vec<(PathBuf, Option<Unused>)> = Vec::new();
    for analysis in &analyses {
        let mut first: Vec<&PathBuf> = analysis.open.iter().collect();
        first.sort();
        let fallback = uri_of(first[0]);
        checked.extend(analysis.open.iter().map(|file| uri_of(file)));
        let known = std::cell::RefCell::new(HashMap::new());
        let places = Places { sources: analysis.sources.as_ref(), fallback: &fallback, uri_of: &uri_of, cache: &open.cache, known: &known };
        // What a mistake is shown as is made inside the guard too (1596).
        let shown = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Every mistake the check found, each with the fix of its own (choice 2477); past
            // the most a file or the check shows, how many more a file has (C2-F2).
            let mut shown: Vec<(String, Json, Vec<Fixable>)> = Vec::new();
            let mut counted: Vec<(String, usize, usize)> = Vec::new();
            let mut file_at: HashMap<String, usize> = HashMap::new();
            for diag in &analysis.wrong {
                let uri = places.of(diag.span).0 .0;
                let at = *file_at.entry(uri.clone()).or_insert_with(|| {
                    counted.push((uri, 0, 0));
                    counted.len() - 1
                });
                if counted[at].1 < crate::diag::MOST_TOLD && shown.len() < MOST_SHOWN {
                    counted[at].1 += 1;
                    shown.push(diagnostic_of(diag, &places));
                } else {
                    counted[at].2 += 1;
                }
            }
            for (uri, _, more) in counted.into_iter().filter(|(_, _, more)| *more > 0) {
                let message = Json::str(crate::diag::more_not_shown(more));
                shown.push((uri, Json::obj(vec![("range", range_json((0, 0, 0, 0))), ("severity", Json::num(1)), ("source", Json::str("sg")), ("message", message)]), Vec::new()));
            }
            // With no mistake, each `use` that brings no name is shown dimmed, in the files
            // open in the editor (choice 2256).
            let dimmed = analysis.unused_uses.iter().map(|span| places.of(*span).0).filter(|(uri, _)| analysis.open.iter().any(|file| uri_of(file) == *uri));
            shown.extend(dimmed.map(|(uri, range)| (uri, unused_use(range), Vec::new())));
            shown
        }));
        let shown = shown.unwrap_or_else(|_| vec![diagnostic_of(&stopped(), &Places { sources: None, ..places })]);
        drop(known);
        for (uri, diagnostic, fix) in shown {
            found.entry(uri).or_default().push((diagnostic, fix));
        }
        // The `use` lines `sg fmt` may take away: those of a check that found no mistake.
        for file in &analysis.open {
            let spans = analysis.sources.as_ref().filter(|_| analysis.wrong.is_empty()).and_then(|sources| {
                let read = sources.files.iter().find(|read| Path::new(&read.path) == *file)?;
                let spans = analysis.unused_uses.iter().filter(|span| span.start >= read.start && span.start <= read.end).map(|span| Span::new(span.start - read.start, span.end - read.start));
                Some((open.texts.get(file)?.clone(), spans.collect()))
            });
            unused.push((file.clone(), spans));
        }
    }
    // Each name an open file writes against the naming rule, as `sg fmt` tells of it (2471): a
    // warning, never an error. A file that does not parse has its error shown above.
    for (path, text) in open.texts.iter().filter(|(path, _)| !is_settings(path) && !in_cache(path, &open.cache)) {
        let Ok(Ok(names)) = std::panic::catch_unwind(|| crate::fmt::misnamed(text)) else { continue };
        let lines = Lines::of(text);
        for name in names {
            found.entry(uri_of(path)).or_default().push((naming_warning(&lines, text, &name), Vec::new()));
        }
    }
    let mut state = lock(state);
    // The newest check of each program with a file open is kept, whatever is shown of it.
    state.latest.retain(|root, _| analyses.iter().any(|analysis| analysis.root == *root));
    state.indexed.retain(|root, _| analyses.iter().any(|analysis| analysis.root == *root));
    state.clean.retain(|root, _| analyses.iter().any(|analysis| analysis.root == *root));
    for analysis in analyses {
        let analysis = Arc::new(analysis);
        if analysis.index.is_some() {
            state.indexed.insert(analysis.root.clone(), analysis.clone());
            if analysis.wrong.is_empty() {
                state.clean.insert(analysis.root.clone(), analysis.clone());
            }
        }
        state.latest.insert(analysis.root.clone(), analysis);
    }
    let now = |doc: &Doc| Mark { uri: doc.uri.clone(), version: doc.version, revision: doc.revision };
    if state.docs.len() != open.marks.len() || state.docs.iter().any(|(path, doc)| open.marks.get(path) != Some(&now(doc))) {
        return;
    }
    for (file, spans) in unused {
        match spans {
            Some(spans) => state.unused.insert(file, spans),
            None => state.unused.remove(&file),
        };
    }
    let mut to_publish: Vec<String> = state.shown.iter().cloned().collect();
    to_publish.extend(checked);
    to_publish.extend(found.keys().cloned());
    to_publish.sort();
    to_publish.dedup();
    state.shown.clear();
    for uri in to_publish {
        let (diagnostics, fixes): (Vec<Json>, Vec<Vec<Fixable>>) = found.remove(&uri).unwrap_or_default().into_iter().unzip();
        if !diagnostics.is_empty() {
            state.shown.insert(uri.clone());
        }
        state.fixes.insert(uri.clone(), fixes.into_iter().flatten().collect());
        let params = Json::obj(vec![("uri", Json::str(uri)), ("diagnostics", Json::Arr(diagnostics))]);
        send(out, &Json::obj(vec![("jsonrpc", Json::str("2.0")), ("method", Json::str("textDocument/publishDiagnostics")), ("params", params)]));
    }
    // The lenses count the places of names, which a change of another file moves (choice 2556).
    if state.refreshes_lenses && state.indexed.values().any(|analysis| analysis.generation == open.generation) {
        state.sent += 1;
        let id = Json::str(format!("sg-{}", state.sent));
        send(out, &Json::obj(vec![("jsonrpc", Json::str("2.0")), ("id", id), ("method", Json::str("workspace/codeLens/refresh"))]));
    }
}

/// A name against the naming rule, shown as a warning.
fn naming_warning(lines: &Lines, text: &str, name: &crate::fmt::Misnamed) -> Json {
    Json::obj(vec![("range", range_json(lines.range(text, name.span))), ("severity", Json::num(2)), ("source", Json::str("sg fmt")), ("message", Json::str(name.message()))])
}

/// The lines and columns of the start and of the end of a span, as the protocol writes them.
type Range = (u64, u64, u64, u64);

/// How a place of a checked program is told to the editor.
#[derive(Clone, Copy)]
struct Places<'a> {
    sources: Option<&'a Sources>,
    /// The file a place in no file of the user's is shown in: the first open one of the program.
    fallback: &'a str,
    uri_of: &'a dyn Fn(&Path) -> String,
    cache: &'a [PathBuf],
    /// Of each file a place was asked in, by where it starts in the program: its URI, where
    /// its lines start and whether it lies in the cache, found once (C2-F2).
    known: &'a std::cell::RefCell<HashMap<usize, (String, Lines, bool)>>,
}

impl Places<'_> {
    /// Where a place of the program is: the URI of its file and its range there. A place in the
    /// language's own module, or in no file, is shown at the start of the first open file. So is
    /// a place in a package of the cache, whose files show nothing; where it really lies comes
    /// second then, for a link to it.
    fn of(&self, span: Span) -> ((String, Range), Option<(String, Range)>) {
        let nowhere = (self.fallback.to_string(), (0, 0, 0, 0));
        let Some(sources) = self.sources else { return (nowhere, None) };
        let file = sources.file_at(span.start);
        if file.path.starts_with("<built-in>") {
            return (nowhere, None);
        }
        let text = &sources.text[file.start..file.end];
        let start = span.start.clamp(file.start, file.end) - file.start;
        let end = span.end.clamp(file.start, file.end) - file.start;
        let mut known = self.known.borrow_mut();
        let (uri, lines, cached) = known.entry(file.start).or_insert_with(|| ((self.uri_of)(Path::new(&file.path)), Lines::of(text), in_cache(Path::new(&file.path), self.cache)));
        let there = (uri.clone(), lines.range(text, Span::new(start, end)));
        match *cached {
            true => (nowhere, Some(there)),
            false => (there, None),
        }
    }
}

fn range_json((line, character, end_line, end_character): Range) -> Json {
    let at = |line: u64, character: u64| Json::obj(vec![("line", Json::num(line as f64)), ("character", Json::num(character as f64))]);
    Json::obj(vec![("start", at(line, character)), ("end", at(end_line, end_character))])
}

/// A `use` that brings no name: a hint the editor shows as dimmed text (the tag
/// `Unnecessary`), not an error.
fn unused_use(range: Range) -> Json {
    Json::obj(vec![
        ("range", range_json(range)),
        ("severity", Json::num(4)),
        ("source", Json::str("sg")),
        ("message", Json::str("this `use` brings no name the file uses".to_string())),
        ("tags", Json::Arr(vec![Json::num(1)])),
    ])
}

fn diagnostic_of(diag: &Diag, places: &Places) -> (String, Json, Vec<Fixable>) {
    let ((uri, range), in_a_package) = places.of(diag.span);
    let mut message = diag.shown_msg();
    for note in &diag.notes {
        message.push('\n');
        message.push_str(&diag.shown(note));
    }
    if let Some(hint) = &diag.hint {
        message.push_str("\nhint: ");
        message.push_str(&crate::diag::worded(hint));
    }
    let mut members = vec![("range", range_json(range)), ("severity", Json::num(1)), ("source", Json::str("sg")), ("message", Json::str(message))];
    let linked = |(uri, range): (String, Range), message: &str| Json::obj(vec![("location", Json::obj(vec![("uri", Json::str(uri)), ("range", range_json(range))])), ("message", Json::str(message))]);
    let mut related = Vec::new();
    // What is wrong in a file of a package is shown in the program's file, with where it lies.
    related.extend(in_a_package.map(|there| linked(there, "it is here, in a package the program uses")));
    if let Some(second) = &diag.related {
        let ((second_uri, second_range), there) = places.of(second.0);
        related.push(linked(there.unwrap_or((second_uri, second_range)), &crate::diag::worded(&second.1)));
    }
    if !related.is_empty() {
        members.push(("relatedInformation", Json::Arr(related)));
    }
    let diagnostic = Json::obj(members);
    // A fix is an edit of a file of the user's: none is offered for a file of the cache. A
    // guess at a name is offered beside it, never as the one to make (choice 2525).
    let fixable = |fix: &crate::diag::Fix, preferred: bool| {
        let ((edit_uri, edit_range), None) = places.of(fix.span) else { return None };
        let edit = Json::obj(vec![("range", range_json(edit_range)), ("newText", Json::str(fix.text.clone()))]);
        let title = match (&diag.hint, preferred) {
            (_, false) => format!("sg: did you mean `{}`?", fix.text),
            (Some(hint), true) => format!("sg: {}", crate::diag::worded(hint)),
            (None, true) => "sg: apply the fix".to_string(),
        };
        Some(Fixable { range, diagnostic: diagnostic.clone(), title, edit: Json::obj(vec![("changes", Json::obj(vec![(edit_uri.as_str(), Json::Arr(vec![edit]))]))]), preferred })
    };
    let fixes = diag.fix.iter().filter_map(|fix| fixable(fix, true)).chain(diag.guess.iter().filter_map(|guess| fixable(guess, false))).collect();
    (uri, diagnostic, fixes)
}

/// A file of a check that has an index, as a request about a place in it sees it.
struct Seen<'a> {
    sources: &'a Sources,
    /// The text of the file the index was made of.
    indexed: &'a str,
    /// How its places lie in the text the editor holds now (the same text, for a file that is
    /// not open or has not changed).
    shift: Shift,
    /// Where the files of the language's own module are on the disk, when a request needs them.
    std_folder: Option<PathBuf>,
    /// Of each file a place was asked in: the URI, the revision of the text the editor holds
    /// (with how its places moved from the checked text) and where the lines of that text
    /// start, found once for the many places a request gives (C2-F2).
    placing: std::cell::RefCell<HashMap<usize, Placing>>,
}

/// A file as `Seen` places in it: its URI, the revision of the editor's text with how places
/// moved into it, and where the lines of the text placed in start.
type Placing = (String, Option<(u64, Shift)>, Lines);

impl<'a> Seen<'a> {
    /// The text of a file of the program as it was checked.
    fn text_of(&self, file: usize) -> &'a str {
        let read = &self.sources.files[file];
        &self.sources.text[read.start..read.end]
    }

    /// Where a span of a file of the program is now, as the protocol tells a place: the URI of
    /// the file and the range. A file of the language's own module is the one written into the
    /// cache for the editor (choice 2479). `None` when the file has no place on the disk, or when
    /// the span touches what has changed in it since.
    fn location(&self, state: &State, file: usize, span: Span) -> Option<Json> {
        let (uri, range) = self.placed(state, file, span)?;
        Some(Json::obj(vec![("uri", Json::str(uri)), ("range", range_json(range))]))
    }

    /// The URI and the range of a span of a file of the program, as `location` tells them.
    fn placed(&self, state: &State, file: usize, span: Span) -> Option<(String, Range)> {
        let (uri, name, _) = self.placed_with(state, file, span, span)?;
        Some((uri, name))
    }

    /// Where a file of the program is on the disk.
    fn on_disk(&self, file: usize) -> Option<PathBuf> {
        let read = &self.sources.files[file];
        match crate::source::std_file_name(&read.path) {
            Some(name) => Some(self.std_folder.as_ref()?.join(name)),
            None if read.path.starts_with("<built-in>") => None,
            None => Some(PathBuf::from(&read.path)),
        }
    }

    /// The URI of a file of the program, the range of a name in it and that of the whole
    /// declaration it names: `None` when the name has changed since the check; the whole reaches
    /// over what was written in it.
    fn placed_with(&self, state: &State, file: usize, name: Span, whole: Span) -> Option<(String, Range, Range)> {
        let on_disk = self.on_disk(file)?;
        let path = on_disk.as_path();
        let checked = self.text_of(file);
        let doc = state.docs.get(path);
        let mut placing = self.placing.borrow_mut();
        let known = placing.get(&file).is_some_and(|(_, held, _)| held.map(|(revision, _)| revision) == doc.map(|doc| doc.revision));
        if !known {
            let found = match doc {
                Some(doc) => (doc.uri.clone(), Some((doc.revision, Shift::between(checked, &doc.text))), Lines::of(&doc.text)),
                None => (path_to_uri(path), None, Lines::of(checked)),
            };
            placing.insert(file, found);
        }
        let (uri, held, lines) = &placing[&file];
        Some(match (doc, held) {
            (Some(doc), Some((_, shift))) => (uri.clone(), lines.range(&doc.text, shift.span_to_new(name)?), lines.range(&doc.text, shift.span_around_to_new(whole))),
            _ => (uri.clone(), lines.range(checked, name), lines.range(checked, whole)),
        })
    }
}

/// The answer to a request about the place of the cursor: the type under it
/// (`textDocument/hover`), where the name under it is declared (`textDocument/definition`, and
/// `textDocument/declaration`, which is the same place), or
/// where the type of what is under it is declared (`textDocument/typeDefinition`). `None`: the
/// request has no answer, which the editor is told as `null`.
fn at_cursor(state: &Arc<Mutex<State>>, method: &str, params: &Json) -> Option<Json> {
    let path = params.get("textDocument").get("uri").as_str().and_then(uri_to_path)?;
    let position = params.get("position");
    let (line, column) = (position.get("line").as_u64()?, position.get("character").as_u64()?);
    let mut state = lock(state);
    // A going-to may land in the language's own module, whose files are then written for the
    // editor; a hover never writes anything.
    let std_folder = if method == "textDocument/hover" { None } else { std_folder(&mut state) };
    let (analysis, file) = newest_index(&state, &path)?;
    let (index, sources) = (analysis.index.as_ref()?, analysis.sources.as_ref()?);
    let indexed = &sources.text[sources.files[file].start..sources.files[file].end];
    let now = state.docs.get(&path).map_or(indexed, |doc| doc.text.as_str());
    let seen = Seen { sources, indexed, shift: Shift::between(indexed, now), std_folder, placing: Default::default() };
    let lines = Lines::of(now);
    // The place in the text the index was made of; none inside what has changed since.
    let at = seen.shift.to_old(lines.offset(now, line, column))?;
    // A name whose text has not changed, and neither has the byte on each side of it.
    let named = index.ref_at(file, at).filter(|named| seen.shift.span_to_new(named.span).is_some());
    match method {
        "textDocument/hover" => {
            let mut doc = String::new();
            let (span, shown) = match named {
                Some(named) => match &named.target {
                    Target::Symbol(id) => {
                        doc = index.told(*id);
                        (named.span, index.symbols[*id].shown.clone())
                    }
                    Target::Module(module) => (named.span, format!("module {module}")),
                    Target::Language(full) => match language_member(full) {
                        Some((signatures, told)) => {
                            doc = told;
                            (named.span, signatures)
                        }
                        None => (named.span, full.replace("std.", "")),
                    },
                },
                // No name: the smallest expression the cursor is in, when it is on a letter of it.
                None => {
                    let (span, ty) = index.type_at(file, at).filter(|_| seen.indexed.get(at..).and_then(|rest| rest.chars().next()).is_some_and(|c| !c.is_whitespace()))?;
                    (*span, ty.to_string().replace("std.", ""))
                }
            };
            let span = seen.shift.span_to_new(span)?;
            let mut value = format!("```sg\n{shown}\n```");
            if !doc.is_empty() {
                value.push_str("\n\n");
                value.push_str(&doc);
            }
            let contents = Json::obj(vec![("kind", Json::str("markdown")), ("value", Json::str(value))]);
            Some(Json::obj(vec![("contents", contents), ("range", range_json(lines.range(now, span)))]))
        }
        // In SG a name is declared where it is defined; a function of C is declared, and defined
        // as far as SG knows it, by the line of its `extern` block (choice 2522).
        "textDocument/definition" | "textDocument/declaration" => {
            let symbol = index.symbol(&named?.target)?;
            defined(&state, &seen, symbol)
        }
        "textDocument/typeDefinition" => {
            // The type of the name under the cursor, by the alias it is written with if it is;
            // or of the smallest expression there.
            let of_name = named.and_then(|named| index.symbol(&named.target)).and_then(|symbol| {
                let alias = index.written_alias(symbol, seen.text_of(symbol.file));
                alias.or_else(|| symbol.ty.as_ref().and_then(|ty| index.type_symbol(ty)))
            });
            let found = of_name.or_else(|| index.type_at(file, at).and_then(|(_, ty)| index.type_symbol(ty)))?;
            defined(&state, &seen, &index.symbols[found])
        }
        _ => None,
    }
}

/// What is shown over a member of a type of the language's own (choice 2480), from the rows of
/// its page: the signatures, one to a line, and as markdown what each does and where the page
/// tells of it. `None` for a member no page has a row for.
pub(crate) fn language_member(full: &str) -> Option<(String, String)> {
    // A function of the language's own is a row of no type (choice 2544).
    let (owner, name) = full.rsplit_once('.').unwrap_or(("", full));
    let rows = crate::help::member(owner, name);
    let first = rows.first()?;
    let mut signatures: Vec<&str> = Vec::new();
    let mut told: Vec<String> = Vec::new();
    for row in &rows {
        if !signatures.contains(&row.signature) {
            signatures.push(row.signature);
            told.push(markdown_text(row.summary));
        }
    }
    told.push(library_link(owner, first.address));
    Some((signatures.join("\n"), told.join("\n\n")))
}

/// The link under what is shown of a member of the language's own: to the place its page tells of
/// it, named by its type, or as a function of the language (choice 2544).
pub(crate) fn library_link(owner: &str, address: &str) -> String {
    match owner {
        "" => format!("[The functions of the language in the library]({address})"),
        _ => format!("[{} in the library]({address})", markdown_text(&format!("`{owner}`"))),
    }
}

/// The text of a comment as markdown that shows it as written: what is between backticks stays
/// code, and outside it every sign markdown reads is escaped, so that a comment of a package
/// shows no image and no link of its own, nor HTML.
pub(crate) fn markdown_text(text: &str) -> String {
    let parts: Vec<&str> = text.split('`').collect();
    // A backtick with no other to close it is a sign like the others.
    let closed = if parts.len() % 2 == 1 { parts.len() } else { parts.len() - 1 };
    let mut out = String::with_capacity(text.len() + 16);
    for (at, part) in parts.iter().enumerate() {
        if at > 0 {
            out.push_str(if at < closed { "`" } else { "\\`" });
        }
        if at % 2 == 1 && at < closed {
            out.push_str(part);
            continue;
        }
        for c in part.chars() {
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

/// What may be written at the cursor (`textDocument/completion`, choices 2527-2535): the text the
/// editor holds is checked with `check::HOLE` in place of the word the cursor is in, with the
/// program the file was last checked in, and what that check saw there is offered. Only the
/// name is written in, over the part of the word before the cursor.
fn completion(state: &Arc<Mutex<State>>, params: &Json) -> Option<Json> {
    let asked = Asked::of(state, params)?;
    let (start, items) = crate::complete::offered(&asked.root, asked.every, asked.texts, &asked.path, &read_as(&asked.path, &asked.cache), asked.at, &asked.cache)?;
    let (text, lines, at) = (&asked.text, Lines::of(&asked.text), asked.at);
    let range = range_json(lines.range(text, Span::new(start, at)));
    let items = items
        .into_iter()
        .map(|item| {
            let mut fields = vec![
                ("label", Json::str(item.label.clone())),
                ("kind", Json::num(item.kind)),
                ("detail", Json::str(item.detail)),
                ("sortText", Json::str(item.sort)),
                ("textEdit", Json::obj(vec![("range", range.clone()), ("newText", Json::str(item.label))])),
            ];
            if !item.doc.is_empty() {
                fields.push(("documentation", Json::obj(vec![("kind", Json::str("markdown")), ("value", Json::str(item.doc))])));
            }
            Json::obj(fields)
        })
        .collect();
    Some(Json::obj(vec![("isIncomplete", Json::Bool(false)), ("items", Json::Arr(items))]))
}

/// What a request about the place of the cursor is answered from by a check of its own, with
/// `check::HOLE` there (choice 2527): the texts the editor holds, and the program the file was
/// last checked in.
struct Asked {
    path: PathBuf,
    /// The text of the file, as the editor holds it.
    text: String,
    texts: HashMap<PathBuf, String>,
    root: PathBuf,
    every: bool,
    cache: Vec<PathBuf>,
    /// The place of the cursor in `text`.
    at: usize,
}

impl Asked {
    fn of(state: &Arc<Mutex<State>>, params: &Json) -> Option<Asked> {
        let path = params.get("textDocument").get("uri").as_str().and_then(uri_to_path)?;
        let position = params.get("position");
        let (line, column) = (position.get("line").as_u64()?, position.get("character").as_u64()?);
        let cache = cache_folders();
        if is_settings(&path) || in_cache(&path, &cache) {
            return None;
        }
        let (text, texts, root) = {
            let state = lock(state);
            let text = state.docs.get(&path)?.text.clone();
            let texts: HashMap<PathBuf, String> = state.docs.iter().map(|(path, doc)| (path.clone(), doc.text.clone())).collect();
            let root = state.latest.values().filter(|analysis| analysis.open.contains(&path)).max_by_key(|analysis| analysis.generation).map(|analysis| analysis.root.clone());
            (text, texts, root)
        };
        let at = Lines::of(&text).offset(&text, line, column);
        let root = root.unwrap_or_else(|| match path.parent() {
            Some(folder) if crate::source::is_std_source_folder(folder) => folder.to_path_buf(),
            _ => program_of(&path),
        });
        let every = reads_every_module(&root);
        Some(Asked { path, text, texts, root, every, cache, at })
    }
}

/// The parameters of the call the cursor is in (`textDocument/signatureHelp`, choice 2532): the
/// signatures of what is called, the one with a parameter at the cursor first, and the parameter
/// being written. Where a parameter is written in a signature is told by its place in it when the
/// editor reads that, else by its text.
fn signature_help(state: &Arc<Mutex<State>>, params: &Json) -> Option<Json> {
    let by_place = lock(state).parameter_places;
    let asked = Asked::of(state, params)?;
    let help = crate::signature::at_cursor(&asked.root, asked.every, asked.texts, &asked.path, &read_as(&asked.path, &asked.cache), asked.at, &asked.cache)?;
    let units = |text: &str| text.encode_utf16().count() as u32;
    let signatures = help
        .signatures
        .into_iter()
        .map(|signature| {
            let parameters = signature
                .parameters
                .iter()
                .map(|(start, end)| {
                    let label = match by_place {
                        true => Json::Arr(vec![Json::num(units(&signature.label[..*start])), Json::num(units(&signature.label[..*end]))]),
                        false => Json::str(signature.label[*start..*end].to_string()),
                    };
                    Json::obj(vec![("label", label)])
                })
                .collect();
            let mut fields = vec![("label", Json::str(signature.label.clone())), ("parameters", Json::Arr(parameters))];
            if !signature.doc.is_empty() {
                fields.push(("documentation", Json::obj(vec![("kind", Json::str("markdown")), ("value", Json::str(signature.doc))])));
            }
            Json::obj(fields)
        })
        .collect();
    Some(Json::obj(vec![("signatures", Json::Arr(signatures)), ("activeSignature", Json::num(help.active_signature as u32)), ("activeParameter", Json::num(help.active_parameter as u32))]))
}

/// The newest check that has an index and read the file, and the file's number in it: the file
/// by the name it has in a check.
fn newest_index(state: &State, path: &Path) -> Option<(Arc<Analysis>, usize)> {
    let read = read_as(path, &cache_folders());
    let analysis = state.indexed.values().filter(|analysis| analysis.sources.as_ref().is_some_and(|sources| sources.files.iter().any(|file| Path::new(&file.path) == read))).max_by_key(|analysis| analysis.generation)?.clone();
    let file = analysis.sources.as_ref()?.files.iter().position(|file| Path::new(&file.path) == read)?;
    Some((analysis, file))
}

/// How the protocol calls a kind of symbol.
fn symbol_kind(kind: SymbolKind) -> f64 {
    match kind {
        SymbolKind::Method => 6.0,
        SymbolKind::Field => 8.0,
        SymbolKind::Enum => 10.0,
        SymbolKind::Interface => 11.0,
        SymbolKind::Function => 12.0,
        SymbolKind::Static | SymbolKind::CVariable | SymbolKind::Parameter | SymbolKind::Local => 13.0,
        SymbolKind::Const => 14.0,
        SymbolKind::Variant => 22.0,
        SymbolKind::Struct => 23.0,
        SymbolKind::Alias | SymbolKind::TypeParameter => 26.0,
    }
}

/// What a file declares, as the editor shows it in its outline (`textDocument/documentSymbol`):
/// each type with its fields, variants and methods inside it, and what a variant carries inside
/// the variant, and its tests. From the newest check that read the file, placed in the text the editor has now:
/// a declaration whose name has changed since is left out, one whose body has changed reaches
/// over what was written in it.
fn document_symbols(state: &Arc<Mutex<State>>, params: &Json) -> Option<Json> {
    let path = params.get("textDocument").get("uri").as_str().and_then(uri_to_path)?;
    let state = lock(state);
    let (analysis, file) = newest_index(&state, &path)?;
    let (index, sources) = (analysis.index.as_ref()?, analysis.sources.as_ref()?);
    let indexed = &sources.text[sources.files[file].start..sources.files[file].end];
    let now = state.docs.get(&path).map_or(indexed, |doc| doc.text.as_str());
    let shift = Shift::between(indexed, now);
    let lines = Lines::of(now);
    let mut inside: HashMap<usize, Vec<usize>> = HashMap::new();
    for (id, symbol) in index.symbols.iter().enumerate() {
        if let Some(container) = symbol.container.filter(|_| symbol.file == file) {
            inside.entry(container).or_default().push(id);
        }
    }
    fn shown(id: usize, index: &Index, inside: &HashMap<usize, Vec<usize>>, shift: &Shift, lines: &Lines, now: &str) -> Option<Json> {
        let symbol = &index.symbols[id];
        let name = shift.span_to_new(symbol.name_span)?;
        let range = shift.span_around_to_new(symbol.range);
        let mut members = inside.get(&id).cloned().unwrap_or_default();
        members.sort_by_key(|member| index.symbols[*member].name_span.start);
        let children: Vec<Json> = members.into_iter().filter_map(|member| shown(member, index, inside, shift, lines, now)).collect();
        let mut fields = vec![
            ("name", Json::str(symbol.name.clone())),
            ("detail", Json::str(symbol.shown.clone())),
            ("kind", Json::num(symbol_kind(symbol.kind))),
            ("range", range_json(lines.range(now, range))),
            ("selectionRange", range_json(lines.range(now, name))),
        ];
        if !children.is_empty() {
            fields.push(("children", Json::Arr(children)));
        }
        Some(Json::obj(fields))
    }
    let known = index.files.get(file)?;
    let mut outline: Vec<(usize, Json)> = known.outline.iter().filter_map(|id| Some((index.symbols[*id].range.start, shown(*id, index, &inside, &shift, &lines, now)?))).collect();
    // The tests, among the declarations in the order they are written: `test half` and
    // `test "a name"`, named by what is written after `test` (choice 2806).
    for test in &known.tests {
        let Some(name) = shift.span_to_new(test.name_span) else { continue };
        let range = shift.span_around_to_new(test.range);
        let written = now[name.start..name.end].to_string();
        outline.push((test.range.start, Json::obj(vec![
            ("name", Json::str(written.clone())),
            ("detail", Json::str(format!("test {written}"))),
            ("kind", Json::num(12)),
            ("range", range_json(lines.range(now, range))),
            ("selectionRange", range_json(lines.range(now, name))),
        ])));
    }
    outline.sort_by_key(|(start, _)| *start);
    Some(Json::Arr(outline.into_iter().map(|(_, each)| each).collect()))
}

/// The colours of the names of a file (`textDocument/semanticTokens/full`, choice 2546): of the
/// newest check that read it, placed in the text the editor has now. A file no check has read
/// has none, and keeps the colours of the grammar.
fn semantic_tokens(state: &Arc<Mutex<State>>, params: &Json) -> Option<Json> {
    let path = params.get("textDocument").get("uri").as_str().and_then(uri_to_path)?;
    let state = lock(state);
    let (analysis, file) = newest_index(&state, &path)?;
    let (index, sources) = (analysis.index.as_ref()?, analysis.sources.as_ref()?);
    let indexed = &sources.text[sources.files[file].start..sources.files[file].end];
    let now = state.docs.get(&path).map_or(indexed, |doc| doc.text.as_str());
    let data = semantic::encoded(&semantic::names(index, file), &Shift::between(indexed, now), now);
    Some(Json::obj(vec![("data", Json::Arr(data.into_iter().map(|number| Json::num(number as f64)).collect()))]))
}

/// The types the editor shows where none is written (`textDocument/inlayHint`, choice 2547):
/// before the name of each variable `var` or `for` declares, in the range asked for. Of the
/// newest check that read the file, placed in the text the editor has now.
fn inlay_hints(state: &Arc<Mutex<State>>, params: &Json) -> Option<Json> {
    let path = params.get("textDocument").get("uri").as_str().and_then(uri_to_path)?;
    let state = lock(state);
    let (analysis, file) = newest_index(&state, &path)?;
    let (index, sources) = (analysis.index.as_ref()?, analysis.sources.as_ref()?);
    let indexed = &sources.text[sources.files[file].start..sources.files[file].end];
    let now = state.docs.get(&path).map_or(indexed, |doc| doc.text.as_str());
    let lines = Lines::of(now);
    let range = params.get("range");
    let place = |at: &Json| Some(lines.offset(now, at.get("line").as_u64()?, at.get("character").as_u64()?));
    let (from, to) = (place(range.get("start")).unwrap_or(0), place(range.get("end")).unwrap_or(now.len()));
    let hints = crate::inlay::placed(&crate::inlay::types(index, file, indexed), &Shift::between(indexed, now), now);
    let shown = hints.into_iter().filter(|(at, _)| (from..=to).contains(at)).map(|(at, label)| {
        let (line, character, _, _) = lines.range(now, Span::new(at, at));
        let position = Json::obj(vec![("line", Json::num(line as f64)), ("character", Json::num(character as f64))]);
        Json::obj(vec![("position", position), ("label", Json::str(label)), ("kind", Json::num(1)), ("paddingRight", Json::Bool(true))])
    });
    Some(Json::Arr(shown.collect()))
}

/// What the editor shows above the lines of a file (`textDocument/codeLens`, choices 2552-2556):
/// the runs of the newest check that read it, and the counts of the newest that found nothing
/// wrong (choice 2562), placed in the text the editor has now; a lens whose name has changed
/// since is left out. The commands are the editor's own: `sg.run` and `sg.test` take the program,
/// its folder and the name of a test, and `sg.showReferences` the file and the place of the name.
fn code_lenses(state: &Arc<Mutex<State>>, params: &Json) -> Option<Json> {
    use crate::lens::{self, Action};
    let path = params.get("textDocument").get("uri").as_str().and_then(uri_to_path)?;
    let state = lock(state);
    let (analysis, file) = newest_index(&state, &path)?;
    let (now, uri) = match state.docs.get(&path) {
        Some(doc) => (doc.text.as_str(), doc.uri.clone()),
        None => {
            let sources = analysis.sources.as_ref()?;
            (&sources.text[sources.files[file].start..sources.files[file].end], path_to_uri(&path))
        }
    };
    let lines = Lines::of(now);
    // The lenses of a check, each placed where its name is now.
    let placed = |analysis: &Analysis, file: usize, made: fn(&Index, usize) -> Vec<lens::Lens>| -> Option<Vec<(Span, lens::Lens)>> {
        let (index, sources) = (analysis.index.as_ref()?, analysis.sources.as_ref()?);
        let shift = Shift::between(&sources.text[sources.files[file].start..sources.files[file].end], now);
        Some(made(index, file).into_iter().filter_map(|lens| Some((shift.span_to_new(lens.name)?, lens))).collect())
    };
    let mut shown = placed(&analysis, file, lens::runs)?;
    let read = read_as(&path, &cache_folders());
    let clean = state.clean.get(&analysis.root).and_then(|clean| Some((clean, clean.sources.as_ref()?.files.iter().position(|each| Path::new(&each.path) == read)?)));
    if let Some((clean, file)) = clean {
        shown.extend(placed(clean, file, lens::references).unwrap_or_default());
    }
    shown.sort_by_key(|(name, _)| name.start);
    // A program is run from the folder it is in, or that it is. Its path is written with the separator
    // of the system (`D:\a\shop` on Windows, where the URI gave `D:/a/shop`), as a task of the editor
    // and a terminal there write it.
    let root: PathBuf = without_verbatim(&analysis.root).components().collect();
    let folder = if root.is_dir() { root.clone() } else { root.parent().map_or_else(|| root.clone(), Path::to_path_buf) };
    let program = |test: Option<Json>| {
        let mut fields = vec![("program", Json::str(root.to_string_lossy().into_owned())), ("folder", Json::str(folder.to_string_lossy().into_owned()))];
        fields.extend(test.map(|name| ("test", name)));
        Json::obj(fields)
    };
    let shown = shown.into_iter().map(|(name, lens)| {
        let range = lines.range(now, name);
        let (command, arguments) = match &lens.action {
            Action::Run => ("sg.run", vec![program(None)]),
            Action::Test(name) => ("sg.test", vec![program(name.clone().map(Json::str))]),
            Action::References(_) => {
                let position = Json::obj(vec![("line", Json::num(range.0 as f64)), ("character", Json::num(range.1 as f64))]);
                ("sg.showReferences", vec![Json::str(uri.clone()), position])
            }
        };
        let command = Json::obj(vec![("title", Json::str(lens.title())), ("command", Json::str(command)), ("arguments", Json::Arr(arguments))]);
        Json::obj(vec![("range", range_json(range)), ("command", command)])
    });
    Some(Json::Arr(shown.collect()))
}

/// Whether the letters of what is asked for stand in a name in their order, whatever the case of
/// the letters of ASCII (the tables of the case of every letter are not worth their size here).
fn in_order(asked: &str, name: &str) -> bool {
    let mut letters = name.chars();
    asked.chars().all(|wanted| letters.any(|letter| letter.eq_ignore_ascii_case(&wanted)))
}

/// The most declarations `workspace/symbol` gives (choice 2550).
const MOST_SYMBOLS: usize = 200;

/// The declarations whose names hold the letters asked for, in their order and whatever their
/// case (`workspace/symbol`, choice 2550): of every program the server has checked, with no
/// parameters and no variables. What the language's own module and the packages of the cache
/// declare is given only for a query that is not empty. A member is named with its type
/// (`Point.length`); a name that starts with what is asked comes first, then one that holds it,
/// the shorter first; no more than 200.
fn workspace_symbols(state: &Arc<Mutex<State>>, params: &Json) -> Json {
    let asked = params.get("query").as_str().unwrap_or("").to_string();
    let mut state = lock(state);
    let mut analyses: Vec<Arc<Analysis>> = state.indexed.values().cloned().collect();
    analyses.sort_by_key(|analysis| std::cmp::Reverse(analysis.generation));
    let lower = asked.to_ascii_lowercase();
    // Each found once, of the newest check that read its file: by the file and where its name is.
    let mut seen: HashSet<(String, usize)> = HashSet::new();
    let mut found: Vec<((u8, usize, String), usize, usize)> = Vec::new();
    for (which, analysis) in analyses.iter().enumerate() {
        let (Some(index), Some(sources)) = (analysis.index.as_ref(), analysis.sources.as_ref()) else { continue };
        for (id, symbol) in index.symbols.iter().enumerate() {
            if matches!(symbol.kind, SymbolKind::Parameter | SymbolKind::Local | SymbolKind::TypeParameter) {
                continue;
            }
            if asked.is_empty() && matches!(symbol.origin, Origin::Std | Origin::CachedPackage) {
                continue;
            }
            let mut label = symbol.name.clone();
            let mut container = symbol.container;
            while let Some(owner) = container {
                label = format!("{}.{label}", index.symbols[owner].name);
                container = index.symbols[owner].container;
            }
            if !in_order(&asked, &label) || !seen.insert((sources.files[symbol.file].path.clone(), symbol.name_span.start)) {
                continue;
            }
            let name = symbol.name.to_ascii_lowercase();
            let rank = match () {
                _ if name.starts_with(&lower) || label.to_ascii_lowercase().starts_with(&lower) => 0,
                _ if name.contains(&lower) => 1,
                _ => 2,
            };
            found.push(((rank, label.len(), label), which, id));
        }
    }
    found.sort();
    let std_folder = if found.iter().any(|(_, which, id)| analyses[*which].index.as_ref().is_some_and(|index| index.symbols[*id].origin == Origin::Std)) { std_folder(&mut state) } else { None };
    let mut given = Vec::new();
    for ((_, _, label), which, id) in found {
        if given.len() == MOST_SYMBOLS {
            break;
        }
        let analysis = &analyses[which];
        let (Some(index), Some(sources)) = (analysis.index.as_ref(), analysis.sources.as_ref()) else { continue };
        let symbol = &index.symbols[id];
        let seen = Seen { sources, indexed: "", shift: Shift::between("", ""), std_folder: std_folder.clone(), placing: Default::default() };
        let Some(location) = seen.location(&state, symbol.file, symbol.name_span) else { continue };
        let mut fields = vec![("name", Json::str(label)), ("kind", Json::num(symbol_kind(symbol.kind))), ("location", location)];
        let module = &index.files[symbol.file].module;
        if !module.is_empty() {
            fields.push(("containerName", Json::str(module.clone())));
        }
        given.push(Json::obj(fields));
    }
    Json::Arr(given)
}

/// The parts of a file that fold (`textDocument/foldingRange`, choice 2549), of the text the
/// editor has, or of the file on the disk when it is not open, no larger than a message may be;
/// no more than the editor asks for.
fn folding_ranges(state: &Arc<Mutex<State>>, params: &Json) -> Option<Json> {
    let path = params.get("textDocument").get("uri").as_str().and_then(uri_to_path)?;
    let text = {
        let state = lock(state);
        state.docs.get(&path).map(|doc| doc.text.clone())
    };
    let text = match text {
        Some(text) => text,
        None => crate::reading::read_text(&path, MAX_MESSAGE as u64, None).ok()?,
    };
    let limit = lock(state).folding_limit.unwrap_or(usize::MAX);
    let ranges = crate::folding::ranges(&text).into_iter().take(limit).map(|folded| {
        let mut fields = vec![("startLine", Json::num(folded.first as f64)), ("endLine", Json::num(folded.last as f64))];
        match folded.kind {
            crate::folding::Fold::Region => {}
            crate::folding::Fold::Comment => fields.push(("kind", Json::str("comment"))),
            crate::folding::Fold::Imports => fields.push(("kind", Json::str("imports"))),
        }
        Json::obj(fields)
    });
    Some(Json::Arr(ranges.collect()))
}

/// Where a symbol is declared, for the editor to go to: in the language's own module, the file
/// of it written into the cache (choice 2479).
fn defined(state: &State, seen: &Seen, symbol: &Symbol) -> Option<Json> {
    seen.location(state, symbol.file, symbol.name_span)
}

/// The name under the cursor of a request, in the newest check with an index that read its file.
struct NameAt {
    path: PathBuf,
    analysis: Arc<Analysis>,
    /// The file, by its number in the check.
    file: usize,
    /// How the places of the file as it was checked lie in the text the editor has now.
    shift: Shift,
    /// Where the name is, in the file as it was checked.
    span: Span,
    target: Target,
}

/// A place of a file in the newest check with an index that read it: the file, by its number in
/// the check, how its places lie in the text the editor has now, and the byte, in the file as it
/// was checked. `None` inside what has changed since.
struct Cursor {
    path: PathBuf,
    analysis: Arc<Analysis>,
    file: usize,
    shift: Shift,
    at: usize,
}

/// The place `position` of the file `uri` names, in the text the editor has.
fn cursor(state: &State, uri: &Json, position: &Json) -> Option<Cursor> {
    let path = uri.as_str().and_then(uri_to_path)?;
    let (line, column) = (position.get("line").as_u64()?, position.get("character").as_u64()?);
    let (analysis, file) = newest_index(state, &path)?;
    let sources = analysis.sources.as_ref()?;
    let indexed = &sources.text[sources.files[file].start..sources.files[file].end];
    let now = state.docs.get(&path).map_or(indexed, |doc| doc.text.as_str());
    let shift = Shift::between(indexed, now);
    let at = shift.to_old(Lines::of(now).offset(now, line, column))?;
    Some(Cursor { path, analysis, file, shift, at })
}

/// The name under the cursor, when one is there and neither it nor a byte beside it has
/// changed since the check.
fn name_at(state: &State, params: &Json) -> Option<NameAt> {
    let Cursor { path, analysis, file, shift, at } = cursor(state, params.get("textDocument").get("uri"), params.get("position"))?;
    let named = analysis.index.as_ref()?.ref_at(file, at).filter(|named| shift.span_to_new(named.span).is_some())?;
    let (span, target) = (named.span, named.target.clone());
    Some(NameAt { path, analysis, file, shift, span, target })
}

/// Every place the name under the cursor is written with the meaning it has there
/// (`textDocument/references`), across the files of the program and of what it uses; or, for
/// `highlight`, the places in its own file (`textDocument/documentHighlight`). Placed in the
/// texts the editor has now: a place that has changed since the check is left out.
fn references(state: &Arc<Mutex<State>>, params: &Json, highlight: bool) -> Option<Json> {
    let mut state = lock(state);
    let found = name_at(&state, params)?;
    let (index, sources) = (found.analysis.index.as_ref()?, found.analysis.sources.as_ref()?);
    let target = &found.target;
    // A place may lie in the language's own module, whose files are then written for the editor.
    let in_std = |(file, known): (usize, &crate::index::FileIndex)| known.origin == Origin::Std && known.refs.iter().any(|each| each.target == *target) && sources.files[file].path.starts_with("<built-in>");
    let std_folder = if !highlight && index.files.iter().enumerate().any(in_std) { std_folder(&mut state) } else { None };
    if highlight {
        let indexed = &sources.text[sources.files[found.file].start..sources.files[found.file].end];
        let now = state.docs.get(&found.path).map_or(indexed, |doc| doc.text.as_str());
        let lines = Lines::of(now);
        let places = index.files[found.file].refs.iter().filter(|each| each.target == *target).filter_map(|each| found.shift.span_to_new(each.span));
        return Some(Json::Arr(places.map(|span| Json::obj(vec![("range", range_json(lines.range(now, span)))])).collect()));
    }
    let with_declaration = !matches!(params.get("context").get("includeDeclaration"), Json::Bool(false));
    let declares = |file: usize, each: &Ref| each.declares || index.symbol(target).is_some_and(|symbol| symbol.file == file && symbol.name_span == each.span);
    let indexed = &sources.text[sources.files[found.file].start..sources.files[found.file].end];
    let seen = Seen { sources, indexed, shift: found.shift, std_folder, placing: Default::default() };
    let mut places = Vec::new();
    for (file, known) in index.files.iter().enumerate() {
        for each in known.refs.iter().filter(|each| each.target == *target) {
            if with_declaration || !declares(file, each) {
                places.extend(seen.location(&state, file, each.span));
            }
        }
    }
    Some(Json::Arr(places))
}

/// The calls of a function (choices 2558 and 2559): the item of the hierarchy of the function,
/// the method or the function of C whose name is under the cursor
/// (`textDocument/prepareCallHierarchy`), and the calls into an item or out of it
/// (`callHierarchy/incomingCalls`, `callHierarchy/outgoingCalls`), each by what it is in or what
/// it calls, with its places. An item is found again by the place of its name, in the newest
/// check with an index that read its file; a test, which is shown as what a call is in, by the
/// place of its name. What has changed since that check is left out.
fn call_hierarchy(state: &Arc<Mutex<State>>, method: &str, params: &Json) -> Option<Json> {
    use crate::calls::{self, Caller};
    let mut state = lock(state);
    let (uri, position) = match method {
        "textDocument/prepareCallHierarchy" => (params.get("textDocument").get("uri"), params.get("position")),
        _ => (params.get("item").get("uri"), params.get("item").get("selectionRange").get("start")),
    };
    let found = cursor(&state, uri, position)?;
    let (index, sources) = (found.analysis.index.as_ref()?, found.analysis.sources.as_ref()?);
    let named = index.ref_at(found.file, found.at).filter(|named| found.shift.span_to_new(named.span).is_some());
    let asked = match named {
        Some(named) => match &named.target {
            Target::Symbol(id) => Caller::Symbol(*id),
            _ => return None,
        },
        None => Caller::Test(found.file, index.files[found.file].tests.iter().position(|test| test.name_span.start <= found.at && found.at <= test.name_span.end)?),
    };
    let callable = match asked {
        Caller::Symbol(id) => calls::callable(index, &Target::Symbol(id)),
        Caller::Test(..) => None,
    };
    // What is asked, as callers or callees with their places, each place in the file of
    // `place_file`.
    let (asked_file, _) = calls::range_of(index, asked)?;
    let found_calls: Vec<(Caller, usize, Vec<Span>)> = match method {
        "textDocument/prepareCallHierarchy" => vec![(Caller::Symbol(callable?), asked_file, Vec::new())],
        "callHierarchy/incomingCalls" => callable.map(|id| calls::incoming(index, id)).unwrap_or_default(),
        _ => calls::outgoing(index, asked).into_iter().map(|(id, places)| (Caller::Symbol(id), asked_file, places)).collect(),
    };
    // A place may lie in the language's own module, whose files are then written for the editor.
    let in_std = found_calls.iter().any(|(each, file, _)| index.files[*file].origin == Origin::Std || calls::range_of(index, *each).is_some_and(|(file, _)| index.files[file].origin == Origin::Std));
    let std_folder = if in_std { std_folder(&mut state) } else { None };
    let indexed = &sources.text[sources.files[found.file].start..sources.files[found.file].end];
    let seen = Seen { sources, indexed, shift: found.shift, std_folder, placing: Default::default() };
    let item = |each: Caller| -> Option<Json> {
        let (file, whole) = calls::range_of(index, each)?;
        let (name, kind, detail, name_span) = match each {
            Caller::Symbol(id) => {
                let symbol = &index.symbols[id];
                // A method is shown with its type, which the list of calls would not tell.
                let name = match symbol.container.map(|owner| &index.symbols[owner]) {
                    Some(owner) if symbol.kind == SymbolKind::Method => format!("{}.{}", owner.name, symbol.name),
                    _ => symbol.name.clone(),
                };
                (name, symbol_kind(symbol.kind), symbol.shown.clone(), symbol.name_span)
            }
            Caller::Test(file, number) => {
                let test = &index.files[file].tests[number];
                (format!("test {}", seen.text_of(file).get(test.name_span.start..test.name_span.end)?), symbol_kind(SymbolKind::Function), "test".to_string(), test.name_span)
            }
        };
        let (uri, selection, range) = seen.placed_with(&state, file, name_span, whole)?;
        Some(Json::obj(vec![("name", Json::str(name)), ("kind", Json::num(kind)), ("detail", Json::str(detail)), ("uri", Json::str(uri)), ("range", range_json(range)), ("selectionRange", range_json(selection))]))
    };
    let answers = found_calls.into_iter().filter_map(|(each, file, places)| {
        let shown = item(each)?;
        if method == "textDocument/prepareCallHierarchy" {
            return Some(shown);
        }
        let ranges: Vec<Json> = places.into_iter().filter_map(|span| seen.placed(&state, file, span)).map(|(_, range)| range_json(range)).collect();
        let key = if method == "callHierarchy/incomingCalls" { "from" } else { "to" };
        (!ranges.is_empty()).then(|| Json::obj(vec![(key, shown), ("fromRanges", Json::Arr(ranges))]))
    });
    Some(Json::Arr(answers.collect()))
}

/// Where the name under the cursor is made real (`textDocument/implementation`, choice 2560): the
/// types of the program and its packages that say the interface of the language under the
/// cursor, or the methods those types write that it asks for, or the type when the language
/// makes the method. Placed in the texts the editor has now.
fn implementation(state: &Arc<Mutex<State>>, params: &Json) -> Option<Json> {
    let state = lock(state);
    let found = cursor(&state, params.get("textDocument").get("uri"), params.get("position"))?;
    let (index, sources) = (found.analysis.index.as_ref()?, found.analysis.sources.as_ref()?);
    let named = index.ref_at(found.file, found.at).filter(|named| found.shift.span_to_new(named.span).is_some());
    let places = crate::calls::implementations(index, found.file, found.at, named.map(|named| &named.target));
    let indexed = &sources.text[sources.files[found.file].start..sources.files[found.file].end];
    let seen = Seen { sources, indexed, shift: found.shift, std_folder: None, placing: Default::default() };
    Some(Json::Arr(places.into_iter().filter_map(|(file, span)| seen.location(&state, file, span)).collect()))
}

/// Whether what a check found may be edited from: it is the newest check of its program, the
/// program checks, and no text it read has changed since (choice 2484).
fn fresh(state: &State, analysis: &Arc<Analysis>) -> Result<(), String> {
    let newest = state.latest.get(&analysis.root);
    if newest.is_some_and(|newest| !newest.wrong.is_empty()) || !analysis.wrong.is_empty() {
        return Err("the program has a mistake: a name is renamed only in a program that checks".to_string());
    }
    let sources = analysis.sources.as_ref().ok_or("the program could not be read")?;
    let same = sources.files.iter().all(|read| state.docs.get(Path::new(&read.path)).is_none_or(|doc| doc.text == sources.text[read.start..read.end]));
    if !newest.is_some_and(|newest| Arc::ptr_eq(newest, analysis)) || !same {
        return Err("the program has changed since it was checked: try again in a moment".to_string());
    }
    Ok(())
}

/// What a rename asked at the cursor is of: the check, the symbol, and where its name is under
/// the cursor, in the file as it was checked; or why it is not renamed.
fn to_rename(state: &State, params: &Json) -> Result<(Arc<Analysis>, usize, usize, Span), String> {
    let found = name_at(state, params).ok_or("there is no name here that can be renamed")?;
    let index = found.analysis.index.as_ref().ok_or("the program has not been checked")?;
    let id = match &found.target {
        Target::Symbol(id) => *id,
        Target::Module(module) => return Err(format!("`{module}` is a module, named by its folder: it is not renamed here")),
        Target::Language(full) => return Err(format!("`{}` is of the language", full.rsplit('.').next().unwrap_or(full))),
    };
    if let Some(why) = rename::refused(index, id) {
        return Err(why);
    }
    fresh(state, &found.analysis)?;
    Ok((found.analysis, id, found.file, found.span))
}

/// Whether the name under the cursor can be renamed (`textDocument/prepareRename`): where it is
/// and how it is written, or why not.
fn prepare_rename(state: &Arc<Mutex<State>>, params: &Json) -> Result<Json, String> {
    let state = lock(state);
    let (analysis, id, file, span) = to_rename(&state, params)?;
    let (index, sources) = (analysis.index.as_ref().ok_or("no index")?, analysis.sources.as_ref().ok_or("no sources")?);
    let text = &sources.text[sources.files[file].start..sources.files[file].end];
    Ok(Json::obj(vec![("range", range_json(Lines::of(text).range(text, span))), ("placeholder", Json::str(index.symbols[id].name.clone()))]))
}

/// The texts the editor holds and the names it gives their files, taken so that a rename is
/// checked without holding up what the editor says meanwhile.
struct Held {
    texts: HashMap<PathBuf, String>,
    uris: HashMap<PathBuf, String>,
}

impl Held {
    fn of(state: &State) -> Held {
        Held { texts: state.docs.iter().map(|(path, doc)| (path.clone(), doc.text.clone())).collect(), uris: state.docs.iter().map(|(path, doc)| (path.clone(), doc.uri.clone())).collect() }
    }
}

/// Renames the name under the cursor everywhere the program writes it (`textDocument/rename`,
/// choice 2482): the edits, or why it is not renamed.
fn rename_at(state: &Arc<Mutex<State>>, params: &Json) -> Result<Json, String> {
    let to = params.get("newName").as_str().unwrap_or("").to_string();
    let locked = lock(state);
    let (analysis, id, _, _) = to_rename(&locked, params)?;
    let index = analysis.index.as_ref().ok_or("no index")?;
    if let Some(why) = rename::refused_as(index, id, &to) {
        return Err(why);
    }
    let held = Held::of(&locked);
    drop(locked);
    if index.symbols[id].name == to {
        return Ok(Json::obj(vec![("changes", Json::Obj(Vec::new()))]));
    }
    let edits = rename::edits(index, &[(id, to)])?;
    verified(&held, &analysis, &edits)?;
    Ok(workspace_edit(&held, &analysis, &edits))
}

/// Whether the edits leave a program that checks and whose every name means what it meant
/// (choice 2482): the program is read again with them made, and checked.
fn verified(held: &Held, analysis: &Analysis, edits: &Edits) -> Result<(), String> {
    let (sources, index) = (analysis.sources.as_ref().ok_or("no sources")?, analysis.index.as_ref().ok_or("no index")?);
    if crate::source::is_std_source_folder(&analysis.root) {
        return Err("the language's own module is not renamed here".to_string());
    }
    let mut texts = held.texts.clone();
    for (file, list) in edits {
        let read = &sources.files[*file];
        texts.insert(PathBuf::from(&read.path), rename::applied(&sources.text[read.start..read.end], list));
    }
    let cache = cache_folders();
    let stopped = || "the check of the renamed program stopped: this is a mistake in sg".to_string();
    let read = std::panic::catch_unwind(|| crate::load_over(&analysis.root, reads_every_module(&analysis.root), &texts)).map_err(|_| stopped())??;
    let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::examine(&read, |prog, decls| Index::build(prog, decls, &read, &cache)))).map_err(|_| stopped())?;
    if let Some(first) = found.wrong.first() {
        let file = read.file_at(first.span.start);
        let text = &read.text[file.start..file.end];
        let at = first.span.start.clamp(file.start, file.end) - file.start;
        let line = text[..at].matches('\n').count() + 1;
        return Err(format!("after the rename the program would not check: {} ({}:{line})", first.shown_msg(), file.path));
    }
    let renamed = found.seen.ok_or_else(stopped)?;
    rename::same_meaning((sources, index), edits, (&read, &renamed))
}

/// The edits as the protocol writes them: by the file each is in, placed in the text that was
/// checked, which is the one the editor holds.
fn workspace_edit(held: &Held, analysis: &Analysis, edits: &Edits) -> Json {
    let Some(sources) = analysis.sources.as_ref() else { return Json::Null };
    let mut files: Vec<(&usize, &Vec<(Span, String)>)> = edits.iter().collect();
    files.sort_by_key(|(file, _)| **file);
    let changes = files
        .into_iter()
        .map(|(file, list)| {
            let read = &sources.files[*file];
            let path = PathBuf::from(&read.path);
            let text = &sources.text[read.start..read.end];
            let lines = Lines::of(text);
            let uri = held.uris.get(&path).cloned().unwrap_or_else(|| path_to_uri(&path));
            let list = list.iter().map(|(span, to)| Json::obj(vec![("range", range_json(lines.range(text, *span))), ("newText", Json::str(to.clone()))])).collect();
            (uri, Json::Arr(list))
        })
        .collect();
    Json::obj(vec![("changes", Json::Obj(changes))])
}

/// The fixes of the file whose diagnostics lie on the lines the editor asks about, and the
/// renames by the naming rule there (choice 2485). An editor that asks for the edit of an action
/// only when it is chosen gets the renames without it; another gets each made at once, and not
/// one that cannot be made.
fn code_actions(state: &Arc<Mutex<State>>, params: &Json) -> Json {
    let uri = params.get("textDocument").get("uri").as_str().unwrap_or("");
    let range = params.get("range");
    let line = |at: &Json| at.get("line").as_u64().unwrap_or(0);
    let (first, last) = (line(range.get("start")), line(range.get("end")));
    let locked = lock(state);
    let mut actions: Vec<Json> = locked.fixes.get(uri).map_or(Vec::new(), |fixes| {
        fixes
            .iter()
            .filter(|fix| fix.range.0 <= last && first <= fix.range.2)
            .map(|fix| {
                Json::obj(vec![
                    ("title", Json::str(fix.title.clone())),
                    ("kind", Json::str("quickfix")),
                    ("diagnostics", Json::Arr(vec![fix.diagnostic.clone()])),
                    ("isPreferred", Json::Bool(fix.preferred)),
                    ("edit", fix.edit.clone()),
                ])
            })
            .collect()
    });
    let renames = naming_actions(&locked, uri, first, last);
    let resolves = locked.resolves_edits;
    drop(locked);
    match resolves {
        true => actions.extend(renames),
        false => actions.extend(renames.into_iter().filter_map(|action| resolve_action(state, &action).ok())),
    }
    Json::Arr(actions)
}

/// The names against the naming rule a file writes, when it is open and the newest check of its
/// program checks: the file's text and what is found in it.
fn misnamed_in(state: &State, path: &Path) -> Option<(String, Vec<crate::fmt::Misnamed>)> {
    let text = state.docs.get(path)?.text.clone();
    let names = std::panic::catch_unwind(|| crate::fmt::misnamed(&text)).ok()?.ok()?;
    Some((text, names))
}

/// The actions that name a name as the naming rule writes it (choice 2485), for the names
/// against it on the lines asked about: one for each, and one for every such name of the file
/// and of the program when there are more. Only of a program that checks, as it was checked.
fn naming_actions(state: &State, uri: &str, first: u64, last: u64) -> Vec<Json> {
    let Some(path) = uri_to_path(uri) else { return Vec::new() };
    let Some((text, names)) = misnamed_in(state, &path) else { return Vec::new() };
    let lines = Lines::of(&text);
    let here: Vec<&crate::fmt::Misnamed> = names.iter().filter(|name| !name.wanted.is_empty()).filter(|name| {
        let (start, _, end, _) = lines.range(&text, name.span);
        start <= last && first <= end
    }).collect();
    if here.is_empty() {
        return Vec::new();
    }
    let Some((analysis, _)) = newest_index(state, &path) else { return Vec::new() };
    if fresh(state, &analysis).is_err() {
        return Vec::new();
    }
    let data = |what: &str, more: Vec<(&str, Json)>| {
        let mut members = vec![("sg", Json::str(what)), ("uri", Json::str(uri))];
        members.extend(more);
        Json::obj(members)
    };
    let mut actions: Vec<Json> = here
        .iter()
        .map(|name| {
            Json::obj(vec![
                ("title", Json::str(format!("sg: rename `{}` to `{}`", name.written, name.wanted))),
                ("kind", Json::str("quickfix")),
                ("diagnostics", Json::Arr(vec![naming_warning(&lines, &text, name)])),
                ("isPreferred", Json::Bool(true)),
                ("data", data("name", vec![("at", Json::num(name.span.start as f64)), ("written", Json::str(name.written.clone()))])),
            ])
        })
        .collect();
    let of_file = names.iter().filter(|name| !name.wanted.is_empty()).count();
    if of_file > 1 {
        actions.push(Json::obj(vec![("title", Json::str("sg: rename every name of this file against the naming rule")), ("kind", Json::str("quickfix")), ("data", data("file", Vec::new()))]));
    }
    let of_program: usize = editable_files(&analysis).map(|(_, text)| crate::fmt::misnamed(text).map_or(0, |names| names.iter().filter(|name| !name.wanted.is_empty()).count())).sum();
    if of_program > of_file {
        actions.push(Json::obj(vec![("title", Json::str("sg: rename every name of the program against the naming rule")), ("kind", Json::str("quickfix")), ("data", data("program", Vec::new()))]));
    }
    actions
}

/// The files of a check a rename may edit (choice 2482): the program's own and those of its
/// `local` packages, each by its number and with its text as it was checked.
fn editable_files(analysis: &Analysis) -> impl Iterator<Item = (usize, &str)> {
    let (sources, index) = (analysis.sources.as_ref(), analysis.index.as_ref());
    sources.into_iter().zip(index).flat_map(|(sources, index)| {
        sources.files.iter().enumerate().filter(|(file, _)| matches!(index.files[*file].origin, Origin::Program | Origin::LocalPackage)).map(|(file, read)| (file, &sources.text[read.start..read.end]))
    })
}

/// The edit of a rename by the naming rule, made when the editor chooses the action
/// (`codeAction/resolve`): of one name, or of every name of the file or of the program that can
/// be renamed. Several are renamed together when they can be; otherwise one at a time, and one
/// that would not check or would change what a name means is left as it is (choice 2485).
fn resolve_action(state: &Arc<Mutex<State>>, action: &Json) -> Result<Json, String> {
    let data = action.get("data");
    let what = data.get("sg").as_str().ok_or("this action is not one of sg's")?;
    let path = data.get("uri").as_str().and_then(uri_to_path).ok_or("the action names no file")?;
    let locked = lock(state);
    let (analysis, file) = newest_index(&locked, &path).ok_or("the program of this file has not been checked")?;
    fresh(&locked, &analysis)?;
    let index = analysis.index.as_ref().ok_or("no index")?;
    let wanted = |file: usize, text: &str| -> Vec<(usize, String, String)> {
        let names = crate::fmt::misnamed(text).unwrap_or_default();
        names.into_iter().filter(|name| !name.wanted.is_empty()).filter_map(|name| index.symbols.iter().position(|symbol| symbol.file == file && symbol.name_span == name.span).map(|id| (id, name.written, name.wanted))).collect()
    };
    let text_of = |file: usize| analysis.sources.as_ref().map_or("", |sources| &sources.text[sources.files[file].start..sources.files[file].end]);
    let held = Held::of(&locked);
    drop(locked);
    let edits = match what {
        "name" => {
            let at = data.get("at").as_u64().ok_or("the action names no place")? as usize;
            let written = data.get("written").as_str().unwrap_or("");
            let names = crate::fmt::misnamed(text_of(file)).unwrap_or_default();
            let name = names.iter().find(|name| name.span.start == at && name.written == written).ok_or("the name is no longer there")?;
            let id = index.symbols.iter().position(|symbol| symbol.file == file && symbol.name_span == name.span).ok_or("the name is not known to the check")?;
            if let Some(why) = rename::refused_as(index, id, &name.wanted) {
                return Err(why);
            }
            let edits = rename::edits(index, &[(id, name.wanted.clone())])?;
            verified(&held, &analysis, &edits)?;
            edits
        }
        "file" => renamed_together(&held, &analysis, wanted(file, text_of(file)))?,
        "program" => renamed_together(&held, &analysis, editable_files(&analysis).flat_map(|(file, text)| wanted(file, text)).collect())?,
        _ => return Err(format!("`{what}` is not an action of sg")),
    };
    let Json::Obj(mut members) = action.clone() else { return Err("the action is not an object".to_string()) };
    members.retain(|(key, _)| key != "edit");
    members.push(("edit".to_string(), workspace_edit(&held, &analysis, &edits)));
    Ok(Json::Obj(members))
}

/// The renames of `names` (each symbol, as written, and as the rule writes it) that can be made
/// together: all, when they check together; otherwise each in turn that checks with those
/// before it.
fn renamed_together(held: &Held, analysis: &Analysis, names: Vec<(usize, String, String)>) -> Result<Edits, String> {
    let index = analysis.index.as_ref().ok_or("no index")?;
    let names: Vec<(usize, String)> = names.into_iter().filter(|(id, _, to)| rename::refused_as(index, *id, to).is_none()).map(|(id, _, to)| (id, to)).collect();
    let all = rename::edits(index, &names).and_then(|edits| verified(held, analysis, &edits).map(|_| edits));
    if let Ok(edits) = all {
        return Ok(edits);
    }
    let mut taken: Vec<(usize, String)> = Vec::new();
    for name in names {
        taken.push(name);
        if rename::edits(index, &taken).and_then(|edits| verified(held, analysis, &edits)).is_err() {
            taken.pop();
        }
    }
    match taken.is_empty() {
        true => Err("no name can be renamed: each would leave a program that does not check, or change what a name means".to_string()),
        false => rename::edits(index, &taken),
    }
}

/// The path of a `file:` URI: `file:///home/a%20b/x.sg`, `file:///c%3A/x.sg` on Windows.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    let path = String::from_utf8(decoded).ok()?;
    // `/c:/x.sg` on Windows is `c:/x.sg`, and a host there is a share: `file://host/share/x.sg` is
    // `\\host\share\x.sg`. Elsewhere a host before the path is not taken.
    let path = match (cfg!(windows), path.strip_prefix('/')) {
        (true, Some(rest)) if rest.as_bytes().get(1) == Some(&b':') => rest.to_string(),
        (true, None) => format!(r"\\{}", path.replace('/', r"\")),
        (_, Some(_)) => path,
        (false, None) => return None,
    };
    Some(PathBuf::from(path))
}

/// A path without the `\\?\` that makes it verbatim on Windows, as `canonicalize` gives it there:
/// `\\?\C:\x` is `C:\x` and `\\?\UNC\host\share` is `\\host\share`, the names an editor uses.
pub fn without_verbatim(path: &Path) -> PathBuf {
    let Some(text) = path.as_os_str().to_str() else { return path.to_path_buf() };
    match (text.strip_prefix(r"\\?\UNC\"), text.strip_prefix(r"\\?\")) {
        (Some(share), _) => PathBuf::from(format!(r"\\{share}")),
        (None, Some(rest)) => PathBuf::from(rest),
        (None, None) => path.to_path_buf(),
    }
}

/// The `file:` URI of a path.
pub fn path_to_uri(path: &Path) -> String {
    let text = without_verbatim(path).to_string_lossy().replace('\\', "/");
    // A share, `//host/share/x.sg`, has its host where a URI has it: `file://host/share/x.sg`.
    let (mut uri, text) = match text.strip_prefix("//") {
        Some(share) => (String::from("file://"), share.to_string()),
        None => (String::from(if text.starts_with('/') { "file://" } else { "file:///" }), text),
    };
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => uri.push(byte as char),
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Choice 2236: a Content-Length past what a number holds is a length too large, not a header
    /// that is not there.
    #[test]
    fn tells_a_content_length_it_cannot_take() {
        let read = |text: &str| read_message(&mut std::io::BufReader::new(text.as_bytes()));
        assert_eq!(read("Content-Length: 2\r\n\r\n{}"), Ok(Some("{}".to_string())));
        assert_eq!(read("Content-Length: 99999999999999999999999\r\n\r\n{}"), Err(format!("a message whose Content-Length, 99999999999999999999999, is more than {MAX_MESSAGE} bytes")));
        assert_eq!(read("Content-Length: 99999999\r\n\r\n{}"), Err(format!("a message of 99999999 bytes, more than {MAX_MESSAGE}")));
        assert_eq!(read("Content-Length: two\r\n\r\n{}"), Err("a Content-Length that is not a number of bytes: `two`".to_string()));
        assert_eq!(read("Content-Type: x\r\n\r\n{}"), Err("a message without a Content-Length".to_string()));
    }

    #[test]
    fn reads_and_writes_file_uris() {
        let path = uri_to_path("file:///tmp/a%20b/%C3%A7.sg").unwrap();
        assert_eq!(path, PathBuf::from("/tmp/a b/ç.sg"));
        if !cfg!(windows) {
            assert_eq!(path_to_uri(&path), "file:///tmp/a%20b/%C3%A7.sg");
            assert_eq!(uri_to_path("file://host/x.sg"), None);
        }
        assert_eq!(uri_to_path("untitled:Untitled-1"), None);
    }

    /// On Windows `canonicalize` gives a verbatim path, `\\?\D:\x`; the editor gets it as
    /// `file:///D%3A/x` and a share, `\\?\UNC\host\share\x`, as `file://host/share/x`.
    #[test]
    fn leaves_out_the_verbatim_mark_of_windows() {
        assert_eq!(without_verbatim(Path::new(r"\\?\D:\a b\x.sg")), PathBuf::from(r"D:\a b\x.sg"));
        assert_eq!(without_verbatim(Path::new(r"\\?\UNC\host\share\x.sg")), PathBuf::from(r"\\host\share\x.sg"));
        assert_eq!(without_verbatim(Path::new("/tmp/x.sg")), PathBuf::from("/tmp/x.sg"));
        if cfg!(windows) {
            assert_eq!(path_to_uri(Path::new(r"\\?\D:\a b\x.sg")), "file:///D%3A/a%20b/x.sg");
            assert_eq!(path_to_uri(Path::new(r"\\?\UNC\host\share\x.sg")), "file://host/share/x.sg");
            assert_eq!(uri_to_path("file:///D%3A/a%20b/x.sg"), Some(PathBuf::from(r"D:\a b\x.sg")));
            assert_eq!(uri_to_path("file://host/share/x.sg"), Some(PathBuf::from(r"\\host\share\x.sg")));
        }
    }

    /// What a server wrote, kept to be looked at.
    #[derive(Clone, Default)]
    struct Written(Arc<Mutex<Vec<u8>>>);

    impl Write for Written {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A check whose text the editor has changed since it started shows nothing: what it found
    /// is of a text that is gone. It is kept as the newest check all the same, and the check
    /// of the new text is shown.
    #[test]
    fn a_check_of_a_text_that_is_gone_shows_nothing() {
        let dir = std::env::temp_dir().join(format!("sg-lsp-gone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("one.sg");
        let uri = path_to_uri(&path);
        let written = Written::default();
        let out: Out = Arc::new(Mutex::new(Box::new(written.clone())));
        let state = Arc::new(Mutex::new(State::default()));
        lock(&state).hold(path.clone(), &uri, "void main() {\n    print(missing)\n}\n", 1);
        // The check starts and ends, and meanwhile the editor gives a new text.
        let open = opened(&state);
        let found = analyse(&open);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].wrong.len(), 1);
        assert_eq!((found[0].inputs.len(), found[0].inputs[0].version), (1, Some(1)));
        lock(&state).hold(path.clone(), &uri, "void main() {\n    print(1)\n}\n", 2);
        publish(&state, &out, &open, found);
        assert!(written.0.lock().unwrap().is_empty(), "nothing is shown of the text that is gone");
        assert_eq!(lock(&state).latest.get(&path).map(|analysis| analysis.generation), Some(1));
        // The check of the text the editor has now is shown.
        check_open(&state, &out);
        let shown = String::from_utf8(written.0.lock().unwrap().clone()).unwrap();
        assert!(shown.contains("\"diagnostics\":[]"), "{shown}");
        assert_eq!(lock(&state).latest.get(&path).map(|analysis| (analysis.generation, analysis.wrong.len())), Some((2, 0)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
