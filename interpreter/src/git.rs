//! `git` as `sg` runs it to fetch a package (choices 1573, 1591, 2648): with the settings that
//! keep it to the repository it is given, and never for longer than it is given.
//!
//! Every run has a limit of time. What git writes is read as it comes, by a reader that may stop
//! it (a listing longer than a package could have); what it writes of its errors is kept to its
//! last lines. A run that is stopped, or left by an error on the way, is ended and waited for
//! before the call returns, and `sg` ended by a signal ends it first (see `sys::Tied`): no git
//! goes on after the `sg` that started it.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::project;
use crate::sys::Tied;

/// The most kept of what git writes of its errors: the message is its last line.
const MOST_SAID: usize = 64 << 10;

/// `git`, which may reach a repository only in the ways given, never asks for a password on
/// the terminal, and gives up on a transfer that stalls (choice 1573). The user's own settings
/// (credentials, `insteadOf`) are kept.
///
/// It runs in `place`, an empty folder `sg` made, and finds no repository there or above it: a
/// folder of the user's that holds the files of a repository (a `config` among them) is never
/// read, and a bare repository is one only when `--git-dir` names it. No `GIT_` variable of the
/// user's reaches it, since one may hold settings or name other places (choice 1591).
pub(crate) fn git(protocols: &str, place: &Path) -> Command {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .current_dir(place)
        .env("GIT_CEILING_DIRECTORIES", place.parent().unwrap_or(place))
        .env("GIT_ALLOW_PROTOCOL", protocols)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env("LANGUAGE", "C")
        .args(["-c", "safe.bareRepository=explicit", "-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=60"]);
    command
}

/// `git` on the bare repository `repository`, named so, in the folder above it.
pub(crate) fn git_on(protocols: &str, repository: &Path) -> Command {
    let mut command = git(protocols, repository.parent().unwrap_or(repository));
    command.arg(format!("--git-dir={}", repository.display()));
    command
}

/// Why a run of git gave nothing.
#[derive(Debug)]
pub(crate) enum Stopped {
    /// It was not started: the whole message.
    Absent(String),
    /// It ended with an error: the last of its own words, which may be none.
    Failed(String),
    /// `sg` stopped it, or could not read what it wrote: why.
    Refused(String),
}

impl Stopped {
    /// The words for a message that says what was being done.
    pub(crate) fn why(self) -> String {
        match self {
            Stopped::Failed(said) if said.is_empty() => "git stopped".to_string(),
            Stopped::Absent(why) | Stopped::Failed(why) | Stopped::Refused(why) => why,
        }
    }
}

/// How long a run may take, and what is said of one that takes longer.
pub(crate) struct Limit {
    pub(crate) time: Duration,
    pub(crate) said: String,
}

/// A folder whose files may grow to `most` bytes in all while git runs (what a fetch brings),
/// and what is said when they grow past it.
pub(crate) struct Grows<'a> {
    pub(crate) folder: &'a Path,
    pub(crate) most: u64,
    pub(crate) said: String,
}

/// The bytes of the files of `folder`, those of the folders in it not counted; 0 when there is
/// no such folder.
pub(crate) fn bytes_in(folder: &Path) -> u64 {
    let Ok(read) = std::fs::read_dir(folder) else { return 0 };
    read.flatten().filter_map(|entry| entry.metadata().ok()).filter(|file| file.is_file()).map(|file| file.len()).sum()
}

/// A git that runs: ended and waited for when it is let go while it runs.
struct Running {
    child: Child,
    tied: Tied,
    ended: bool,
}

impl Running {
    fn stop(&mut self) {
        if !self.ended {
            self.tied.end(&mut self.child);
            let _ = self.child.wait();
            self.over();
        }
    }

    fn over(&mut self) {
        self.ended = true;
        self.tied.over();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

fn not_started(error: std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "`git` is not found: `sg` fetches packages with git, which is installed where `sg` runs (git-scm.com)".to_string(),
        _ => format!("cannot run git: {error}"),
    }
}

/// Runs git and gives what `read` makes of what it writes. `input` is written to it; `read` is
/// given its output as it comes and may refuse it before its end, which stops git. Git is
/// stopped too when it runs past `limit`, and when the files of `grows` pass their bytes.
pub(crate) fn bounded<T: Send + 'static>(
    command: &mut Command,
    input: Option<Vec<u8>>,
    limit: &Limit,
    grows: Option<&Grows>,
    read: impl FnOnce(&mut dyn Read) -> Result<T, String> + Send + 'static,
) -> Result<T, Stopped> {
    let until = Instant::now() + limit.time;
    command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command.spawn().map_err(|error| Stopped::Absent(not_started(error)))?;
    let tied = Tied::of(&child);
    let mut running = Running { child, tied, ended: false };
    let unread = || Stopped::Refused("what git wrote could not be read".to_string());
    let (Some(mut out), Some(mut errors)) = (running.child.stdout.take(), running.child.stderr.take()) else { return Err(unread()) };
    if let (Some(input), Some(mut into)) = (input, running.child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = into.write_all(&input);
        });
    }
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tell.send(read(&mut out));
    });
    // Its errors are read to their end, so that git never waits to write them, and the first
    // of them kept.
    let (say, said) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = errors.by_ref().take(MOST_SAID as u64).read_to_end(&mut text);
        let _ = std::io::copy(&mut errors, &mut std::io::sink());
        let _ = say.send(String::from_utf8_lossy(&text).into_owned());
    });
    let mut got = None;
    let mut pause = Duration::from_micros(200);
    let status = loop {
        match got {
            None => match told.recv_timeout(Duration::from_millis(50)) {
                Ok(Ok(value)) => got = Some(value),
                Ok(Err(why)) => return Err(Stopped::Refused(why)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(unread()),
            },
            Some(_) => match running.child.try_wait() {
                Ok(Some(status)) => {
                    running.over();
                    break status;
                }
                Ok(None) => {
                    std::thread::sleep(pause);
                    pause = (pause * 2).min(Duration::from_millis(20));
                }
                Err(error) => return Err(Stopped::Refused(error.to_string())),
            },
        }
        if Instant::now() >= until {
            return Err(Stopped::Refused(limit.said.clone()));
        }
        if let Some(grows) = grows.filter(|grows| bytes_in(grows.folder) > grows.most) {
            return Err(Stopped::Refused(grows.said.clone()));
        }
    };
    if !status.success() {
        // Git has ended, and its errors with it; a program it left running that holds them
        // open is not waited for.
        let said = said.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
        return Err(Stopped::Failed(project::printable(said.trim().lines().rfind(|line| !line.trim().is_empty()).unwrap_or("").trim())));
    }
    got.ok_or_else(unread)
}

