//! Packages fetched with git, the lock and the cache (choices 1558, 1559, 1562-1564, 1571-1582).
//!
//! A package is the repository at `https://` and its address, its root at the root of the
//! repository (1575), at the tag of its version, `v1.4.0` (1557). It is fetched with the
//! system's `git` and nothing else (1558): into a bare repository, from which `sg` lists the
//! files, checks them and writes them itself (1573), so that no filter of the user's git runs and
//! no end of a line is turned. No code of a package runs while it is fetched (1559).
//!
//! The files of a package are hashed as a tree (1572) and kept in the cache, a folder for each
//! address, version and SHA-256 (1579, 1591). `sg.lock` beside `sg.project` holds the address, the version, the SHA-256 and
//! the `unsafe` of each package the program uses (1571); `sg lock`, `sg add`, `sg update` and
//! `sg remove` write it, choosing the versions by minimal version selection (1577, 1580), and
//! the other commands only read it. `SG_MIRROR` names a folder of bare repositories to take the
//! packages from in place of the network (1582).
//!
//! Fetching is bounded (choice 2648): git runs no longer than it is given (`git.rs`), one run of
//! `sg` fetches no more than `LIMITS` says, and the cache is a folder of the user's own.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::diag::Span;
use crate::git::{self, git, git_on, Grows, Limit, Stopped};
use crate::lexer::{self, Part, Tok};
use crate::project::{self, Project, Version};
use crate::sha256::{self, Sha256};

/// The name of the lock.
pub const LOCK: &str = "sg.lock";
/// The most a package may have in all, in one file, and the most files (choice 1574).
pub const MAX_BYTES: u64 = 64 << 20;
pub const MAX_FILE_BYTES: u64 = 16 << 20;
pub const MAX_FILES: usize = 10_000;
/// The most files and folders and the most bytes git may list for a tag, the packages kept in
/// its folders too, before `sg` stops it (choice 1591): a tree of a few kilobytes can name
/// billions of files, or of folders with nothing in them (choice 2648). The bound is twice the
/// files a package may have.
const MAX_LISTED: usize = 20_000;
const MAX_LISTING_BYTES: usize = 8 << 20;
/// The most bytes of tags read of a repository, and the most read of a git that has nothing
/// to say.
const MAX_TAGS_BYTES: usize = 8 << 20;
const MAX_QUIET_BYTES: usize = 64 << 10;

/// What fetching may take in one run of `sg` (choice 2648).
#[derive(Clone, Copy)]
struct Limits {
    /// All the runs of git together, from the start of the first.
    run: Duration,
    /// One run of git on what it fetched: the listing of a tag, its files.
    step: Duration,
    /// The bytes git may bring: the packs of the tags fetched, together.
    brought: u64,
    /// The bytes of the files of the packages put into the cache.
    kept: u64,
    /// The versions of packages one resolution reads.
    versions: usize,
}

const LIMITS: Limits = Limits { run: Duration::from_secs(30 * 60), step: Duration::from_secs(2 * 60), brought: 1 << 30, kept: 1 << 30, versions: 1_000 };

/// A folder of a fetch left in the cache this long is of an `sg` that is gone, since none
/// fetches for longer than `LIMITS.run`.
const STALE: Duration = Duration::from_secs(60 * 60);

/// What is said with a limit of a run: the packages fetched before it are in the cache.
const AGAIN: &str = "what was fetched is kept, and running it again goes on from there";

/// `30 minutes`, or seconds where it is not whole minutes.
fn spoken(time: Duration) -> String {
    match time.as_secs() {
        seconds if seconds >= 60 && seconds.is_multiple_of(60) && time.subsec_nanos() == 0 => format!("{} minutes", seconds / 60),
        _ => format!("{} seconds", time.as_secs_f64()),
    }
}

/// `1 GB`, `64 MB`, or bytes where it is neither whole.
fn sized(bytes: u64) -> String {
    match bytes {
        _ if bytes >= 1 << 30 && bytes.is_multiple_of(1 << 30) => format!("{} GB", bytes >> 30),
        _ if bytes >= 1 << 20 && bytes.is_multiple_of(1 << 20) => format!("{} MB", bytes >> 20),
        _ => format!("{bytes} bytes"),
    }
}

/// What a run of `sg` has used of its limits.
struct Budget {
    limits: Limits,
    started: Option<Instant>,
    brought: u64,
    kept: u64,
}

impl Budget {
    const fn new(limits: Limits) -> Budget {
        Budget { limits, started: None, brought: 0, kept: 0 }
    }

    fn run_over(&self) -> String {
        format!("fetching packages took more than the {} one run of `sg` gives it; {AGAIN}", spoken(self.limits.run))
    }

    fn brought_over(&self) -> String {
        format!("git brought more than the {} one run of `sg` fetches; {AGAIN}", sized(self.limits.brought))
    }

    /// What is left of the time of the run, which starts with the first git.
    fn left(&mut self) -> Result<Duration, String> {
        let started = *self.started.get_or_insert_with(Instant::now);
        match self.limits.run.checked_sub(started.elapsed()) {
            Some(left) if !left.is_zero() => Ok(left),
            _ => Err(self.run_over()),
        }
    }

    /// The time of a git that reaches the repository of a package: what is left of the run's.
    fn far(&mut self) -> Result<Limit, String> {
        Ok(Limit { time: self.left()?, said: self.run_over() })
    }

    /// The time of a git that reads what was fetched: that of a step, within the run's.
    fn near(&mut self) -> Result<Limit, String> {
        let left = self.left()?;
        Ok(match left < self.limits.step {
            true => Limit { time: left, said: self.run_over() },
            false => Limit { time: self.limits.step, said: format!("git took more than the {} it has to read what it fetched", spoken(self.limits.step)) },
        })
    }
}

/// The budget of this run of `sg`.
fn run_budget() -> MutexGuard<'static, Budget> {
    static RUN: Mutex<Budget> = Mutex::new(Budget::new(LIMITS));
    RUN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Set by `sg lsp`: a package the cache has not is not fetched (choice 1591). An editor that
/// opens a file is no reason to reach the network.
static CACHE_ONLY: AtomicBool = AtomicBool::new(false);

/// From now on, packages are taken from the cache alone.
pub fn fetch_nothing() {
    CACHE_ONLY.store(true, Ordering::Relaxed);
}

/// What the messages say to do when the lock does not fit `sg.project`.
pub const LOCK_AGAIN: &str = "`sg lock` writes it again from `sg.project`";

/// A line of `sg.lock` (choice 1571).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locked {
    pub address: String,
    pub version: Version,
    /// `sha256-` and 64 hexadecimal digits: the name of its folder in the cache too.
    pub sum: String,
    /// It has `unsafe` or `extern` in it (choice 1562).
    pub uses_unsafe: bool,
    /// The libraries of C its `extern` blocks link.
    pub libraries: Vec<String>,
}

impl Locked {
    fn line(&self) -> String {
        let mut line = format!("{} {} {}", self.address, self.version, self.sum);
        if self.uses_unsafe {
            line.push_str(" unsafe");
        }
        if !self.libraries.is_empty() {
            line.push_str(&format!(" c={}", self.libraries.join(",")));
        }
        line
    }

    fn same_package(&self, other: &Locked) -> bool {
        self.address == other.address && self.version.major == other.version.major
    }
}

/// The lock in `folder`; none when there is no `sg.lock`.
pub fn read_lock(folder: &Path) -> Result<Vec<Locked>, String> {
    let path = folder.join(LOCK);
    match project::text_in(folder, LOCK, project::MAX_BYTES)? {
        Some(text) => parse_lock(&text, &path),
        None => Ok(Vec::new()),
    }
}

pub fn parse_lock(text: &str, path: &Path) -> Result<Vec<Locked>, String> {
    let mut lock: Vec<Locked> = Vec::new();
    // Each address with its major version, so that a line given twice is found at once.
    let mut seen: std::collections::HashSet<(String, u64)> = std::collections::HashSet::new();
    for (at, line) in text.lines().enumerate() {
        let fail = |why: &str| format!("{}:{}: {why}; {LOCK_AGAIN}", path.display(), at + 1);
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let [address, version, sum, rest @ ..] = &words[..] else { return Err(fail("a line of the lock is an address, a version and a SHA-256")) };
        project::address_ok(address).map_err(|why| fail(&why))?;
        let version = project::version_of(version).map_err(|why| fail(&why))?;
        if !is_sum(sum) {
            return Err(fail(&format!("`{sum}` is not a SHA-256 as the lock writes it, `sha256-` and 64 hexadecimal digits")));
        }
        let mut entry = Locked { address: address.to_string(), version, sum: sum.to_string(), uses_unsafe: false, libraries: Vec::new() };
        for word in rest {
            match word.strip_prefix("c=") {
                Some(names) if entry.libraries.is_empty() && names.split(',').all(crate::check::is_library_name) => entry.libraries = names.split(',').map(str::to_string).collect(),
                None if *word == "unsafe" && !entry.uses_unsafe => entry.uses_unsafe = true,
                _ => return Err(fail(&format!("`{}` is not a word of the lock: after the SHA-256 come `unsafe` and `c=` and the libraries of C", project::printable(word)))),
            }
        }
        if !seen.insert((entry.address.clone(), entry.version.major)) {
            return Err(fail(&format!("{} {} has two lines", entry.address, entry.version.major)));
        }
        lock.push(entry);
    }
    Ok(lock)
}

fn is_sum(sum: &str) -> bool {
    sum.strip_prefix("sha256-").is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The text of a lock, its lines in the order of their addresses.
pub fn lock_text(lock: &[Locked]) -> String {
    let mut lines: Vec<&Locked> = lock.iter().collect();
    lines.sort_by(|a, b| (&a.address, a.version.major).cmp(&(&b.address, b.version.major)));
    let mut text = String::from("// Written by `sg`; `sg lock` writes it again from `sg.project`.\n");
    for entry in lines {
        text.push_str(&entry.line());
        text.push('\n');
    }
    text
}

/// The folder of the cache (choice 1563): `SG_CACHE`, or the system's folder for caches.
pub fn cache() -> Result<PathBuf, String> {
    let from = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let home = || from("HOME").ok_or_else(|| "there is no folder for the cache: HOME is not set, and SG_CACHE names none".to_string());
    let folder = match from("SG_CACHE") {
        Some(folder) => folder,
        None if cfg!(windows) => from("LOCALAPPDATA").ok_or("there is no folder for the cache: LOCALAPPDATA is not set, and SG_CACHE names none")?.join("sg"),
        None if cfg!(target_os = "macos") => home()?.join("Library").join("Caches").join("sg"),
        None => match from("XDG_CACHE_HOME").filter(|folder| folder.is_absolute()) {
            Some(folder) => folder.join("sg"),
            None => home()?.join(".cache").join("sg"),
        },
    };
    std::path::absolute(&folder).map_err(|error| format!("cannot find the folder of the cache {}: {error}", folder.display()))
}

/// Where the repository of a package is, and the ways git may reach it.
struct Origin {
    url: String,
    protocols: &'static str,
}

/// Where packages are fetched from and kept: as the environment says, for a run of `sg`.
struct Places {
    cache: Result<PathBuf, String>,
    /// The folder `SG_MIRROR` names.
    mirror: Option<PathBuf>,
}

impl Places {
    fn of_environment() -> Places {
        Places { cache: cache(), mirror: std::env::var_os("SG_MIRROR").filter(|value| !value.is_empty()).map(PathBuf::from) }
    }

    /// The folder of the cache, which may not be there yet; one that is there is the user's
    /// own (choice 2648).
    fn cache(&self) -> Result<PathBuf, String> {
        let cache = self.cache.clone()?;
        own(&cache)?;
        Ok(cache)
    }

    /// The folder of the cache, made when it is not there, for the user alone; the folders
    /// that fetches of an `sg` now gone left in it are taken away.
    fn made_cache(&self) -> Result<PathBuf, String> {
        let cache = self.cache.clone()?;
        crate::sys::make_own(&cache).map_err(|error| format!("cannot make the folder of the cache {}: {error}", cache.display()))?;
        own(&cache)?;
        sweep(&cache, STALE);
        Ok(cache)
    }

    /// `https://` and the address (choice 1575), or the folder of the address in the mirror
    /// `SG_MIRROR` names, which alone may be read as files (choice 1582).
    fn origin(&self, address: &str) -> Result<Origin, String> {
        match &self.mirror {
            Some(mirror) => {
                let mut path = std::path::absolute(mirror).map_err(|error| format!("cannot find the mirror SG_MIRROR names: {error}"))?;
                for part in address.split('/') {
                    path.push(part);
                }
                if !path.is_dir() {
                    return Err(format!("{address} is not in the mirror SG_MIRROR names: there is no folder {}", path.display()));
                }
                Ok(Origin { url: path.to_string_lossy().into_owned(), protocols: "file" })
            }
            None => Ok(Origin { url: format!("https://{address}"), protocols: "https:ssh" }),
        }
    }
}

/// Packages are taken from the cache as they are found there, so it is a folder no other user
/// can write in (choice 2648; asked on Linux and macOS).
fn own(cache: &Path) -> Result<(), String> {
    match crate::sys::not_own(cache) {
        Some(why) => Err(format!(
            "the cache {} {why}, so what is in it may not be the user's: `sg` keeps packages only in a folder the user alone can write. SG_CACHE names another folder",
            cache.display()
        )),
        None => Ok(()),
    }
}

/// Takes away the folders of fetches (`tmp-`) in the cache that are older than `stale`: an `sg`
/// that was ended in a fetch left its folder there.
fn sweep(cache: &Path, stale: Duration) {
    let Ok(read) = std::fs::read_dir(cache) else { return };
    for entry in read.flatten() {
        let old = || entry.metadata().and_then(|folder| folder.modified()).is_ok_and(|made| made.elapsed().is_ok_and(|age| age > stale));
        if entry.file_name().to_string_lossy().starts_with("tmp-") && old() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The folder of the cache, made when it is not there.
pub(crate) fn made_cache() -> Result<PathBuf, String> {
    Places::of_environment().made_cache()
}

/// A folder that is there itself, and no link to one.
fn is_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|found| found.is_dir())
}

/// The versions the tags of a package give, `vX.Y.Z` only (choice 1577), from the least.
pub fn tags(address: &str) -> Result<Vec<Version>, String> {
    tags_in(&Places::of_environment(), &mut run_budget(), address)
}

fn tags_in(places: &Places, budget: &mut Budget, address: &str) -> Result<Vec<Version>, String> {
    let origin = places.origin(address)?;
    let scratch = Scratch::new(&places.made_cache()?)?;
    let what = format!("cannot read the tags of {address}");
    let far = budget.far().map_err(|why| format!("{what}: {why}"))?;
    let out = git::run(git(origin.protocols, &scratch.0).args(["ls-remote", "--tags", "--refs", "--", &origin.url]), &what, &far, None, MAX_TAGS_BYTES, "it has more than 8 MB of tags")?;
    let text = String::from_utf8_lossy(&out);
    let mut found: Vec<Version> = text.lines().filter_map(|line| line.split('\t').nth(1)?.strip_prefix("refs/tags/v")).filter_map(|written| project::version_of(written).ok()).collect();
    found.sort();
    found.dedup();
    Ok(found)
}

/// A folder made in the cache for one fetch, taken away when it ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(cache: &Path) -> Result<Scratch, String> {
        use std::sync::atomic::AtomicUsize;
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.subsec_nanos());
        let folder = cache.join(format!("tmp-{}-{nanos}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        // A folder made new, never one that was there.
        std::fs::create_dir(&folder).map_err(|error| format!("cannot make a folder in the cache {}: {error}", cache.display()))?;
        Ok(Scratch(folder))
    }
}

impl Drop for Scratch {
    /// A git stopped on Unix ends alone, and what it started (`index-pack`, `upload-pack`) may
    /// write in the folder a moment more, until it finds its pipes closed; a folder that could not
    /// be taken away is tried again, a twentieth of a second apart, for up to two seconds (choice
    /// 2685). One left still is taken away by `sweep` once it is old.
    fn drop(&mut self) {
        for _ in 0..SCRATCH_TRIES {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(SCRATCH_PAUSE);
        }
    }
}

const SCRATCH_TRIES: u32 = 40;
const SCRATCH_PAUSE: Duration = Duration::from_millis(50);

/// A file of a package as git lists it.
struct Entry {
    path: String,
    object: String,
    size: u64,
}