/// A reader for `bounded` that takes all git writes, when it is no more than `most` bytes;
/// more is refused with `more`.
pub(crate) fn all_within(most: usize, more: &'static str) -> impl FnOnce(&mut dyn Read) -> Result<Vec<u8>, String> + Send + 'static {
    move |out: &mut dyn Read| {
        let mut bytes = Vec::new();
        out.take(most as u64 + 1).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
        match bytes.len() > most {
            true => Err(more.to_string()),
            false => Ok(bytes),
        }
    }
}

/// What git writes, or why it could not: `what` and the last of git's own words.
pub(crate) fn run(command: &mut Command, what: &str, limit: &Limit, grows: Option<&Grows>, most: usize, more: &'static str) -> Result<Vec<u8>, String> {
    bounded(command, None, limit, grows, all_within(most, more)).map_err(|stopped| match stopped {
        Stopped::Absent(why) => why,
        Stopped::Failed(said) if said.is_empty() => what.to_string(),
        Stopped::Failed(why) | Stopped::Refused(why) => format!("{what}: {why}"),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn limit(milliseconds: u64) -> Limit {
        Limit { time: Duration::from_millis(milliseconds), said: "it took too long".to_string() }
    }

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    /// Whether the program numbered `pid` is there.
    fn lives(pid: &str) -> bool {
        Command::new("kill").args(["-0", pid]).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
    }

    #[test]
    fn gives_what_is_written_and_the_last_word_of_an_error() {
        let all = || all_within(1 << 10, "too much");
        assert_eq!(bounded(&mut shell("printf abc"), None, &limit(10_000), None, all()).unwrap(), b"abc");
        assert_eq!(bounded(&mut shell("cat"), Some(b"given".to_vec()), &limit(10_000), None, all()).unwrap(), b"given");
        match bounded(&mut shell("echo first >&2; echo 'fatal: \x1b[2Klast' >&2; exit 3"), None, &limit(10_000), None, all()) {
            Err(Stopped::Failed(said)) => assert!(said.starts_with("fatal: ") && said.ends_with("last") && !said.contains('\x1b'), "{said}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(bounded(&mut Command::new("sg-no-such-program"), None, &limit(10_000), None, all()), Err(Stopped::Absent(_))));
        // More of its errors than is kept does not hold it.
        assert_eq!(bounded(&mut shell("head -c 1000000 /dev/zero >&2; printf done"), None, &limit(10_000), None, all()).unwrap(), b"done");
    }

    /// A run past its time, one that writes more than is taken and one whose folder grows past
    /// its bytes are each stopped at once, and the program is gone when the call returns.
    #[test]
    fn stops_what_takes_too_long_or_gives_too_much() {
        let dir = std::env::temp_dir().join(format!("sg-git-bounded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("grows")).unwrap();
        let gone = |name: &str| {
            let pid = std::fs::read_to_string(dir.join(name)).unwrap();
            assert!(!lives(pid.trim()), "{name} still runs");
        };
        let start = Instant::now();
        let slow = format!("echo $$ > {}; exec sleep 600", dir.join("slow").display());
        match bounded(&mut shell(&slow), None, &limit(300), None, all_within(1 << 10, "too much")) {
            Err(Stopped::Refused(why)) => assert_eq!(why, "it took too long"),
            other => panic!("{other:?}"),
        }
        gone("slow");
        let much = format!("echo $$ > {}; exec cat /dev/zero", dir.join("much").display());
        match bounded(&mut shell(&much), None, &limit(60_000), None, all_within(1 << 20, "too much")) {
            Err(Stopped::Refused(why)) => assert_eq!(why, "too much"),
            other => panic!("{other:?}"),
        }
        gone("much");
        let grows = Grows { folder: &dir.join("grows"), most: 1 << 20, said: "it grew".to_string() };
        let fills = format!("echo $$ > {}; head -c 3000000 /dev/zero > {}; exec sleep 600", dir.join("fills").display(), dir.join("grows").join("pack").display());
        match bounded(&mut shell(&fills), None, &limit(60_000), Some(&grows), all_within(1 << 10, "too much")) {
            Err(Stopped::Refused(why)) => assert_eq!(why, "it grew"),
            other => panic!("{other:?}"),
        }
        gone("fills");
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