/// The files of the language's own module on the disk, for an editor to open (choice 2479): in
/// the cache, under `std/` and the SHA-256 of their texts, so that two versions of `sg` never
/// share a folder and a folder is never written twice. They are written once, read only, as a
/// package of the cache is; a folder that is there is taken as it is. `files` are a name and its
/// text each.
pub fn std_on_disk(files: &[(&str, &str)]) -> Result<PathBuf, String> {
    let mut tree: Vec<(&str, &[u8])> = files.iter().map(|(name, text)| (*name, text.as_bytes())).collect();
    let sum = tree_sum(&mut tree);
    let cache = made_cache()?;
    let folder = cache.join("std").join(&sum);
    if is_folder(&folder) {
        return Ok(folder);
    }
    let scratch = Scratch::new(&cache)?;
    let written = scratch.0.join("files");
    written_strictly(&written, &tree).map_err(|why| format!("the files of the language's own module cannot be kept on this system: {why}"))?;
    let above = folder.parent().expect("a folder in the cache is in a folder");
    std::fs::create_dir_all(above).map_err(|error| format!("cannot make a folder in the cache {}: {error}", above.display()))?;
    match std::fs::rename(&written, &folder) {
        Ok(()) => sealed(&folder),
        // Another `sg` may have put the same files there first.
        Err(_) if folder.is_dir() => {}
        Err(error) => return Err(format!("cannot put the files of the language's own module into the cache {}: {error}", folder.display())),
    }
    Ok(folder)
}

/// The folder in the cache of a version of a package with these files: under its address and
/// version, so that files fetched from another address are never taken for it (choice 1591).
fn place_in_cache(cache: &Path, address: &str, version: Version, sum: &str) -> PathBuf {
    let mut folder = cache.to_path_buf();
    let parts: Vec<&str> = address.split('/').collect();
    for part in &parts[..parts.len() - 1] {
        folder.push(part);
    }
    folder.push(format!("{}@{version}", parts[parts.len() - 1]));
    folder.push(sum);
    folder
}

/// The folder of a package in the cache, with its SHA-256. With `sum` (what the lock holds) a
/// package the cache has is not fetched again, and one that is fetched must have that SHA-256:
/// a tag moved to other files is found here (choice 1558). A package goes into the cache only
/// once its files are checked, its SHA-256 is the lock's and its `package` line is its address
/// (choice 1591).
pub fn fetched(address: &str, version: Version, sum: Option<&str>) -> Result<(String, PathBuf), String> {
    fetched_in(&Places::of_environment(), &mut run_budget(), address, version, sum)
}

fn fetched_in(places: &Places, budget: &mut Budget, address: &str, version: Version, sum: Option<&str>) -> Result<(String, PathBuf), String> {
    let cache = places.cache()?;
    if let Some(sum) = sum {
        let folder = place_in_cache(&cache, address, version, sum);
        if is_folder(&folder) {
            return Ok((sum.to_string(), folder));
        }
    }
    let what = format!("{address} {version}");
    if CACHE_ONLY.load(Ordering::Relaxed) {
        return Err(format!("{what} is not in the cache, and the language server fetches nothing: `sg` or `sg build` in the folder of the program fetches it"));
    }
    let tag = format!("v{version}");
    let cache = places.made_cache()?;
    let scratch = Scratch::new(&cache)?;
    let origin = places.origin(address)?;
    let repository = scratch.0.join("git");
    let unfetched = format!("cannot fetch the tag {tag} of {address}");
    let near = budget.near().map_err(|why| format!("{unfetched}: {why}"))?;
    git::run(git(origin.protocols, &scratch.0).args(["init", "--bare", "-q", "--"]).arg(&repository), "cannot make a repository in the cache", &near, None, MAX_QUIET_BYTES, "git wrote more than it does")?;
    let reference = format!("refs/tags/{tag}");
    // The objects are kept in their pack, never unpacked into a file each: `ls-tree -l` reads
    // the size of every file it lists, and opening a loose object for each is slow on Windows
    // (18,000 names of one loose file took 38 seconds there, of one packed 0.8). The pack is
    // watched as it comes, and git stopped once the run has brought all it may.
    let pack = repository.join("objects").join("pack");
    let far = budget.far().map_err(|why| format!("{unfetched}: {why}"))?;
    let grows = Grows { folder: &pack, most: budget.limits.brought.saturating_sub(budget.brought), said: budget.brought_over() };
    git::run(
        git_on(origin.protocols, &repository).args(["-c", "fetch.unpackLimit=1", "fetch", "-q", "--depth", "1", "--no-tags", "--", &origin.url, &format!("+{reference}:{reference}")]),
        &unfetched,
        &far,
        Some(&grows),
        MAX_QUIET_BYTES,
        "git wrote more than it does",
    )?;
    budget.brought += git::bytes_in(&pack);
    if budget.brought > budget.limits.brought {
        return Err(format!("{unfetched}: {}", budget.brought_over()));
    }
    let unlisted = |why: String| format!("cannot list the files of {what}: {why}");
    let listing = listed(&repository, origin.protocols, &reference, &budget.near().map_err(unlisted)?).map_err(unlisted)?;
    let entries = checked(&listing).map_err(|why| format!("{what} is refused: {why}"))?;
    let bytes: u64 = entries.iter().map(|entry| entry.size).sum();
    if budget.kept + bytes > budget.limits.kept {
        return Err(format!("{what} is not fetched: with it the packages fetched have more than the {} one run of `sg` fetches; {AGAIN}", sized(budget.limits.kept)));
    }
    let unread = |why: String| format!("cannot read the files of {what}: {why}");
    let blobs = read_blobs(&repository, origin.protocols, &entries, &budget.near().map_err(unread)?).map_err(unread)?;
    budget.kept += bytes;
    let mut files: Vec<(&str, &[u8])> = entries.iter().zip(&blobs).map(|(entry, bytes)| (entry.path.as_str(), bytes.as_slice())).collect();
    let found = tree_sum(&mut files);
    if let Some(sum) = sum {
        if sum != found {
            return Err(format!(
                "the tag {tag} of {address} has other files than {LOCK} holds ({found}, and the lock has {sum}): the tag was moved. If the new files are trusted, take the line of {address} out of {LOCK} and run `sg lock`"
            ));
        }
    }
    // The address the package says it has (choice 1565), before it is kept.
    let shown = format!("{what}: {}", project::FILE);
    let Some((_, own)) = files.iter().find(|(path, _)| *path == project::FILE) else {
        return Err(format!("{what} has no `{}`, which every package has", project::FILE));
    };
    let own = std::str::from_utf8(own).map_err(|_| format!("{shown} is not UTF-8"))?;
    match project::parse(own, Path::new(&shown))?.package {
        Some(said) if said == address => {}
        Some(said) => return Err(format!("{shown}: the package is {said}, and it was asked for as {address}")),
        None => return Err(format!("{shown}: the `{}` of a package says where it is fetched from: `package {address}`", project::FILE)),
    }
    let folder = place_in_cache(&cache, address, version, &found);
    if !is_folder(&folder) {
        let written = scratch.0.join("files");
        written_strictly(&written, &files).map_err(|why| format!("{what} cannot be kept on this system: {why}"))?;
        let above = folder.parent().expect("a folder in the cache is in a folder");
        std::fs::create_dir_all(above).map_err(|error| format!("cannot make a folder in the cache {}: {error}", above.display()))?;
        match std::fs::rename(&written, &folder) {
            Ok(()) => sealed(&folder),
            // Another `sg` may have put the same files there first.
            Err(_) if is_folder(&folder) => {}
            Err(error) => return Err(format!("cannot put {what} into the cache {}: {error}", folder.display())),
        }
    }
    Ok((found, folder))
}

/// What `git ls-tree` lists for the tree of `reference`, read as git writes it and stopped once
/// it lists more than a package could hold (choice 1591). The folders are listed with the
/// files (`-t`), so that git writes of each folder it walks: a tree of folders with nothing in
/// them, which it would walk for ever and say nothing of, is stopped as one of files is (choice
/// 2648).
fn listed(repository: &Path, protocols: &str, reference: &str, limit: &Limit) -> Result<Vec<u8>, String> {
    let mut command = git_on(protocols, repository);
    command.args(["ls-tree", "-r", "-t", "-l", "-z", "--full-tree", &format!("{reference}^{{tree}}")]);
    let read = |out: &mut dyn Read| {
        let mut listing = Vec::new();
        let mut records = 0;
        let mut block = [0u8; 64 << 10];
        loop {
            let read = match out.read(&mut block) {
                Ok(0) => return Ok(listing),
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.to_string()),
            };
            records += block[..read].iter().filter(|byte| **byte == 0).count();
            listing.extend_from_slice(&block[..read]);
            if records > MAX_LISTED || listing.len() > MAX_LISTING_BYTES {
                return Err("git lists more than the 20,000 files and folders `sg` reads of a tag, the packages kept in its folders too".to_string());
            }
        }
    };
    git::bounded(&mut command, None, limit, None, read).map_err(Stopped::why)
}

/// The files git lists, checked before any is read (choice 1574): no link or submodule, names
/// every system can write, no two that differ only in case, and within the limits. The folders
/// with an `sg.project` of their own are other packages and left out (choice 1581).
fn checked(listing: &[u8]) -> Result<Vec<Entry>, String> {
    let mut all = Vec::new();
    for record in listing.split(|byte| *byte == 0).filter(|record| !record.is_empty()) {
        let text = std::str::from_utf8(record).map_err(|_| "the name of a file in it is not UTF-8".to_string())?;
        let (head, path) = text.split_once('\t').ok_or("git listed its files in a way `sg` does not read")?;
        let words: Vec<&str> = head.split_whitespace().collect();
        let [mode, _, object, size] = words[..] else { return Err("git listed its files in a way `sg` does not read".into()) };
        // A folder is listed for its files; one with none is not of the package.
        if mode != "040000" {
            all.push((mode, object, size, path));
        }
    }
    // The folders of other packages, each with its `/`: a path is in one when a folder above it is.
    let nested: HashSet<&str> = all.iter().filter_map(|(.., path)| path.strip_suffix(project::FILE).filter(|folder| folder.ends_with('/'))).collect();
    let mut entries = Vec::new();
    let mut total: u64 = 0;
    for (mode, object, size, path) in all {
        if path.match_indices('/').any(|(at, _)| nested.contains(&path[..=at])) {
            continue;
        }
        // The name first: what is printed of it below can then be printed.
        if let Some(why) = path_problem(path) {
            return Err(format!("the name {path:?} {why}"));
        }
        match mode {
            "100644" | "100755" => {}
            "120000" => return Err(format!("{path} is a link, and a package has none")),
            "160000" => return Err(format!("{path} is a submodule, and a package has none")),
            other => return Err(format!("{path} is of a kind of file git calls {}", project::printable(other))),
        }
        let size: u64 = size.parse().map_err(|_| "git listed its files in a way `sg` does not read".to_string())?;
        if size > MAX_FILE_BYTES {
            return Err(format!("{path} has {size} bytes, more than the 16 MB a file of a package may have"));
        }
        total += size;
        if total > MAX_BYTES {
            return Err("its files have more than the 64 MB a package may have".into());
        }
        entries.push(Entry { path: path.to_string(), object: object.to_string(), size });
        if entries.len() > MAX_FILES {
            return Err("it has more than the 10,000 files a package may have".into());
        }
    }
    // A path and every folder above it, as Windows and macOS see them: without case. Two
    // entries of one name are one file anywhere.
    let mut folded: HashMap<String, &str> = HashMap::new();
    let mut files: HashSet<&str> = HashSet::new();
    for entry in &entries {
        if !files.insert(&entry.path) {
            return Err(format!("{} is in it twice", entry.path));
        }
        let ends = entry.path.match_indices('/').map(|(at, _)| at).chain([entry.path.len()]);
        for end in ends {
            let spelled = &entry.path[..end];
            let first = folded.entry(spelled.to_lowercase()).or_insert(spelled);
            if *first != spelled {
                return Err(format!("{first} and {spelled} differ only in case, and are one file on Windows and macOS"));
            }
        }
    }
    Ok(entries)
}

/// Why a path git gives cannot be a file of a package on every system, as Go's rules for the
/// files of a module have it, or cannot be printed as it is (choice 1591).
fn path_problem(path: &str) -> Option<&'static str> {
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Some("has an empty part, `.` or `..`");
        }
        if part.chars().any(|c| project::is_unseen(c) || c == '\t') {
            return Some("has a character that is not seen as itself: a control character, a mark of direction, one with no width or a space other than the space");
        }
        if part.chars().any(|c| matches!(c, '\\' | ':' | '"' | '*' | '<' | '>' | '?' | '|')) {
            return Some("has a character a name on Windows cannot have");
        }
        if let Some(why) = project::part_problem(part) {
            return Some(why);
        }
        if part.eq_ignore_ascii_case(".git") {
            return Some("has a part `.git`");
        }
    }
    None
}

/// The files written into the new folder `root`, each folder made once and each file made new,
/// and read back: a system that takes two names for one (case, `ſ` and `s`, the two ways of
/// writing `é`) is found here, whatever it takes for one (choice 1591).
fn written_strictly(root: &Path, files: &[(&str, &[u8])]) -> Result<(), String> {
    let at = |path: &str| -> PathBuf { path.split('/').fold(root.to_path_buf(), |folder, part| folder.join(part)) };
    let fail = |path: &str, error: std::io::Error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{path} is the name of another of its files or folders here"),
        _ => format!("cannot write {path}: {error}"),
    };
    std::fs::create_dir(root).map_err(|error| fail(".", error))?;
    let mut made: HashSet<&str> = HashSet::new();
    for (path, bytes) in files {
        for (end, _) in path.match_indices('/') {
            let folder = &path[..end];
            if made.insert(folder) {
                std::fs::create_dir(at(folder)).map_err(|error| fail(folder, error))?;
            }
        }
        let place = at(path);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&place).map_err(|error| fail(path, error))?;
        file.write_all(bytes).map_err(|error| fail(path, error))?;
        drop(file);
        let mut permissions = std::fs::metadata(&place).map_err(|error| fail(path, error))?.permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&place, permissions).map_err(|error| fail(path, error))?;
    }
    let mut found: Vec<String> = Vec::new();
    let mut folders = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, name)) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|error| fail(&name, error))? {
            let entry = entry.map_err(|error| fail(&name, error))?;
            let Ok(part) = entry.file_name().into_string() else { return Err(format!("a name in {name} is not UTF-8 here")) };
            let path = if name.is_empty() { part } else { format!("{name}/{part}") };
            match entry.file_type().map_err(|error| fail(&path, error))?.is_dir() {
                true => folders.push((entry.path(), path)),
                false => found.push(path),
            }
        }
    }
    found.sort();
    let mut wanted: Vec<String> = files.iter().map(|(path, _)| path.to_string()).collect();
    wanted.sort();
    if wanted != found {
        let differs = wanted.iter().zip(&found).find(|(want, have)| want != have).map(|(want, _)| want).or_else(|| wanted.get(found.len())).or_else(|| found.get(wanted.len()));
        return Err(format!("this system keeps the names of its files otherwise than the package writes them ({:?})", differs.map_or("", String::as_str)));
    }
    Ok(())
}

/// The folders of a package kept in the cache made read only too, as Go's are, so that no
/// program changes what every program of the user reads (choice 1591). Its files are read only
/// already.
fn sealed(folder: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut folders = vec![folder.to_path_buf()];
        while let Some(folder) = folders.pop() {
            if let Ok(read) = std::fs::read_dir(&folder) {
                folders.extend(read.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()));
            }
            let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555));
        }
    }
    #[cfg(not(unix))]
    let _ = folder;
}

/// The bytes of each file, from `git cat-file --batch`.
fn read_blobs(repository: &Path, protocols: &str, entries: &[Entry], limit: &Limit) -> Result<Vec<Vec<u8>>, String> {
    let mut command = git_on(protocols, repository);
    command.args(["cat-file", "--batch"]);
    let asked: String = entries.iter().map(|entry| format!("{}\n", entry.object)).collect();
    let sizes: Vec<u64> = entries.iter().map(|entry| entry.size).collect();
    let read = move |out: &mut dyn Read| {
        let mut out = BufReader::new(out);
        let mut blobs = Vec::with_capacity(sizes.len());
        let wrong = || "git gave the files in a way `sg` does not read".to_string();
        for size in sizes {
            let mut header = String::new();
            out.by_ref().take(256).read_line(&mut header).map_err(|error| error.to_string())?;
            let words: Vec<&str> = header.split_whitespace().collect();
            if words.len() != 3 || words[1] != "blob" || words[2].parse::<u64>().ok() != Some(size) {
                return Err(wrong());
            }
            let mut bytes = vec![0; size as usize];
            out.read_exact(&mut bytes).map_err(|error| error.to_string())?;
            let mut end = [0u8; 1];
            out.read_exact(&mut end).map_err(|error| error.to_string())?;
            blobs.push(bytes);
        }
        Ok(blobs)
    };
    git::bounded(&mut command, Some(asked.into_bytes()), limit, None, read).map_err(Stopped::why)
}

/// The SHA-256 of a tree of files (choice 1572): in the byte order of their paths, each path, a
/// byte 0, its length in eight bytes from the most significant and its bytes.
pub fn tree_sum(files: &mut [(&str, &[u8])]) -> String {
    files.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut sum = Sha256::default();
    for (path, bytes) in files.iter() {
        sum.update(path.as_bytes());
        sum.update(&[0]);
        sum.update(&(bytes.len() as u64).to_be_bytes());
        sum.update(bytes);
    }
    format!("sha256-{}", sha256::hex(&sum.finish()))
}

/// The places in `range` of `text` with code only `unsafe` allows (choice 1562): the words
/// `unsafe` and `extern`, an `extern` with the library it names when it names one.
pub fn unsafe_words(text: &str, range: Span) -> Vec<(Span, &'static str, Option<String>)> {
    let mut found = Vec::new();
    if let Ok(tokens) = lexer::lex(text, range, false) {
        unsafe_tokens(text, &tokens, &mut found);
    }
    found
}

fn unsafe_tokens(text: &str, tokens: &[lexer::Token], found: &mut Vec<(Span, &'static str, Option<String>)>) {
    for (at, token) in tokens.iter().enumerate() {
        match &token.tok {
            Tok::Ident(word) if word == "unsafe" => found.push((token.span, "unsafe", None)),
            Tok::Ident(word) if word == "extern" => {
                let library = match tokens.get(at + 1).map(|next| &next.tok) {
                    Some(Tok::Str(name)) => Some(name.clone()),
                    _ => None,
                };
                found.push((token.span, "extern", library));
            }
            Tok::Interp(parts) => {
                for part in parts {
                    if let Part::Code(span, _) = part {
                        if let Ok(inner) = lexer::lex(text, *span, true) {
                            unsafe_tokens(text, &inner, found);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether the source files of a package in `folder` have `unsafe`, and the libraries of C they
/// link, for the lock.
fn scan(folder: &Path) -> (bool, Vec<String>) {
    let root = folder;
    let mut uses_unsafe = false;
    let mut libraries: Vec<String> = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(read) = std::fs::read_dir(&folder) else { continue };
        for entry in read.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "sg") {
                // A file of the package, also through a link that stays in it, as the program
                // reads it (choice 2606).
                let Ok(text) = crate::reading::source(&path, Some(root)) else { continue };
                for (_, _, library) in unsafe_words(&text, Span::new(0, text.len())) {
                    uses_unsafe = true;
                    // Only a name the checker takes is written in the lock (choice 1591).
                    if let Some(library) = library.filter(|library| crate::check::is_library_name(library)) {
                        libraries.push(library);
                    }
                }
            }
        }
    }
    libraries.sort();
    libraries.dedup();
    (uses_unsafe, libraries)
}

/// The packages the program of `project` uses, with the versions minimal version selection
/// chooses (choice 1577): every version a `require` reaches is read, the newest of each package
/// is taken, and the lock keeps those reached through the versions taken. The packages a `local`
/// line takes from a folder have no line (choice 1578); what the old lock holds is not fetched
/// again.
pub fn resolve(project: &Project, old: &[Locked]) -> Result<Vec<Locked>, String> {
    resolve_in(&Places::of_environment(), &mut run_budget(), project, old)
}

fn resolve_in(places: &Places, budget: &mut Budget, project: &Project, old: &[Locked]) -> Result<Vec<Locked>, String> {
    type Key = (String, u64);
    let folder = project.path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut locals: HashMap<Key, PathBuf> = HashMap::new();
    for require in &project.requires {
        if let Some(local) = project.locals.iter().find(|local| local.name == require.name) {
            locals.insert((require.address.clone(), require.version.major), crate::source::cleaned(&folder.join(&local.folder)));
        }
    }
    let mut newest: HashMap<Key, Version> = HashMap::new();
    let mut needs: HashMap<(String, Version), Vec<(String, Version)>> = HashMap::new();
    let mut found: HashMap<(String, Version), (String, PathBuf)> = HashMap::new();
    let mut waiting: Vec<(String, Version)> = project.requires.iter().map(|require| (require.address.clone(), require.version)).collect();
    let mut seen: HashSet<(String, Version)> = HashSet::new();
    while let Some((address, version)) = waiting.pop() {
        if !seen.insert((address.clone(), version)) {
            continue;
        }
        // A package may ask for a version of itself that asks for the next, without end.
        if seen.len() > budget.limits.versions {
            return Err(format!("the packages of the program reach more than the {} versions of packages `sg` reads to choose among them; the last is {address} {version}", budget.limits.versions));
        }
        let key = (address.clone(), version.major);
        let best = newest.entry(key.clone()).or_insert(version);
        *best = (*best).max(version);
        let own = match locals.get(&key) {
            Some(place) => project::read(place)?.ok_or_else(|| format!("{} has no `{}`, which every package has, with its `package` line", place.display(), project::FILE))?,
            None => {
                let known = old.iter().find(|entry| entry.address == address && entry.version == version).map(|entry| entry.sum.as_str());
                let (sum, place) = fetched_in(places, budget, &address, version, known)?;
                found.insert((address.clone(), version), (sum, place.clone()));
                project::read(&place)?.ok_or_else(|| format!("{address} {version} has no `{}`, which every package has", project::FILE))?
            }
        };
        match &own.package {
            Some(said) if *said == address => {}
            Some(said) => return Err(format!("{}: the package is {said}, and it was asked for as {address}", own.path.display())),
            None => return Err(format!("{}: the `{}` of a package says where it is fetched from: `package {address}`", own.path.display(), project::FILE)),
        }
        let wanted: Vec<(String, Version)> = own.requires.iter().map(|require| (require.address.clone(), require.version)).collect();
        waiting.extend(wanted.iter().cloned());
        needs.insert((address, version), wanted);
    }
    let mut reached: Vec<Key> = Vec::new();
    let mut next: Vec<Key> = project.requires.iter().map(|require| (require.address.clone(), require.version.major)).collect();
    while let Some(key) = next.pop() {
        if reached.contains(&key) {
            continue;
        }
        let version = newest[&key];
        next.extend(needs[&(key.0.clone(), version)].iter().map(|(address, version)| (address.clone(), version.major)));
        reached.push(key);
    }
    let mut lock = Vec::new();
    for key in reached {
        if locals.contains_key(&key) {
            continue;
        }
        let version = newest[&key];
        let (sum, place) = &found[&(key.0.clone(), version)];
        let (uses_unsafe, libraries) = scan(place);
        lock.push(Locked { address: key.0, version, sum: sum.clone(), uses_unsafe, libraries });
    }
    lock.sort_by(|a, b| (&a.address, a.version.major).cmp(&(&b.address, b.version.major)));
    Ok(lock)
}

/// A command of packages that went wrong: a command line that is not a usage, or a message.
pub enum Failure {
    Usage,
    Error(String),
}

impl From<String> for Failure {
    fn from(message: String) -> Failure {
        Failure::Error(message)
    }
}

/// `sg add`, `sg update`, `sg remove` and `sg lock` (choices 1564 and 1580), on the
/// `sg.project` of the current folder.
pub fn command(words: &[String]) -> Result<(), Failure> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["lock"] => lock(),
        ["add", spec] => add(spec),
        ["update"] => update(None),
        ["update", name] => update(Some(name)),
        ["remove", name] => remove(name),
        _ => Err(Failure::Usage),
    }
}

/// The text of `sg.project` here; with `new`, an empty one when there is none.
fn project_text(new: bool) -> Result<String, String> {
    match project::text_in(Path::new(""), project::FILE, project::MAX_BYTES)? {
        Some(text) => Ok(text),
        None if new => Ok(String::new()),
        None => Err(format!("there is no `{}` in this folder", project::FILE)),
    }
}

fn parsed(text: &str) -> Result<Project, String> {
    project::parse(text, Path::new(project::FILE))
}

/// Whether the program allows the package `unsafe`: its own `require` line ends in `unsafe`.
fn allowed(project: &Project, entry: &Locked) -> bool {
    project.requires.iter().any(|require| require.address == entry.address && require.version.major == entry.version.major && require.allows_unsafe)
}

/// What changed between the old lock and the new, and what of the new uses `unsafe` that the
/// program does not allow yet (choice 1564).
fn report(old: &[Locked], new: &[Locked], project: &Project) {
    for entry in new {
        let what = match old.iter().find(|before| before.same_package(entry)) {
            None => "added".to_string(),
            Some(before) if before.version != entry.version => format!("{} before", before.version),
            Some(before) if before.sum != entry.sum => "other files than before".to_string(),
            Some(_) => continue,
        };
        let mut uses = String::new();
        if entry.uses_unsafe {
            uses.push_str(", uses `unsafe`");
        }
        if !entry.libraries.is_empty() {
            uses.push_str(&format!(", links the C libraries {}", entry.libraries.join(", ")));
        }
        println!("{} {} ({what}{uses})", entry.address, entry.version);
        if entry.uses_unsafe && !allowed(project, entry) {
            println!("    the program builds with it once a `require` line of it ends in `unsafe`: `require {} {} {} unsafe`", line_name(&entry.address), entry.address, entry.version);
        }
    }
    for before in old {
        if !new.iter().any(|entry| entry.same_package(before)) {
            println!("{} {} (taken away)", before.address, before.version);
        }
    }
}

/// The name a line of the program gives a package unless it says another: the last part of
/// its address, made one that can be written.
fn line_name(address: &str) -> String {
    let last = address.rsplit('/').next().unwrap_or(address);
    match project::is_name(last) {
        true => last.to_string(),
        false => project::suggested(last),
    }
}

/// Writes `sg.project` when it changed and the lock, which is taken away when it has nothing.
fn save(before: &str, text: &str, lock: &[Locked]) -> Result<(), String> {
    if before != text {
        replaced(project::FILE, text)?;
    }
    if lock.is_empty() {
        return match std::fs::remove_file(LOCK) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("cannot take away {LOCK}: {error}")),
            _ => Ok(()),
        };
    }
    replaced(LOCK, &lock_text(lock))
}

/// The file `name` of this folder with `text` in it: written into a file made new beside it and
/// put in its place, so that a link there is replaced and not followed (choice 1591), and a file
/// is never half written.
fn replaced(name: &str, text: &str) -> Result<(), String> {
    use std::sync::atomic::AtomicUsize;
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let fail = |error: std::io::Error| format!("cannot write {name}: {error}");
    let new = format!(".{name}.{}-{}.new", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&new).and_then(|mut file| file.write_all(text.as_bytes()));
    if let Err(error) = written.and_then(|()| std::fs::rename(&new, name)) {
        let _ = std::fs::remove_file(&new);
        return Err(fail(error));
    }
    Ok(())
}

fn lock() -> Result<(), Failure> {
    let text = project_text(false)?;
    let project = parsed(&text)?;
    let old = read_lock(Path::new(""))?;
    let new = resolve(&project, &old)?;
    report(&old, &new, &project);
    save(&text, &text, &new)?;
    Ok(())
}

/// `sg add example.com/ada/xml@1.4`: the newest tag that fits, on a line of its own.
fn add(spec: &str) -> Result<(), Failure> {
    let (address, wanted) = match spec.split_once('@') {
        Some((address, wanted)) => (address, Some(wanted)),
        None => (spec, None),
    };
    project::address_ok(address)?;
    let fits: Vec<u64> = match wanted {
        None => Vec::new(),
        Some(wanted) => {
            let numbers: Option<Vec<u64>> = wanted.split('.').map(|part| part.parse().ok().filter(|_| part.bytes().all(|b| b.is_ascii_digit()))).collect();
            match numbers {
                Some(numbers) if (1..=3).contains(&numbers.len()) => numbers,
                _ => return Err(Failure::Error(format!("`{wanted}` is not a version to look for: it is `1`, `1.4` or `1.4.2`"))),
            }
        }
    };
    let text = project_text(true)?;
    let project = parsed(&text)?;
    let tags = tags(address)?;
    let chosen = tags.iter().rev().find(|version| [version.major, version.minor, version.patch].iter().zip(&fits).all(|(have, want)| have == want)).copied();
    let Some(chosen) = chosen else {
        let had: Vec<String> = tags.iter().map(|version| version.to_string()).collect();
        let had = match had.is_empty() {
            true => "it has no tag `vX.Y.Z`".to_string(),
            false => format!("its versions are {}", had.join(", ")),
        };
        return Err(Failure::Error(format!("{address} has no version that fits `{spec}`: {had}")));
    };
    if let Some(other) = project.requires.iter().find(|require| require.address == address && require.version.major == chosen.major) {
        return Err(Failure::Error(format!("{}:{}: {address} {} is required there already; `sg update {}` takes a newer version", project::FILE, other.line, chosen.major, other.name)));
    }
    let name = line_name(address);
    if let Some(other) = project.requires.iter().find(|require| require.name == name) {
        return Err(Failure::Error(format!(
            "{}:{}: `{name}` is the name of another package; write the line with a name of your own, `require {name}2 {address} {chosen}`, and run `sg lock`",
            project::FILE,
            other.line
        )));
    }
    let mut new_text = text.clone();
    if !new_text.is_empty() && !new_text.ends_with('\n') {
        new_text.push('\n');
    }
    new_text.push_str(&format!("require {name} {address} {chosen}\n"));
    let new_project = parsed(&new_text)?;
    let old = read_lock(Path::new(""))?;
    let new = resolve(&new_project, &old)?;
    report(&old, &new, &new_project);
    save(&text, &new_text, &new)?;
    Ok(())
}

/// `sg update [name]`: the newest version of the same major version of each package the program
/// names, or of the one named. A version that starts to use `unsafe` the program does not
/// allow stops it, and nothing is written (choice 1562).
fn update(name: Option<&str>) -> Result<(), Failure> {
    let text = project_text(false)?;
    let project = parsed(&text)?;
    let local = |require: &project::Require| project.locals.iter().any(|local| local.name == require.name);
    let targets: Vec<&project::Require> = match name {
        Some(name) => {
            let Some(require) = project.requires.iter().find(|require| require.name == name) else {
                return Err(Failure::Error(format!("there is no package `{name}` in {}", project::FILE)));
            };
            if local(require) {
                return Err(Failure::Error(format!("`{name}` is taken from a folder by its `local` line, and has no version to update")));
            }
            vec![require]
        }
        None => project.requires.iter().filter(|require| !local(require)).collect(),
    };
    let mut new_text = text.clone();
    for require in targets {
        let newest = tags(&require.address)?.into_iter().filter(|version| version.major == require.version.major).max();
        if let Some(newest) = newest.filter(|newest| *newest > require.version) {
            new_text = with_line(&new_text, require.line, Some(&with_version(&line_of(&new_text, require.line), &require.address, newest)));
        }
    }
    let new_project = parsed(&new_text)?;
    let old = read_lock(Path::new(""))?;
    let new = resolve(&new_project, &old)?;
    for entry in &new {
        let was_safe = old.iter().any(|before| before.same_package(entry) && !before.uses_unsafe);
        if entry.uses_unsafe && was_safe && !allowed(&new_project, entry) {
            return Err(Failure::Error(format!(
                "{} {} uses `unsafe`, which the version before did not, and nothing is written; to take it, a `require` line of it ends in `unsafe`: `require {} {} {} unsafe`",
                entry.address,
                entry.version,
                line_name(&entry.address),
                entry.address,
                entry.version
            )));
        }
    }
    if new == old && new_text == text {
        println!("every package is at its newest version");
        return Ok(());
    }
    report(&old, &new, &new_project);
    save(&text, &new_text, &new)?;
    Ok(())
}

/// `sg remove name`: its `require` line and its `local` line.
fn remove(name: &str) -> Result<(), Failure> {
    let text = project_text(false)?;
    let project = parsed(&text)?;
    let Some(require) = project.requires.iter().find(|require| require.name == name) else {
        return Err(Failure::Error(format!("there is no package `{name}` in {}", project::FILE)));
    };
    let mut lines: Vec<usize> = project.locals.iter().filter(|local| local.name == name).map(|local| local.line).collect();
    lines.push(require.line);
    lines.sort_unstable_by(|a, b| b.cmp(a));
    let mut new_text = text.clone();
    for line in lines {
        new_text = with_line(&new_text, line, None);
    }
    let new_project = parsed(&new_text)?;
    let old = read_lock(Path::new(""))?;
    let new = resolve(&new_project, &old)?;
    report(&old, &new, &new_project);
    save(&text, &new_text, &new)?;
    Ok(())
}

/// The line numbered `number` (from 1), without its end.
fn line_of(text: &str, number: usize) -> String {
    text.lines().nth(number - 1).unwrap_or("").to_string()
}

/// The text with its line `number` put in place of by `new`, or taken away.
fn with_line(text: &str, number: usize, new: Option<&str>) -> String {
    let mut out = String::new();
    for (at, line) in text.split_inclusive('\n').enumerate() {
        if at + 1 != number {
            out.push_str(line);
            continue;
        }
        if let Some(new) = new {
            out.push_str(new);
            out.push_str(if line.ends_with("\r\n") { "\r\n" } else if line.ends_with('\n') { "\n" } else { "" });
        }
    }
    out
}

/// A `require` line with another version after its address, the rest as it was written.
fn with_version(line: &str, address: &str, version: Version) -> String {
    let Some(at) = line.find(address) else { return line.to_string() };
    let after = at + address.len();
    let rest = &line[after..];
    let start = after + (rest.len() - rest.trim_start().len());
    let end = start + line[start..].find(char::is_whitespace).unwrap_or(line.len() - start);
    format!("{}{version}{}", &line[..start], &line[end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of a fetch that a program left by a stopped git still writes in, as
    /// `index-pack` does until it finds its pipes closed, is taken away all the same (choice 2685).
    #[test]
    fn a_scratch_still_written_in_is_taken_away() {
        let cache = std::env::temp_dir().join(format!("sg-fetch-scratch-{}", std::process::id()));
        std::fs::create_dir_all(&cache).unwrap();
        let scratch = Scratch::new(&cache).unwrap();
        let (folder, pack) = (scratch.0.clone(), scratch.0.join("pack"));
        std::fs::create_dir(&pack).unwrap();
        // It writes into the folder that is there, and stops a while after that folder is gone.
        let writes = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_millis(300);
            let mut count = 0u32;
            while Instant::now() < until {
                let _ = std::fs::write(pack.join(format!("tmp_pack_{count}")), [0u8; 64]);
                count += 1;
            }
        });
        std::thread::sleep(Duration::from_millis(20));
        drop(scratch);
        writes.join().unwrap();
        let left = folder.exists();
        let _ = std::fs::remove_dir_all(&cache);
        assert!(!left);
    }

    #[test]
    fn reads_and_writes_the_lock() {
        let text = "// Written by `sg`; `sg lock` writes it again from `sg.project`.\nexample.com/ada/xml 1.4.0 sha256-0000000000000000000000000000000000000000000000000000000000000000\nexample.com/bo/zlib 1.2.0 sha256-1111111111111111111111111111111111111111111111111111111111111111 unsafe c=m,z\n";
        let lock = parse_lock(text, Path::new(LOCK)).unwrap();
        assert!(lock[1].uses_unsafe && lock[1].libraries == ["m", "z"] && !lock[0].uses_unsafe);
        assert_eq!(lock_text(&lock), text);
        let error = |text: &str| parse_lock(text, Path::new(LOCK)).err().unwrap_or_default();
        assert!(error("example.com/ada/xml 1.4.0").contains("an address, a version and a SHA-256"));
        assert!(error("example.com/ada/xml 1.4.0 sha256-00").contains("64 hexadecimal digits"));
        assert!(error("example.com/ada/xml 1.4.0 sha256-0000000000000000000000000000000000000000000000000000000000000000 safe").contains("not a word of the lock"));
        assert!(error("example.com/ada/xml 1.4.0 sha256-0000000000000000000000000000000000000000000000000000000000000000\nexample.com/ada/xml 1.5.0 sha256-0000000000000000000000000000000000000000000000000000000000000000").contains("two lines"));
        // The libraries are names the checker takes, and nothing printed comes out as it is.
        for words in ["c=z,", "c=$(id)", "c=-lz", "c=z\u{1b}[2K"] {
            let said = error(&format!("example.com/ada/xml 1.4.0 sha256-{} {words}", "0".repeat(64)));
            assert!(said.contains("not a word of the lock") && !said.contains('\u{1b}'), "{said}");
        }
    }

    #[test]
    fn hashes_a_tree_in_the_order_of_its_paths() {
        let mut one: Vec<(&str, &[u8])> = vec![("b.sg", b"two"), ("a/x.sg", b"one")];
        let mut two: Vec<(&str, &[u8])> = vec![("a/x.sg", b"one"), ("b.sg", b"two")];
        assert_eq!(tree_sum(&mut one), tree_sum(&mut two));
        // The length keeps a path and its bytes apart: `ab` + `c` is not `a` + `bc`.
        assert_ne!(tree_sum(&mut [("ab", b"c")]), tree_sum(&mut [("a", b"bc")]));
        // The SHA-256 of the bytes: "x.sg", 0, length 1 in eight bytes, "1".
        let mut sum = Sha256::default();
        sum.update(b"x.sg\0\0\0\0\0\0\0\0\x011");
        assert_eq!(tree_sum(&mut [("x.sg", b"1")]), format!("sha256-{}", sha256::hex(&sum.finish())));
    }

    #[test]
    fn refuses_names_not_every_system_has() {
        for bad in ["con .sg", "lib/aux  .txt", "a/../b", "a//b", "con.sg", "lib/LPT1", "x:y", "a\\b", "name.", "name ", "GIT~1/x", ".git/config", "a\u{1}", "CONIN$", "conout$.sg", "COM\u{b9}.sg", "lpt\u{b2}", "a\u{202e}gs.exe", "zero\u{200b}width.sg", "tab\tbed.sg", "nb\u{a0}sp.sg", "tag\u{e0041}.sg", "look\u{fe0f}.sg", "number\u{600}.sg", "sign\u{13430}.sg", "short\u{1bca0}.sg", "kaithi\u{110bd}.sg"] {
            assert!(path_problem(bad).is_some(), "{bad}");
        }
        for good in ["xml/reader.sg", "console.sg", "com10.sg", "a~b.sg", ".gitignore", "README.md", "été.sg"] {
            assert!(path_problem(good).is_none(), "{good}");
        }
    }

    #[test]
    fn edits_a_line() {
        assert_eq!(with_version("require xml example.com/ada/xml 1.4.0 unsafe // why", "example.com/ada/xml", Version { major: 1, minor: 5, patch: 0 }), "require xml example.com/ada/xml 1.5.0 unsafe // why");
        assert_eq!(with_line("a\r\nb\r\nc", 2, Some("x")), "a\r\nx\r\nc");
        assert_eq!(with_line("a\nb\nc\n", 2, None), "a\nc\n");
        assert_eq!(with_line("a\nb\nc", 3, Some("x")), "a\nb\nx");
    }

    #[test]
    fn finds_unsafe_in_code_only() {
        let text = "// unsafe in a comment\nvar s = \"extern\"\nextern \"z\" {\n    int crc(int a)\n}\nvoid f() {\n    print($\"{unsafe p[0]}\")\n}\n";
        let found: Vec<(&str, Option<String>)> = unsafe_words(text, Span::new(0, text.len())).into_iter().map(|(_, word, library)| (word, library)).collect();
        assert_eq!(found, [("extern", Some("z".to_string())), ("unsafe", None)]);
    }

    #[test]
    fn writes_each_file_once_and_reads_them_back() {
        let root = std::env::temp_dir().join(format!("sg-written-strictly-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut files: Vec<(&str, &[u8])> = vec![("a/b/c.sg", b"1"), ("a/d.sg", b"2"), ("e.sg", b"3")];
        assert_eq!(written_strictly(&root, &files), Ok(()));
        assert!(std::fs::metadata(root.join("a/b/c.sg")).unwrap().permissions().readonly());
        // A folder that is there is not taken: the files of another package are never mixed in.
        assert!(written_strictly(&root, &files).unwrap_err().contains(". is the name of another"));
        let _ = make_writable_and_remove(&root);
        files.push(("e.sg", b"4"));
        assert!(written_strictly(&root, &files).unwrap_err().contains("e.sg is the name of another of its files"));
        let _ = make_writable_and_remove(&root);
    }

    fn make_writable_and_remove(root: &Path) -> std::io::Result<()> {
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder)?.flatten() {
                let mut permissions = entry.metadata()?.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                std::fs::set_permissions(entry.path(), permissions)?;
                if entry.file_type()?.is_dir() {
                    folders.push(entry.path());
                }
            }
        }
        std::fs::remove_dir_all(root)
    }

    /// `git` for a repository of the tests, without the settings of the user or of the system.
    fn test_git(repository: &Path, words: &[&str], index: Option<&Path>, input: &[u8]) -> String {
        use std::process::{Command, Stdio};
        let mut command = Command::new("git");
        command.arg("-C").arg(repository).args(["-c", "user.name=SG", "-c", "user.email=sg@example.com", "-c", "commit.gpgsign=false"]).args(words);
        command.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", repository.join("no-such-config")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        let mut child = command.spawn().expect("git is installed where the tests run");
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {words:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// A version of a package in the mirror: its `sg.project` with `requires` and a file of
    /// `bytes` bytes that do not pack small.
    fn publish(mirror: &Path, address: &str, version: &str, requires: &str, bytes: usize) {
        let repository = mirror.join(address);
        if !repository.exists() {
            std::fs::create_dir_all(&repository).unwrap();
            test_git(&repository, &["init", "-q", "--bare"], None, b"");
        }
        let index = repository.join("test-index");
        let _ = std::fs::remove_file(&index);
        let mut noise = Vec::with_capacity(bytes);
        let mut state = 0x9e37_79b9_7f4a_7c15u64 ^ (bytes as u64);
        while noise.len() < bytes {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            noise.push((state >> 56) as u8);
        }
        for (path, text) in [("sg.project", format!("package {address}\n{requires}").into_bytes()), ("data.bin", noise)] {
            let object = test_git(&repository, &["hash-object", "-w", "--stdin", "--no-filters"], None, &text);
            test_git(&repository, &["update-index", "--add", "--cacheinfo", &format!("100644,{object},{path}")], Some(&index), b"");
        }
        let tree = test_git(&repository, &["write-tree"], Some(&index), b"");
        let commit = test_git(&repository, &["commit-tree", &tree, "-m", version], None, b"");
        test_git(&repository, &["update-ref", &format!("refs/tags/v{version}"), &commit], None, b"");
    }

    /// A folder of the tests made new, and the places of a mirror and a cache in it.
    fn places(name: &str) -> (PathBuf, Places) {
        let dir = std::env::temp_dir().join(format!("sg-fetch-{name}-{}", std::process::id()));
        if dir.exists() {
            make_writable_and_remove(&dir).unwrap();
        }
        std::fs::create_dir_all(dir.join("mirror")).unwrap();
        let places = Places { cache: Ok(dir.join("cache")), mirror: Some(dir.join("mirror")) };
        (dir, places)
    }

    fn version(patch: u64) -> Version {
        Version { major: 1, minor: 0, patch }
    }

    /// One run fetches no more than its limits (choice 2648): of versions a resolution reads,
    /// of bytes kept, of bytes git brings, of time. What was fetched before a limit is in the
    /// cache, and the next run goes on from there.
    #[test]
    fn a_run_fetches_within_its_limits() {
        let (dir, places) = places("limits");
        let chain = "example.com/mal/chain";
        // Each version asks for the next, and the last for one that is not there.
        for patch in 0..8 {
            publish(&dir.join("mirror"), chain, &format!("1.0.{patch}"), &format!("require self {chain} 1.0.{}\n", patch + 1), 40_000);
        }
        let program = project::parse(&format!("require chain {chain} 1.0.0\n"), &dir.join("program").join(project::FILE)).unwrap();
        let most = |change: fn(&mut Limits)| {
            let mut limits = LIMITS;
            change(&mut limits);
            Budget::new(limits)
        };
        let said = resolve_in(&places, &mut most(|limits| limits.versions = 5), &program, &[]).unwrap_err();
        assert_eq!(said, "the packages of the program reach more than the 5 versions of packages `sg` reads to choose among them; the last is example.com/mal/chain 1.0.5");
        // With all the versions allowed, the chain is read to the tag that is not there.
        let said = resolve_in(&places, &mut Budget::new(LIMITS), &program, &[]).unwrap_err();
        assert!(said.starts_with("cannot fetch the tag v1.0.8 of example.com/mal/chain"), "{said}");

        // The bytes kept: two versions of 40,000 bytes fit in 100,000, the third does not, and
        // a run after it takes the two from the cache and fetches on.
        let (dir, places) = self::places("kept");
        for patch in 0..5 {
            publish(&dir.join("mirror"), chain, &format!("1.0.{patch}"), "", 40_000);
        }
        let mut budget = most(|limits| limits.kept = 100_000);
        let mut sums = Vec::new();
        for patch in 0..2 {
            sums.push(fetched_in(&places, &mut budget, chain, version(patch), None).unwrap().0);
        }
        let said = fetched_in(&places, &mut budget, chain, version(2), None).unwrap_err();
        assert_eq!(said, "example.com/mal/chain 1.0.2 is not fetched: with it the packages fetched have more than the 100000 bytes one run of `sg` fetches; what was fetched is kept, and running it again goes on from there");
        let mut budget = most(|limits| limits.kept = 100_000);
        for patch in 0..2 {
            assert_eq!(fetched_in(&places, &mut budget, chain, version(patch), Some(&sums[patch as usize])).unwrap().0, sums[patch as usize]);
        }
        fetched_in(&places, &mut budget, chain, version(2), None).unwrap();
        fetched_in(&places, &mut budget, chain, version(3), None).unwrap();
        assert!(fetched_in(&places, &mut budget, chain, version(4), None).is_err());

        // The bytes git brings: a pack of 40,000 bytes that do not pack small is more than 10,000.
        let mut budget = most(|limits| limits.brought = 10_000);
        let said = fetched_in(&places, &mut budget, chain, version(4), None).unwrap_err();
        assert_eq!(said, "cannot fetch the tag v1.0.4 of example.com/mal/chain: git brought more than the 10000 bytes one run of `sg` fetches; what was fetched is kept, and running it again goes on from there");

        // The time: a run that has none left starts no git.
        let mut budget = most(|limits| limits.run = Duration::ZERO);
        let said = fetched_in(&places, &mut budget, chain, version(4), None).unwrap_err();
        assert_eq!(said, "cannot fetch the tag v1.0.4 of example.com/mal/chain: fetching packages took more than the 0 seconds one run of `sg` gives it; what was fetched is kept, and running it again goes on from there");
        assert_eq!(tags_in(&places, &mut budget, chain).unwrap_err(), "cannot read the tags of example.com/mal/chain: fetching packages took more than the 0 seconds one run of `sg` gives it; what was fetched is kept, and running it again goes on from there");
        assert_eq!(tags_in(&places, &mut Budget::new(LIMITS), chain).unwrap(), (0..5).map(version).collect::<Vec<_>>());

        // Nothing of a fetch that was stopped is left in the cache, and a folder of a fetch
        // that an `sg` now gone left there is taken away once it is old.
        let cache = places.cache().unwrap();
        let left = || std::fs::read_dir(&cache).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with("tmp-")).count();
        assert_eq!(left(), 0);
        std::fs::create_dir_all(cache.join("tmp-1-2-3").join("git")).unwrap();
        sweep(&cache, STALE);
        assert_eq!(left(), 1);
        sweep(&cache, Duration::ZERO);
        assert_eq!(left(), 0);
        for name in ["limits", "kept"] {
            let _ = make_writable_and_remove(&std::env::temp_dir().join(format!("sg-fetch-{name}-{}", std::process::id())));
        }
    }

    /// The cache is a folder of the user's alone to write (choice 2648): `sg` makes it so,
    /// and takes nothing from one others can write in.
    #[cfg(unix)]
    #[test]
    fn the_cache_is_the_users_own() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, places) = places("own");
        let cache = places.made_cache().unwrap();
        assert_eq!(std::fs::metadata(&cache).unwrap().permissions().mode() & 0o777, 0o700);
        for (mode, taken) in [(0o755, true), (0o775, false), (0o757, false), (0o1777, false), (0o700, true)] {
            std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(mode)).unwrap();
            for found in [places.cache(), places.made_cache()] {
                match found {
                    Ok(_) => assert!(taken, "{mode:o}"),
                    Err(why) => assert!(!taken && why.contains("can be written by other users") && why.contains(&format!("its mode is {mode:o}")) && why.contains("SG_CACHE names another folder"), "{mode:o}: {why}"),
                }
            }
        }
        let _ = make_writable_and_remove(&dir);
    }

    #[test]
    fn keeps_a_package_under_its_address_and_version() {
        let version = Version { major: 1, minor: 4, patch: 0 };
        let place = place_in_cache(Path::new("cache"), "example.com/ada/xml", version, "sha256-00");
        assert_eq!(place, Path::new("cache").join("example.com").join("ada").join("xml@1.4.0").join("sha256-00"));
    }
}
