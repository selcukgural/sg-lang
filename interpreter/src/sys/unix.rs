//! What the interpreter asks Linux and macOS: random bytes, the clocks, the calls of the file
//! system that the standard library of Rust does not make as the language needs them, and other
//! programs. Windows has the same functions in `windows.rs`.


use crate::interp::Value;

/// `Entropy.fill(ref bytes)`: the random bytes of the system, as compiled code reads them
/// (`arc4random_buf` on macOS and the BSDs, `getrandom` on Linux). `false` if the system gave none.
pub(crate) fn entropy(bytes: &mut [u8]) -> bool {
    #[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
    {
        extern "C" {
            fn arc4random_buf(buf: *mut std::ffi::c_void, len: usize);
        }
        // SAFETY: the buffer holds `len` bytes.
        unsafe { arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len()) };
        true
    }
    #[cfg(not(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd")))]
    {
        extern "C" {
            fn getrandom(buf: *mut std::ffi::c_void, len: usize, flags: std::ffi::c_uint) -> isize;
        }
        let mut got = 0;
        while got < bytes.len() {
            // SAFETY: the rest of the buffer holds `len - got` bytes.
            let n = unsafe { getrandom(bytes[got..].as_mut_ptr().cast(), bytes.len() - got, 0) };
            if n > 0 {
                got += n as usize;
            } else if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            } else {
                return false;
            }
        }
        true
    }
}

/// `Clock.monotonic()` and `Clock.wall()`: the real clocks, not the clock of the run, so that
/// what a program measures is the time it took. Read with `clock_gettime`, as compiled code reads
/// them, so that the monotonic clock is the same one: on macOS `CLOCK_UPTIME_RAW`, which stops
/// while the machine sleeps, as Linux's `CLOCK_MONOTONIC` and Rust's `Instant` (choice 1674).
/// `Task.processorCount()` (1856): Rust's `available_parallelism`, which the C runtime counts the
/// same way (the affinity and the cgroup's quota on Linux, the processors on line on macOS).
pub(crate) fn processor_count() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

pub(crate) fn clock(wall: bool) -> i128 {
    #[repr(C)]
    struct Timespec {
        seconds: i64,
        nanoseconds: std::ffi::c_long,
    }
    extern "C" {
        fn clock_gettime(clock: std::ffi::c_int, time: *mut Timespec) -> std::ffi::c_int;
    }
    const REALTIME: std::ffi::c_int = 0;
    #[cfg(target_os = "macos")]
    const MONOTONIC: std::ffi::c_int = 8;
    #[cfg(not(target_os = "macos"))]
    const MONOTONIC: std::ffi::c_int = 1;
    let mut time = Timespec { seconds: 0, nanoseconds: 0 };
    // SAFETY: `time` is a `struct timespec` that lives across the call.
    unsafe { clock_gettime(if wall { REALTIME } else { MONOTONIC }, &mut time) };
    i128::from(time.seconds) * 1_000_000_000 + i128::from(time.nanoseconds)
}

/// `Clock.offsetAt(seconds)`: how many seconds the time zone of the system (`TZ`,
/// `/etc/localtime`) is ahead of UTC at that moment, as `localtime_r` gives the local date and
/// time, which compiled code reads the same way; 0 when the C library does not say.
pub(crate) fn local_offset(seconds: i64) -> i32 {
    use std::ffi::{c_char, c_int, c_long};
    // `struct tm` of glibc and of macOS, which are the same.
    #[repr(C)]
    struct Tm {
        second: c_int,
        minute: c_int,
        hour: c_int,
        day: c_int,
        month: c_int,
        year: c_int,
        weekday: c_int,
        year_day: c_int,
        summer: c_int,
        offset: c_long,
        zone: *const c_char,
    }
    extern "C" {
        fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let mut local = Tm { second: 0, minute: 0, hour: 0, day: 0, month: 0, year: 0, weekday: 0, year_day: 0, summer: 0, offset: 0, zone: std::ptr::null() };
    // SAFETY: both live across the call; `time_t` is 64 bits on the systems the interpreter runs on.
    if unsafe { localtime_r(&seconds, &mut local) }.is_null() {
        return 0;
    }
    let days = days_from_civil(i64::from(local.year) + 1900, i64::from(local.month) + 1, i64::from(local.day));
    let at = days * 86400 + i64::from(local.hour) * 3600 + i64::from(local.minute) * 60 + i64::from(local.second);
    (at - seconds) as i32
}

/// The days from 1970-01-01 to a date of the Gregorian calendar, as `std/time.sg` counts them.
pub(super) fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * if month > 2 { month - 3 } else { month + 9 } + 2) / 5 + day - 1;
    era * 146097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719468
}

/// `System.executable(path)`: 1 for a file this program may run, 2 for a file that is there
/// and may not be run, 0 for no file (a folder is none). A link is followed.
pub(crate) fn executable(path: &str) -> i128 {
    use std::os::unix::ffi::OsStrExt;
    if path.contains('\0') {
        return 0;
    }
    let path = crate::names::os_of(path);
    match std::fs::metadata(&path) {
        Ok(info) if info.is_file() => {
            let Ok(name) = std::ffi::CString::new(path.as_bytes()) else { return 0 };
            // SAFETY: the name is a text ended by a zero byte; 1 is X_OK.
            match unsafe { access(name.as_ptr(), 1) } {
                0 => 1,
                _ => 2,
            }
        }
        _ => 0,
    }
}

extern "C" {
    fn access(path: *const std::ffi::c_char, mode: std::ffi::c_int) -> std::ffi::c_int;
    fn kill(pid: std::ffi::c_int, signal: std::ffi::c_int) -> std::ffi::c_int;
    fn waitid(idtype: std::ffi::c_int, id: std::ffi::c_uint, info: *mut u8, options: std::ffi::c_int) -> std::ffi::c_int;
    fn fcntl(fd: std::ffi::c_int, cmd: std::ffi::c_int, ...) -> std::ffi::c_int;
    fn sysconf(name: std::ffi::c_int) -> std::ffi::c_long;
    #[cfg(target_os = "linux")]
    fn syscall(number: std::ffi::c_long, ...) -> std::ffi::c_long;
    #[cfg(target_os = "macos")]
    fn proc_pidinfo(pid: std::ffi::c_int, flavor: std::ffi::c_int, arg: u64, buffer: *mut u8, size: std::ffi::c_int) -> std::ffi::c_int;
    #[cfg(target_os = "macos")]
    fn getpid() -> std::ffi::c_int;
    fn killpg(group: std::ffi::c_int, signal: std::ffi::c_int) -> std::ffi::c_int;
    fn waitpid(pid: std::ffi::c_int, status: *mut std::ffi::c_int, options: std::ffi::c_int) -> std::ffi::c_int;
    fn setsid() -> std::ffi::c_int;
    fn getpgrp() -> std::ffi::c_int;
    fn tcsetpgrp(fd: std::ffi::c_int, group: std::ffi::c_int) -> std::ffi::c_int;
    fn sigemptyset(set: *mut u8) -> std::ffi::c_int;
    fn sigaddset(set: *mut u8, signal: std::ffi::c_int) -> std::ffi::c_int;
    fn pthread_sigmask(how: std::ffi::c_int, set: *const u8, old: *mut u8) -> std::ffi::c_int;
    #[link_name = "signal"]
    fn set_handler(number: std::ffi::c_int, handler: usize) -> usize;
}

/// `SIG_BLOCK` and `SIG_SETMASK`, which differ.
const SIG_BLOCK: std::ffi::c_int = if cfg!(target_os = "linux") { 0 } else { 1 };
const SIG_SETMASK: std::ffi::c_int = if cfg!(target_os = "linux") { 2 } else { 3 };
/// `SIGTTOU`, the same on both; `SIGTSTP` and `SIGTTIN`.
const SIGTTOU: std::ffi::c_int = 22;
const SIGTSTP: std::ffi::c_int = if cfg!(target_os = "linux") { 20 } else { 18 };
const SIGTTIN: std::ffi::c_int = 21;
/// ENOTTY: no terminal where one was asked for (`IoError.NotATerminal`, 2033).
const ENOTTY: i32 = 25;

/// `tcsetpgrp` on `fd` while `SIGTTOU` is held off on this thread, so that a program not in front
/// itself is not paused by asking; the errno of the call, or 0. Safe between `fork` and `exec`:
/// it allocates nothing (a `sigset_t` is at most 128 bytes).
fn front_on(fd: std::ffi::c_int, group: std::ffi::c_int) -> i32 {
    let mut held = [0u8; 128];
    let mut before = [0u8; 128];
    // SAFETY: both sets have room for a `sigset_t`; the mask is put back as it was.
    unsafe {
        sigemptyset(held.as_mut_ptr());
        sigaddset(held.as_mut_ptr(), SIGTTOU);
        pthread_sigmask(SIG_BLOCK, held.as_ptr(), before.as_mut_ptr());
        let done = tcsetpgrp(fd, group);
        let code = if done == 0 { 0 } else { *errno_place() };
        pthread_sigmask(SIG_SETMASK, before.as_ptr(), std::ptr::null_mut());
        code
    }
}

fn errno_place() -> *mut std::ffi::c_int {
    extern "C" {
        #[cfg(target_os = "linux")]
        fn __errno_location() -> *mut std::ffi::c_int;
        #[cfg(not(target_os = "linux"))]
        fn __error() -> *mut std::ffi::c_int;
    }
    // SAFETY: both give the place of this thread's `errno`.
    #[cfg(target_os = "linux")]
    return unsafe { __errno_location() };
    #[cfg(not(target_os = "linux"))]
    return unsafe { __error() };
}

/// The terminal of this program, `/dev/tty`, opened close-on-exec; none is ENOTTY.
fn open_tty() -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    const O_NOCTTY: i32 = if cfg!(target_os = "linux") { 0o400 } else { 0x20000 };
    std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open("/dev/tty").map_err(|_| std::io::Error::from_raw_os_error(ENOTTY))
}

/// The group, the session and the terminal of a program about to start, as `ways[5]` to
/// `ways[7]` say (see `SystemCall::Start`): a new group of its own (-1) or the group of that
/// number (2023, 2037), a session of its own (2024), and its group put in front at the terminal of
/// this program before the program runs (2034), with the three signals of a terminal at their
/// default so that Ctrl-Z pauses it. The terminal is opened here, so that none is the error of the
/// start; it is kept open until the program has started.
pub(crate) fn grouped(command: &mut std::process::Command, ways: &[i128]) -> std::io::Result<Option<std::fs::File>> {
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    let way = |at: usize| ways.get(at).copied().unwrap_or(0);
    if way(6) != 0 {
        // SAFETY: `setsid` is safe between `fork` and `exec`, and nothing is allocated.
        unsafe {
            command.pre_exec(|| match setsid() {
                -1 => Err(std::io::Error::last_os_error()),
                _ => Ok(()),
            });
        }
    } else if way(5) != 0 {
        command.process_group(if way(5) < 0 { 0 } else { way(5) as i32 });
    }
    if way(7) == 0 {
        return Ok(None);
    }
    let tty = open_tty()?;
    let fd = tty.as_raw_fd();
    // SAFETY: between `fork` and `exec` the closure calls only `getpgrp`, the calls of the mask,
    // `tcsetpgrp` and `signal`, and allocates nothing.
    unsafe {
        command.pre_exec(move || {
            match front_on(fd, getpgrp()) {
                0 => {}
                code => return Err(std::io::Error::from_raw_os_error(code)),
            }
            for number in [SIGTSTP, SIGTTIN, SIGTTOU] {
                set_handler(number, 0);
            }
            Ok(())
        });
    }
    Ok(Some(tty))
}

/// `System.terminalFront`: the group (this program's own for 0) is put in front at the terminal.
pub(crate) fn terminal_front(group: i64) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let tty = open_tty()?;
    // SAFETY: `getpgrp` only asks.
    let group = if group > 0 { group as std::ffi::c_int } else { unsafe { getpgrp() } };
    // No program of the group is in the session of the terminal, or left at all: EPERM on Linux,
    // EINVAL on macOS, ESRCH as well.
    const EPERM: i32 = 1;
    const ESRCH: i32 = 3;
    const EINVAL: i32 = 22;
    match front_on(tty.as_raw_fd(), group) {
        0 => Ok(()),
        EPERM | ESRCH | EINVAL => Err(std::io::Error::from_raw_os_error(2)),
        code => Err(std::io::Error::from_raw_os_error(code)),
    }
}

/// The program tied to this one, 0 when there is none: the signal that ends `sg` ends it first.
static TIED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The signals that end `sg` and can be caught: `SIGHUP`, `SIGINT` and `SIGTERM`.
const ENDING: [std::ffi::c_int; 3] = [1, 2, 15];
const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;

extern "C" {
    #[link_name = "signal"]
    fn signal_does(number: std::ffi::c_int, handler: usize) -> usize;
    fn geteuid() -> u32;
}

/// Ends the tied program, then this one by the same signal, as it ends with no handler.
extern "C" fn end_tied_and_self(number: std::ffi::c_int) {
    let pid = TIED.load(std::sync::atomic::Ordering::SeqCst);
    // SAFETY: `kill`, `signal` and `raise` may be called in a handler. The number is that of a
    // program this one started and has not waited for, so it names no other.
    unsafe {
        if pid > 0 {
            kill(pid, 9);
        }
        signal_does(number, SIG_DFL);
        raise_signal(number);
    }
}

/// A program `sg` started and waits for (git, as it fetches a package; choice 2648), which does
/// not go on when `sg` is ended by a signal: while it is tied, the signals that end `sg` end it
/// first. It stays in the group of `sg`, so what it starts can still ask at the terminal, and
/// Ctrl-C there reaches them all as it did; what it started ends once it is gone, their pipes
/// to it closed. One program is tied at a time.
pub(crate) struct Tied {
    before: [usize; 3],
}

impl Tied {
    pub(crate) fn of(child: &std::process::Child) -> Tied {
        TIED.store(child.id() as std::ffi::c_int, std::sync::atomic::Ordering::SeqCst);
        let mut before = [SIG_IGN; 3];
        for (at, number) in ENDING.into_iter().enumerate() {
            // SAFETY: the handler makes only calls a handler may make.
            before[at] = unsafe { signal_does(number, end_tied_and_self as extern "C" fn(std::ffi::c_int) as usize) };
            // A signal the user has `sg` ignore (`nohup`) stays ignored.
            if before[at] == SIG_IGN {
                // SAFETY: what the signal did before.
                unsafe { signal_does(number, SIG_IGN) };
            }
        }
        Tied { before }
    }

    /// Ends the program, which has not been waited for.
    pub(crate) fn end(&self, child: &mut std::process::Child) {
        let _ = child.kill();
    }

    /// The program was waited for: its number is no longer its own.
    pub(crate) fn over(&self) {
        TIED.store(0, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Drop for Tied {
    fn drop(&mut self) {
        self.over();
        for (at, number) in ENDING.into_iter().enumerate() {
            // `SIG_ERR` is what a refused handler gives: nothing was changed then.
            if self.before[at] != SIG_IGN && self.before[at] != usize::MAX {
                // SAFETY: what the signal did before.
                unsafe { signal_does(number, self.before[at]) };
            }
        }
    }
}

/// Why packages are not taken from the folder `folder` (choice 2648): it belongs to another
/// user, or others can write in it, so what it holds may be theirs. None for a folder of this
/// user's alone to write, of the system's (root's), or one that is not there.
pub(crate) fn not_own(folder: &std::path::Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let found = std::fs::metadata(folder).ok()?;
    // SAFETY: gives the number of the user, and changes nothing.
    let me = unsafe { geteuid() };
    if found.uid() != me && found.uid() != 0 {
        return Some("belongs to another user".to_string());
    }
    match found.mode() & 0o022 {
        0 => None,
        _ => Some(format!("can be written by other users (its mode is {:o})", found.mode() & 0o7777)),
    }
}

/// A folder made with every folder above it that is not there, for this user alone.
pub(crate) fn make_own(folder: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

// The calls of a terminal: a pseudo terminal made for a program (2043), its size (2048, 2051)
// and the raw mode of this program's own (2049).
extern "C" {
    fn posix_openpt(flags: std::ffi::c_int) -> std::ffi::c_int;
    fn grantpt(fd: std::ffi::c_int) -> std::ffi::c_int;
    fn unlockpt(fd: std::ffi::c_int) -> std::ffi::c_int;
    #[cfg(target_os = "linux")]
    fn ptsname_r(fd: std::ffi::c_int, name: *mut std::ffi::c_char, len: usize) -> std::ffi::c_int;
    fn ioctl(fd: std::ffi::c_int, request: std::ffi::c_ulong, ...) -> std::ffi::c_int;
    fn tcgetattr(fd: std::ffi::c_int, settings: *mut u8) -> std::ffi::c_int;
    fn tcsetattr(fd: std::ffi::c_int, when: std::ffi::c_int, settings: *const u8) -> std::ffi::c_int;
    fn cfmakeraw(settings: *mut u8);
    #[link_name = "raise"]
    fn raise_signal(number: std::ffi::c_int) -> std::ffi::c_int;
}

/// The requests of `ioctl` for a terminal, which differ between Linux and macOS.
#[cfg(target_os = "linux")]
mod tty {
    pub const TIOCSCTTY: std::ffi::c_ulong = 0x540E;
    pub const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
    pub const TIOCSWINSZ: std::ffi::c_ulong = 0x5414;
}
#[cfg(not(target_os = "linux"))]
mod tty {
    pub const TIOCSCTTY: std::ffi::c_ulong = 0x2000_7461;
    pub const TIOCGWINSZ: std::ffi::c_ulong = 0x4008_7468;
    pub const TIOCSWINSZ: std::ffi::c_ulong = 0x8008_7467;
    pub const TIOCPTYGNAME: std::ffi::c_ulong = 0x4080_7453;
}

/// `struct winsize`: rows, columns, and the size in pixels, which no one here sets.
#[repr(C)]
#[derive(Default)]
struct WindowSize {
    rows: u16,
    columns: u16,
    width: u16,
    height: u16,
}

/// A pseudo terminal of `rows` and `columns` for a program about to start (2043): the end kept
/// here and the end the program gets, both close-on-exec until a start moves the second onto a
/// stream, neither the terminal of this program.
pub(crate) fn open_terminal(rows: i128, columns: i128) -> std::io::Result<(std::fs::File, std::fs::File)> {
    use std::os::fd::FromRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    const O_RDWR: std::ffi::c_int = 2;
    const O_NOCTTY: std::ffi::c_int = if cfg!(target_os = "linux") { 0o400 } else { 0x20000 };
    const F_SETFD: std::ffi::c_int = 2;
    const FD_CLOEXEC: std::ffi::c_int = 1;
    // SAFETY: the calls take the descriptor `posix_openpt` gave, which `master` owns from here.
    let master = unsafe {
        // macOS under load has refused a new terminal with a code that is no code of the system
        // (-6): tried again, at most three times in all (2676). A code of the system is the error
        // at once.
        let mut tries = 1;
        let fd = loop {
            let fd = posix_openpt(O_RDWR | O_NOCTTY);
            if fd >= 0 || tries == 3 || std::io::Error::last_os_error().raw_os_error().is_some_and(|code| code > 0) {
                break fd;
            }
            tries += 1;
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let master = std::fs::File::from_raw_fd(fd);
        fcntl(fd, F_SETFD, FD_CLOEXEC);
        if grantpt(fd) != 0 || unlockpt(fd) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        master
    };
    let name = terminal_name(&master)?;
    let slave = std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(name)?;
    resize_on(std::os::fd::AsRawFd::as_raw_fd(&master), rows, columns)?;
    Ok((master, slave))
}

/// The reader of the terminal of the program `child` (2675), as the run time of compiled programs
/// makes it (`sg_pty_relay_start`): macOS throws away what is left unread in a terminal once no one
/// holds the end the program got, and a program that leads its session does not end before what
/// it wrote has been read. So `held`, a copy of that end, is kept, and a thread of its own reads
/// `from`, the end kept here, as soon as there is something, into a pipe whose other end is the
/// reader given back. It waits on both the terminal and the end of the program, in one kqueue;
/// once the program has ended, what is left is read and `held` let go of, and the terminal, then
/// the pipe, come to their end once no other program holds it. A reader let go of first has what
/// comes read and dropped. When the system refuses a pipe, a kqueue or a thread, it is `from`
/// itself, `held` let go of.
#[cfg(target_os = "macos")]
pub(crate) fn terminal_reader(from: std::fs::File, held: std::fs::File, child: u32) -> std::fs::File {
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::ffi::{c_int, c_void};
    #[repr(C)]
    struct KEvent {
        ident: usize,
        filter: i16,
        flags: u16,
        fflags: u32,
        data: isize,
        udata: *mut c_void,
    }
    const EVFILT_READ: i16 = -1;
    const EVFILT_PROC: i16 = -5;
    const EV_ADD: u16 = 0x0001;
    const EV_ONESHOT: u16 = 0x0010;
    const NOTE_EXIT: u32 = 0x8000_0000;
    #[repr(C)]
    struct TimeSpec {
        seconds: i64,
        nanoseconds: i64,
    }
    const F_SETFD: c_int = 2;
    const FD_CLOEXEC: c_int = 1;
    const F_SETNOSIGPIPE: c_int = 73;
    extern "C" {
        fn kqueue() -> c_int;
        fn kevent(kq: c_int, changes: *const KEvent, count: c_int, events: *mut KEvent, room: c_int, timeout: *const TimeSpec) -> c_int;
    }
    let event = |ident: usize, filter: i16, flags: u16, fflags: u32| KEvent { ident, filter, flags, fflags, data: 0, udata: std::ptr::null_mut() };
    let Ok((reader, writer)) = std::io::pipe() else { return from };
    // SAFETY: `kqueue` takes nothing; the descriptor it gives is owned from here.
    let kq = match unsafe { kqueue() } {
        fd if fd >= 0 => unsafe { OwnedFd::from_raw_fd(fd) },
        _ => return from,
    };
    // The thread reads a copy of its own, which the kqueue watches: a watch ends with the
    // descriptor it was made on.
    let Ok(source) = from.try_clone() else { return from };
    // SAFETY: the calls take descriptors owned here, and `kevent` reads one event of the size told.
    let ended = unsafe {
        fcntl(kq.as_raw_fd(), F_SETFD, FD_CLOEXEC);
        fcntl(writer.as_raw_fd(), F_SETNOSIGPIPE, 1);
        let readable = event(source.as_raw_fd() as usize, EVFILT_READ, EV_ADD, 0);
        if kevent(kq.as_raw_fd(), &readable, 1, std::ptr::null_mut(), 0, std::ptr::null()) != 0 {
            return from;
        }
        // A program that has ended already cannot be watched (ESRCH): it is taken as ended.
        let end = event(child as usize, EVFILT_PROC, EV_ADD | EV_ONESHOT, NOTE_EXIT);
        kevent(kq.as_raw_fd(), &end, 1, std::ptr::null_mut(), 0, std::ptr::null()) != 0
    };
    let relay = move || {
        let (mut from, mut held, mut out, mut ended) = (source, Some(held), Some(writer), ended);
        let mut block = [0u8; 16384];
        let forward = |out: &mut Option<std::io::PipeWriter>, bytes: &[u8]| {
            if out.as_mut().is_some_and(|pipe| pipe.write_all(bytes).is_err()) {
                *out = None;
            }
        };
        // Once the program has ended, what is left is read without waiting, and when nothing is,
        // `held` is let go of. The kqueue says what is left: `FIONREAD` on this end says 0.
        let now = TimeSpec { seconds: 0, nanoseconds: 0 };
        loop {
            let leaving = ended && held.is_some();
            let mut seen = event(0, 0, 0, 0);
            let wait: *const TimeSpec = if leaving { &now } else { std::ptr::null() };
            // SAFETY: `seen` has room for the one event asked for.
            let n = unsafe { kevent(kq.as_raw_fd(), std::ptr::null(), 0, &mut seen, 1, wait) };
            if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            if n < 0 {
                break;
            }
            if n == 0 {
                if leaving {
                    held = None;
                }
                continue;
            }
            if seen.filter == EVFILT_PROC {
                ended = true;
                continue;
            }
            match from.read(&mut block) {
                Ok(got) if got > 0 => forward(&mut out, &block[..got]),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                // The end, or EIO: no program holds the end it got any more.
                _ => break,
            }
        }
        drop(held);
    };
    match std::thread::Builder::new().name("terminal".into()).stack_size(256 * 1024).spawn(relay) {
        Ok(_) => std::fs::File::from(OwnedFd::from(reader)),
        Err(_) => from,
    }
}

/// The path of the end a program gets of the pseudo terminal whose end here is `master`.
fn terminal_name(master: &std::fs::File) -> std::io::Result<std::path::PathBuf> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    let mut name = [0 as std::ffi::c_char; 128];
    #[cfg(target_os = "linux")]
    // SAFETY: the buffer holds 128 bytes, as told.
    let code = unsafe { ptsname_r(master.as_raw_fd(), name.as_mut_ptr(), name.len()) };
    #[cfg(not(target_os = "linux"))]
    // SAFETY: `TIOCPTYGNAME` writes at most 128 bytes, ending in a zero.
    let code = unsafe { ioctl(master.as_raw_fd(), tty::TIOCPTYGNAME, name.as_mut_ptr()) };
    if code != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the name ends in a zero byte within the buffer.
    let text = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) };
    Ok(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(text.to_bytes())))
}


/// The terminal on `fd` gets the size, which reaches the program at it as `SIGWINCH`.
fn resize_on(fd: std::ffi::c_int, rows: i128, columns: i128) -> std::io::Result<()> {
    let size = WindowSize { rows: rows as u16, columns: columns as u16, ..WindowSize::default() };
    // SAFETY: `TIOCSWINSZ` reads a `struct winsize`.
    match unsafe { ioctl(fd, tty::TIOCSWINSZ, &size as *const WindowSize) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// A program about to start at the pseudo terminal whose end it gets is on its stream `at`: in
/// the session of its own it makes, that terminal becomes its controlling one (`TIOCSCTTY`),
/// after the streams were moved into place.
pub(crate) fn controlled(command: &mut std::process::Command, at: std::ffi::c_int) {
    use std::os::unix::process::CommandExt;
    // SAFETY: between `fork` and `exec` the closure calls only `ioctl`, and allocates nothing.
    unsafe {
        command.pre_exec(move || match ioctl(at, tty::TIOCSCTTY, 0 as std::ffi::c_int) {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        });
    }
}

/// `System.resizeTerminal`: the end kept here is a descriptor.
pub(crate) fn resize_terminal(terminal: i64, rows: i64, columns: i64) -> std::io::Result<()> {
    resize_on(terminal as std::ffi::c_int, i128::from(rows), i128::from(columns))
}

/// `System.closeTerminal`: the end kept to resize it is closed.
pub(crate) fn close_terminal(terminal: i64) {
    if terminal >= 0 {
        // SAFETY: the end was made by `System.start`, and this closes it once.
        drop(unsafe { file_of_fd(terminal as RawFd) });
    }
}

/// `System.terminalSize`: of the output of this program; ENOTTY when it is no terminal.
pub(crate) fn terminal_size() -> std::io::Result<(i64, i64)> {
    let mut size = WindowSize::default();
    // SAFETY: `TIOCGWINSZ` writes a `struct winsize`.
    if unsafe { ioctl(1, tty::TIOCGWINSZ, &mut size as *mut WindowSize) } != 0 {
        return Err(std::io::Error::from_raw_os_error(ENOTTY));
    }
    Ok((i64::from(size.rows), i64::from(size.columns)))
}

/// The settings of the terminal before the first raw mode (`struct termios`, at most 72 bytes),
/// which the end of the run, and a signal that ends it, put back (2050); `RAW_SAVED` once kept.
static mut FIRST_MODE: [u8; 128] = [0; 128];
static RAW_SAVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The signals that end a program, which put the terminal back first while it is raw and they
/// have no listener: `SIGHUP`, `SIGINT`, `SIGQUIT` and `SIGTERM`.
const ENDING_SIGNALS: [std::ffi::c_int; 4] = [1, 2, 3, 15];

/// The handler of an ending signal while the terminal is raw: the settings go back, then the
/// signal does what it does by default. `tcsetattr`, `signal` and `raise` are safe in a handler.
extern "C" fn put_back_and_end(number: std::ffi::c_int) {
    terminal_back();
    // SAFETY: the default of the signal, then the signal again, which ends the program.
    unsafe {
        set_handler(number, 0);
        raise_signal(number);
    }
}

/// `System.terminalRaw`: the terminal of the input of this program made raw (`cfmakeraw`), its
/// settings before into `saved`; ENOTTY when the input is no terminal. The first one also keeps
/// them for the end of the run, and the ending signals that do nothing else put them back first.
pub(crate) fn terminal_raw(saved: &mut [u8; 128]) -> std::io::Result<()> {
    const TCSANOW: std::ffi::c_int = 0;
    let mut settings = [0u8; 128];
    // SAFETY: the buffers have room for a `struct termios`.
    unsafe {
        if tcgetattr(0, settings.as_mut_ptr()) != 0 {
            return Err(std::io::Error::from_raw_os_error(ENOTTY));
        }
        saved.copy_from_slice(&settings);
        if !RAW_SAVED.load(std::sync::atomic::Ordering::Acquire) {
            *std::ptr::addr_of_mut!(FIRST_MODE) = settings;
            RAW_SAVED.store(true, std::sync::atomic::Ordering::Release);
            for number in ENDING_SIGNALS {
                // Only where the signal would end the program as it is.
                let before = set_handler(number, put_back_and_end as extern "C" fn(std::ffi::c_int) as usize);
                if before != 0 {
                    set_handler(number, before);
                }
            }
        }
        cfmakeraw(settings.as_mut_ptr());
        if tcsetattr(0, TCSANOW, settings.as_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// `System.terminalRestore`: the settings `terminal_raw` saved, put back.
pub(crate) fn terminal_restore(saved: &[u8; 128]) -> std::io::Result<()> {
    const TCSANOW: std::ffi::c_int = 0;
    // SAFETY: the buffer holds a `struct termios` `tcgetattr` wrote.
    match unsafe { tcsetattr(0, TCSANOW, saved.as_ptr()) } {
        0 => Ok(()),
        _ => Err(std::io::Error::from_raw_os_error(ENOTTY)),
    }
}

/// The terminal as it was before the first raw mode, put back at the end of the run (2050).
pub(crate) fn terminal_back() {
    const TCSANOW: std::ffi::c_int = 0;
    if RAW_SAVED.load(std::sync::atomic::Ordering::Acquire) {
        // SAFETY: written once, before `RAW_SAVED` was set.
        unsafe { tcsetattr(0, TCSANOW, std::ptr::addr_of!(FIRST_MODE).cast()) };
    }
}

/// `System.signalGroup`: `killpg` to the group; one with no program left takes it as done.
pub(crate) fn signal_group(_pid: i64, group: i64, signal: i64) {
    if let Ok(group) = std::ffi::c_int::try_from(group) {
        if group > 0 {
            // SAFETY: sends a signal to the programs of one group.
            unsafe { killpg(group, signal as std::ffi::c_int) };
        }
    }
}

/// `System.waitChange` (2036): the next change of program `pid`, as `waitpid` with `WUNTRACED`
/// and `WCONTINUED` gives it, waited for when `block`: 0 and the code or 1 and the signal when it
/// ended and was taken away, 2 and the signal that paused it, 3 when it went on; `None` when
/// nothing changed.
pub(crate) fn wait_change(pid: i64, block: bool) -> std::io::Result<Option<(i64, i64)>> {
    const WNOHANG: std::ffi::c_int = 1;
    const WUNTRACED: std::ffi::c_int = 2;
    const WCONTINUED: std::ffi::c_int = if cfg!(target_os = "linux") { 8 } else { 0x10 };
    let options = WUNTRACED | WCONTINUED | if block { 0 } else { WNOHANG };
    let mut status: std::ffi::c_int = 0;
    loop {
        // SAFETY: `status` lives across the call.
        let got = unsafe { waitpid(pid as std::ffi::c_int, &mut status, options) };
        if got > 0 {
            break;
        }
        if got == 0 {
            return Ok(None);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    let low = status & 0x7f;
    let high = i64::from((status >> 8) & 0xff);
    // Went on: 0xffff on Linux; on macOS stopped (0x7f) with signal 0x13.
    let continued = if cfg!(target_os = "linux") { status == 0xffff } else { low == 0x7f && high == 0x13 };
    Ok(Some(match () {
        () if continued => (3, 0),
        () if low == 0x7f => (2, high),
        () if low == 0 => (0, high),
        () => (1, i64::from(low)),
    }))
}

/// The highest descriptor the process may have, plus one: `sysconf(_SC_OPEN_MAX)`, at most a
/// million.
fn open_max() -> std::ffi::c_int {
    const SC_OPEN_MAX: std::ffi::c_int = if cfg!(target_os = "linux") { 4 } else { 5 };
    // SAFETY: `sysconf` only reads a limit.
    let max = unsafe { sysconf(SC_OPEN_MAX) };
    std::ffi::c_int::try_from(max.clamp(256, 1 << 20)).unwrap_or(1 << 20)
}

/// Room for the list of the descriptors this process has open, which a child on macOS asks the
/// system for (`cloexec_from_3`): made in the parent, since the child may not allocate. As long
/// as the table of descriptors, and some more for those opened before the program is started.
/// Empty where the child needs no list, or when the system does not say how long.
fn room_for_open() -> Vec<u8> {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: with no buffer `proc_pidinfo` only tells how many bytes the list may take.
        let bytes = unsafe { proc_pidinfo(getpid(), PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
        match usize::try_from(bytes) {
            Ok(bytes) if bytes > 0 => vec![0; bytes + 1024 * FDINFO_BYTES],
            _ => Vec::new(),
        }
    }
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

/// `PROC_PIDLISTFDS` of `proc_pidinfo`, and the length of one `struct proc_fdinfo` of its answer:
/// the descriptor's number in 32 bits, then its kind in 32 bits.
#[cfg(target_os = "macos")]
const PROC_PIDLISTFDS: std::ffi::c_int = 1;
#[cfg(target_os = "macos")]
const FDINFO_BYTES: usize = 8;

/// Marks every descriptor from 3 up close-on-exec, in the child between `fork` and `exec`: one
/// call of `close_range` on Linux 5.11 and later; on macOS the child asks the system which are
/// open, into `room`, and marks those (the limit of open files may be a million, and a call for
/// each number took a tenth of a second for each program started); otherwise, and when the list
/// may have been cut short, one `fcntl` for each number below `last`.
fn cloexec_from_3(last: std::ffi::c_int, room: &mut [u8]) {
    const F_SETFD: std::ffi::c_int = 2;
    const FD_CLOEXEC: std::ffi::c_int = 1;
    #[cfg(target_os = "linux")]
    {
        const CLOSE_RANGE: std::ffi::c_long = 436;
        const CLOSE_RANGE_CLOEXEC: std::ffi::c_uint = 4;
        // SAFETY: `close_range(3, ~0, CLOSE_RANGE_CLOEXEC)` only changes flags of descriptors.
        if unsafe { syscall(CLOSE_RANGE, 3 as std::ffi::c_uint, std::ffi::c_uint::MAX, CLOSE_RANGE_CLOEXEC) } == 0 {
            return;
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(size) = std::ffi::c_int::try_from(room.len()) {
        // SAFETY: the system writes at most `size` bytes into `room`, which is that long.
        let bytes = unsafe { proc_pidinfo(getpid(), PROC_PIDLISTFDS, 0, room.as_mut_ptr(), size) };
        // A list that fills the room may have been cut short: every number is marked then.
        if bytes > 0 && bytes < size {
            for seen in room[..bytes as usize].as_chunks::<FDINFO_BYTES>().0 {
                let fd = std::ffi::c_int::from_ne_bytes([seen[0], seen[1], seen[2], seen[3]]);
                if fd > 2 {
                    // SAFETY: setting the flag of a descriptor only changes that flag.
                    unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC) };
                }
            }
            return;
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = room;
    for fd in 3..last {
        // SAFETY: setting the flag of a descriptor that is not open fails and does nothing.
        unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC) };
    }
}

/// The command of `System.run` and `System.start`: the program at the path, the words, the
/// folder and the environment; where its streams go is set by the caller.
/// Only the input, the output and the standard error reach the program: a descriptor the process
/// was handed open (a test runner's pipe) is marked close-on-exec in the child, before the
/// program runs. Marked, not closed, so that Rust's own pipe, which tells the parent why the
/// start failed, still works.
pub(crate) fn command_of(values: &[Value]) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    let text = |at: usize| match &values[at] {
        Value::Str(text) => text.to_string(),
        _ => unreachable!("the checker makes it text"),
    };
    let items = |at: usize| match &values[at] {
        Value::List(items) => items.cells().iter().map(|item| item.borrow().clone()).collect::<Vec<Value>>(),
        _ => unreachable!("the checker makes it a list"),
    };
    let texts = |at: usize| {
        items(at)
            .into_iter()
            .map(|item| match item {
                Value::Str(text) => text.to_string(),
                _ => unreachable!("the checker makes it a list of texts"),
            })
            .collect::<Vec<String>>()
    };
    // The names as the system writes them (choice 1950).
    let os = crate::names::os_of;
    let words = texts(1);
    let mut command = std::process::Command::new(os(&text(0)));
    command.arg0(os(&words[0])).args(words[1..].iter().map(|word| os(word)));
    let folder = text(2);
    if !folder.is_empty() {
        command.current_dir(os(&folder));
    }
    if matches!(values[3], Value::Bool(true)) {
        command.env_clear();
    }
    let kept = items(6);
    for ((name, value), kept) in texts(4).iter().zip(texts(5)).zip(kept) {
        match kept {
            Value::Bool(true) => command.env(os(name), os(&value)),
            _ => command.env_remove(os(name)),
        };
    }
    let last = open_max();
    let mut room = room_for_open();
    // SAFETY: between `fork` and `exec` the closure only calls `fcntl` and the system call of
    // `close_range` or of `proc_pidinfo`, which are safe there, and allocates nothing: the room
    // for the list is made here.
    unsafe {
        command.pre_exec(move || {
            cloexec_from_3(last, &mut room);
            Ok(())
        });
    }
    command
}

/// Waits until program `pid` has ended, without taking it away (`waitid` with `WNOWAIT`): its
/// number names no other program until it is waited for.
pub(crate) fn wait_unreaped(pid: i64) {
    const P_PID: std::ffi::c_int = 1;
    const WEXITED: std::ffi::c_int = 4;
    const WNOWAIT: std::ffi::c_int = if cfg!(target_os = "linux") { 0x0100_0000 } else { 0x20 };
    const EINTR: i32 = 4;
    let mut info = [0u8; 256];
    loop {
        // SAFETY: `info` has room for a `siginfo_t` on both systems (128 and 104 bytes).
        let done = unsafe { waitid(P_PID, pid as std::ffi::c_uint, info.as_mut_ptr(), WEXITED | WNOWAIT) };
        if done == 0 || std::io::Error::last_os_error().raw_os_error() != Some(EINTR) {
            return;
        }
    }
}

/// How a program ended, as `System.run` and `System.wait` give it: 0 and the code, or 1 and the
/// signal that stopped it.
/// Why a program did not start, as the system said it.
pub(crate) fn not_started(error: std::io::Error, _folder: &Value) -> std::io::Error {
    error
}

pub(crate) fn ended_as(status: std::process::ExitStatus) -> (i64, i64) {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(code), _) => (0, i64::from(code)),
        (None, Some(signal)) => (1, i64::from(signal)),
        (None, None) => (0, 0),
    }
}

/// The C string of a path that holds no zero byte: the bytes it stands for (choice 1950).
fn c_path(path: &str) -> std::ffi::CString {
    std::ffi::CString::new(crate::names::bytes_of(path).into_owned()).expect("a path without a zero byte")
}

/// `unlink`; a folder is `IsDirectory` on every system (macOS says `EPERM`).
pub(crate) fn remove_file(path: &str) -> std::io::Result<()> {
    let path = crate::names::os_of(path);
    std::fs::remove_file(&path).map_err(|error| match std::fs::symlink_metadata(path) {
        Ok(info) if info.is_dir() => std::io::Error::from_raw_os_error(IS_DIR),
        _ => error,
    })
}

/// A rename that fails with `EEXIST` when the target is there, in one step of the system.
/// A file onto itself (or onto another name of it) is no move, and some systems would say it was
/// done: it is `EEXIST` too.
pub(crate) fn rename_new(from: &str, to: &str) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if let (Ok(a), Ok(b)) = (std::fs::symlink_metadata(crate::names::os_of(from)), std::fs::symlink_metadata(crate::names::os_of(to))) {
        if a.dev() == b.dev() && a.ino() == b.ino() {
            return Err(std::io::Error::from_raw_os_error(EXISTS));
        }
    }
    let (from, to) = (c_path(from), c_path(to));
    #[cfg(target_os = "macos")]
    let failed = {
        extern "C" {
            fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: std::ffi::c_uint) -> std::ffi::c_int;
        }
        // RENAME_EXCL
        unsafe { renamex_np(from.as_ptr(), to.as_ptr(), 4) != 0 }
    };
    #[cfg(not(target_os = "macos"))]
    let failed = {
        extern "C" {
            fn renameat2(from_dir: std::ffi::c_int, from: *const std::ffi::c_char, to_dir: std::ffi::c_int, to: *const std::ffi::c_char, flags: std::ffi::c_uint) -> std::ffi::c_int;
        }
        // AT_FDCWD, RENAME_NOREPLACE
        unsafe { renameat2(-100, from.as_ptr(), -100, to.as_ptr(), 1) != 0 }
    };
    match failed {
        true => Err(std::io::Error::last_os_error()),
        false => Ok(()),
    }
}

/// What the file holds into a new file, which gets its permissions (without the bits of
/// `setuid`, `setgid` and `sticky`). A target that is there is `EEXIST`; a target that could not
/// be written whole is removed.
pub(crate) fn copy_new(from: &str, to: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let (from, to) = (crate::names::os_of(from), crate::names::os_of(to));
    let mut source = std::fs::File::open(&from)?;
    let info = source.metadata()?;
    if info.is_dir() {
        return Err(std::io::Error::from_raw_os_error(IS_DIR));
    }
    let mut target = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&to)?;
    let written = std::io::copy(&mut source, &mut target)
        .and_then(|_| target.set_permissions(std::fs::Permissions::from_mode(info.permissions().mode() & 0o777)));
    if written.is_err() {
        drop(target);
        let _ = std::fs::remove_file(&to);
    }
    written
}

/// `writer.syncData()` (`data`) and `writer.sync()`: Rust's `sync_data` and `sync_all`, which
/// are what compiled code calls: `fdatasync` and `fsync` on Linux, `F_FULLFSYNC` for both on
/// macOS, `FlushFileBuffers` for both on Windows.
pub(crate) fn sync_file(file: &std::fs::File, data: bool) -> std::io::Result<()> {
    match data {
        true => file.sync_data(),
        false => file.sync_all(),
    }
}

/// `File.openRegular(path)` (1873): a regular file opened to read; a folder is `IS_DIR`, and
/// anything else (a pipe, a device, a socket) `None`, looked at before it is opened, so a pipe is
/// never opened and no writer waiting on it is let go. Opened without waiting (`O_NONBLOCK`,
/// which a regular file does not heed) and looked at again, for a path changed in between, as
/// compiled code does.
pub(crate) fn open_regular(path: &str) -> std::io::Result<Option<std::fs::File>> {
    open_regular_path(std::path::Path::new(&crate::names::os_of(path)))
}

/// The same for a path of the system: how `sg` reads the files of a project (choice 2606).
pub(crate) fn open_regular_path(path: &std::path::Path) -> std::io::Result<Option<std::fs::File>> {
    use std::os::unix::fs::OpenOptionsExt;
    const NONBLOCK: i32 = if cfg!(target_os = "linux") { 0o4000 } else { 0x4 };
    const NO_TERMINAL: i32 = if cfg!(target_os = "linux") { 0o400 } else { 0x20000 };
    let regular = |info: std::fs::Metadata| match info.is_dir() {
        true => Err(std::io::Error::from_raw_os_error(IS_DIR)),
        false => Ok(info.is_file()),
    };
    if !regular(std::fs::metadata(path)?)? {
        return Ok(None);
    }
    let file = std::fs::OpenOptions::new().read(true).custom_flags(NONBLOCK | NO_TERMINAL).open(path)?;
    Ok(regular(file.metadata()?)?.then_some(file))
}

/// `writer.setLength(n)`: `ftruncate`, which a file opened to append may do too.
pub(crate) fn set_length(file: &std::fs::File, length: u64) -> std::io::Result<()> {
    file.set_len(length)
}

/// `Directory.sync(path)`: the folder opened and put on the disk as a file is (`fsync`, and
/// `F_FULLFSYNC` on macOS), so that a name made, renamed or removed in it stays. A path that is a
/// file is `NotDirectory`, as compiled code's `O_DIRECTORY` gives it.
pub(crate) fn sync_folder(path: &str) -> std::io::Result<()> {
    let folder = std::fs::File::open(crate::names::os_of(path))?;
    if !folder.metadata()?.is_dir() {
        return Err(std::io::Error::from_raw_os_error(NOT_DIR));
    }
    folder.sync_all()
}

/// A folder and all it holds, links not followed: a path that is a link, or a file, is `ENOTDIR`.
pub(crate) fn remove_all(path: &str) -> std::io::Result<()> {
    let path = crate::names::os_of(path);
    if !std::fs::symlink_metadata(&path)?.is_dir() {
        return Err(std::io::Error::from_raw_os_error(NOT_DIR));
    }
    std::fs::remove_dir_all(&path)
}

/// `mkdtemp`: a new folder that only the user can go into, its name made from the template; with
/// `file`, `mkstemp`: a new empty file only the user may read and write, closed again.
pub(crate) fn make_temp(template: &str, file: bool) -> std::io::Result<String> {
    extern "C" {
        fn mkdtemp(template: *mut std::ffi::c_char) -> *mut std::ffi::c_char;
        fn mkstemp(template: *mut std::ffi::c_char) -> std::ffi::c_int;
        fn close(fd: std::ffi::c_int) -> std::ffi::c_int;
    }
    let mut name = c_path(template).into_bytes_with_nul();
    if file {
        // SAFETY: the name ends with a zero, and the system writes only over its `XXXXXX`.
        let fd = unsafe { mkstemp(name.as_mut_ptr().cast()) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the descriptor was just opened and is closed once.
        unsafe { close(fd) };
    } else if unsafe { mkdtemp(name.as_mut_ptr().cast()) }.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    name.pop();
    Ok(crate::names::text_of(&name))
}

/// `File.openTemp()` (2076): a new file made from the template, opened to be read and written, and
/// its name taken away at once, so it is gone when its last descriptor is closed.
pub(crate) fn open_temp(template: &str) -> std::io::Result<std::fs::File> {
    use std::os::fd::FromRawFd;
    extern "C" {
        fn mkostemp(template: *mut std::ffi::c_char, flags: std::ffi::c_int) -> std::ffi::c_int;
        fn unlink(path: *const std::ffi::c_char) -> std::ffi::c_int;
    }
    const O_CLOEXEC: std::ffi::c_int = if cfg!(target_os = "linux") { 0o2000000 } else { 0x1000000 };
    let mut name = c_path(template).into_bytes_with_nul();
    // SAFETY: the name ends with a zero, and the system writes only over its `XXXXXX`.
    let fd = unsafe { mkostemp(name.as_mut_ptr().cast(), O_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the name is the one just made; the descriptor is nobody else's.
    unsafe {
        unlink(name.as_ptr().cast());
        Ok(std::fs::File::from_raw_fd(fd))
    }
}

/// `writer.openReader()` (2074): one more descriptor of the open file of the writer. The two
/// share where the file stands, so the reader reads at a place of its own (`read_at`).
pub(crate) fn reader_of(file: &std::fs::File) -> std::io::Result<std::fs::File> {
    file.try_clone()
}

/// A read at a place of the file, which leaves where the file stands alone (`pread`).
pub(crate) fn read_at(file: &std::fs::File, into: &mut [u8], at: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, into, at)
}

/// `File.createLink(target, path)`: `symlink`, the target written into the link as it is given
/// (choice 1973).
pub(crate) fn create_link(target: &str, path: &str) -> std::io::Result<()> {
    std::os::unix::fs::symlink(crate::names::os_of(target), crate::names::os_of(path))
}

/// `File.readLink(path)`: the bytes a link holds. A path that is no link is `InvalidInput`
/// (`EINVAL`, choice 1975).
pub(crate) fn read_link(path: &str) -> std::io::Result<Vec<u8>> {
    match std::fs::read_link(crate::names::os_of(path)) {
        Ok(target) => Ok(target.into_os_string().into_encoded_bytes()),
        Err(error) if error.raw_os_error() == Some(22) => Err(std::io::ErrorKind::InvalidInput.into()),
        Err(error) => Err(error),
    }
}

/// The bits of the mode of Unix a file has, `FileInfo.permissions` (choice 1978).
pub(crate) fn mode_of(info: &std::fs::Metadata) -> i128 {
    use std::os::unix::fs::PermissionsExt;
    i128::from(info.permissions().mode() & 0o7777)
}

/// The kind `File.linkInfo` gives what `symlink_metadata` said of a path: a link is `Link`.
pub(crate) fn link_kind(_path: &std::ffi::OsStr, info: &std::fs::Metadata) -> u8 {
    let kind = info.file_type();
    match () {
        _ if kind.is_file() => 0,
        _ if kind.is_dir() => 1,
        _ if kind.is_symlink() => 2,
        _ => 3,
    }
}

/// `File.setPermissions(path, mode)`: `chmod`, a link followed; the mode is from 0 to 0o7777.
pub(crate) fn set_permissions(path: &str, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(crate::names::os_of(path), std::fs::Permissions::from_mode(mode))
}

/// Whether the open file is a regular file, which alone has a lock (1979).
pub(crate) fn disk_file(file: &std::fs::File) -> bool {
    file.metadata().is_ok_and(|info| info.is_file())
}

/// The lock of a file (1979): `kind` 0 alone and 1 shared, waited for; 2 alone and 3 shared,
/// tried, `false` where another holds it; 4 let go. `flock`, through std, as compiled code
/// calls it; a second lock changes the kind.
pub(crate) fn lock_file(file: &std::fs::File, kind: u8) -> std::io::Result<bool> {
    let tried = |result: Result<(), std::fs::TryLockError>| match result {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    };
    match kind {
        0 => file.lock().map(|()| true),
        1 => file.lock_shared().map(|()| true),
        2 => tried(file.try_lock()),
        3 => tried(file.try_lock_shared()),
        _ => file.unlock().map(|()| true),
    }
}

/// Codes of the system the interpreter gives itself where the system gave none: no such file,
/// a file where one is to be made, a file where a folder was wanted, a folder where a file was.
pub(crate) const NOT_FOUND: i32 = 2;
pub(crate) const EXISTS: i32 = 17;
pub(crate) const NOT_DIR: i32 = 20;
pub(crate) const IS_DIR: i32 = 21;
/// EMSGSIZE: a datagram too long.
pub(crate) const MESSAGE_TOO_LONG: i32 = if cfg!(target_os = "linux") { 90 } else { 40 };

/// The variant of `IoError` for a code of the system, as compiled code tells them apart
/// (`sg_io_kind`): its number in the enum, and 5, `Other`, for a code with no variant of its own.
pub(crate) fn io_kind(code: i32) -> usize {
    const QUOTA: i32 = if cfg!(target_os = "linux") { 122 } else { 69 };
    // ECONNREFUSED; ECONNRESET, ECONNABORTED, EPIPE; EADDRINUSE, EADDRNOTAVAIL: their numbers differ.
    const REFUSED: i32 = if cfg!(target_os = "linux") { 111 } else { 61 };
    const RESET: [i32; 2] = if cfg!(target_os = "linux") { [104, 103] } else { [54, 53] };
    const IN_USE: i32 = if cfg!(target_os = "linux") { 98 } else { 48 };
    // EADDRNOTAVAIL: an address not of the machine, or no local port left.
    const NOT_AVAILABLE: i32 = if cfg!(target_os = "linux") { 99 } else { 49 };
    const NOT_EMPTY: i32 = if cfg!(target_os = "linux") { 39 } else { 66 };
    // ENOTCONN: the other side of a connection has broken it off.
    const NOT_CONNECTED: i32 = if cfg!(target_os = "linux") { 107 } else { 57 };
    match code {
        _ if code == REFUSED => 7,
        _ if RESET.contains(&code) || code == 32 || code == NOT_CONNECTED => 8,
        MESSAGE_TOO_LONG => 16,
        // ESPIPE: a pipe cannot seek.
        29 => 17,
        _ if code == IN_USE => 9,
        _ if code == NOT_AVAILABLE => 19,
        _ if code == NOT_EMPTY => 14,
        // ENOENT
        2 => 0,
        // EEXIST
        17 => 12,
        // ENOTDIR
        20 => 13,
        // EPERM, EACCES, EROFS
        1 | 13 | 30 => 1,
        // EISDIR
        21 => 2,
        // ENOSPC, EDQUOT
        28 => 3,
        _ if code == QUOTA => 3,
        ENOTTY => 21,
        // Codes of the runtime's own: a path that leads out of a root, what is not a regular
        // file, and what cannot be handed to the system.
        crate::root::OUTSIDE_ROOT => 22,
        crate::root::NOT_A_FILE => 20,
        crate::root::INVALID_INPUT => 15,
        _ => 5,
    }
}

/// `kill`: sends the signal to the program.
pub(crate) fn signal(pid: i64, signal: i64) {
    // SAFETY: `kill` only sends a signal.
    unsafe { kill(pid as std::ffi::c_int, signal as std::ffi::c_int) };
}

/// `Process.parentId()`: `getppid`.
pub(crate) fn parent_id() -> i64 {
    i64::from(std::os::unix::process::parent_id())
}

/// `Process.signalId`: `kill` to a program this one need not have started. No program of that
/// number (`ESRCH`) is `NotFound` (given as ENOENT); one that may not get it `PermissionDenied`.
pub(crate) fn signal_id(pid: i64, signal: i64) -> std::io::Result<()> {
    const ESRCH: i32 = 3;
    let Ok(pid) = std::ffi::c_int::try_from(pid) else { return Err(std::io::Error::from_raw_os_error(2)) };
    // SAFETY: `kill` only sends a signal; the number is above 0, so it names one program.
    match unsafe { kill(pid, signal as std::ffi::c_int) } {
        0 => Ok(()),
        _ => Err(match std::io::Error::last_os_error() {
            error if error.raw_os_error() == Some(ESRCH) => std::io::Error::from_raw_os_error(2),
            error => error,
        }),
    }
}

/// A new folder in the temporary folder that only this user can open.
pub(crate) fn private_dir() -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let base = std::env::temp_dir();
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
    for attempt in 0..100u32 {
        let dir = base.join(format!("sg-ffi-{}-{seed:x}-{attempt}", std::process::id()));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other("every name tried was taken"))
}

/// The descriptor of a pipe or a socket, and the file or the socket of one.
pub(crate) type RawFd = std::os::unix::io::RawFd;
pub(crate) fn fd_of<T: std::os::unix::io::IntoRawFd>(owned: T) -> RawFd {
    owned.into_raw_fd()
}
/// # Safety
/// `fd` is open and owned by nothing else.
pub(crate) unsafe fn file_of_fd(fd: RawFd) -> std::fs::File {
    std::os::unix::io::FromRawFd::from_raw_fd(fd)
}
/// # Safety
/// The number of a datagram socket the interpreter keeps, which it owns from here.
pub(crate) fn udp_fd(socket: std::net::UdpSocket) -> RawFd {
    fd_of(socket)
}

/// As `file_of_fd`.
pub(crate) unsafe fn udp_of_fd(fd: RawFd) -> std::net::UdpSocket {
    std::os::unix::io::FromRawFd::from_raw_fd(fd)
}

/// A socket of every v6 address that takes v4 too (`IPV6_V6ONLY` off, 1969), bound to `port`: a
/// listener (`stream`, with `SO_REUSEADDR`, as std binds one) or a datagram socket. Linux and macOS
/// take v4 there unless the machine is set otherwise, which this does not leave to it.
pub(crate) fn bind_every_v6(stream: bool, port: u16) -> std::io::Result<RawFd> {
    use std::ffi::{c_int, c_void};
    extern "C" {
        fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
        fn setsockopt(fd: c_int, level: c_int, name: c_int, value: *const c_void, len: u32) -> c_int;
        fn bind(fd: c_int, address: *const u8, len: u32) -> c_int;
        fn listen(fd: c_int, backlog: c_int) -> c_int;
        fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
        fn close(fd: c_int) -> c_int;
    }
    #[cfg(target_os = "linux")]
    const NAMES: (c_int, c_int, c_int, c_int) = (10, 1, 2, 26); // AF_INET6, SOL_SOCKET, SO_REUSEADDR, IPV6_V6ONLY
    #[cfg(not(target_os = "linux"))]
    const NAMES: (c_int, c_int, c_int, c_int) = (30, 0xffff, 4, 27);
    const IPPROTO_IPV6: c_int = 41;
    let (family, level, reuse, v6_only) = NAMES;
    // `struct sockaddr_in6`, 28 bytes, every address and the port; macOS writes its length first.
    let mut raw = [0u8; 28];
    if cfg!(target_os = "linux") {
        raw[0..2].copy_from_slice(&(family as u16).to_ne_bytes());
    } else {
        raw[0] = 28;
        raw[1] = family as u8;
    }
    raw[2..4].copy_from_slice(&port.to_be_bytes());
    // SAFETY: plain values; a socket or -1 comes back.
    let fd = unsafe { socket(family, if stream { 1 } else { 2 }, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let (one, zero): (c_int, c_int) = (1, 0);
    // SAFETY: the socket is open; each value is a whole `int` that lives across its call, and the
    // address is the 28 bytes of `raw`.
    let made = unsafe {
        fcntl(fd, 2, 1) == 0 // F_SETFD, FD_CLOEXEC: not handed to programs this one starts
            && (!stream || setsockopt(fd, level, reuse, (&one as *const c_int).cast(), 4) == 0)
            && setsockopt(fd, IPPROTO_IPV6, v6_only, (&zero as *const c_int).cast(), 4) == 0
            && bind(fd, raw.as_ptr(), 28) == 0
            && (!stream || listen(fd, 128) == 0)
    };
    if !made {
        let error = std::io::Error::last_os_error();
        // SAFETY: the socket was made here and nothing else holds it.
        unsafe { close(fd) };
        return Err(error);
    }
    Ok(fd)
}

/// `UnixStream.connect(path)`: a socket of the machine connected to the listener at `path`, which
/// does not block. A listener with no room left for one more refuses, on Linux too, where a socket
/// that blocks would wait for room (`EAGAIN` there is `ECONNREFUSED`, as macOS says it), and so does
/// a file that is not a socket.
pub(crate) fn unix_connect(path: &std::ffi::OsStr) -> std::io::Result<RawFd> {
    use std::ffi::{c_int, c_void};
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
        fn connect(fd: c_int, address: *const u8, len: u32) -> c_int;
        fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
        fn close(fd: c_int) -> c_int;
        fn getsockopt(fd: c_int, level: c_int, name: c_int, value: *mut c_void, len: *mut u32) -> c_int;
    }
    #[cfg(target_os = "linux")]
    const NAMES: (c_int, c_int, c_int, c_int, c_int) = (11, 115, 1, 4, 0o4000); // EAGAIN, EINPROGRESS, SOL_SOCKET, SO_ERROR, O_NONBLOCK
    #[cfg(not(target_os = "linux"))]
    const NAMES: (c_int, c_int, c_int, c_int, c_int) = (35, 36, 0xffff, 0x1007, 4);
    let (again, progress, level, so_error, nonblock) = NAMES;
    let refused = if cfg!(target_os = "linux") { 111 } else { 61 };
    // ENOTSOCK: a file that is not a socket has nobody listening at it, as Linux says.
    let not_socket = if cfg!(target_os = "linux") { 88 } else { 38 };
    // `struct sockaddr_un`: the family (macOS writes the length first) and the path, ended by a zero byte.
    let bytes = path.as_bytes();
    let mut raw = [0u8; 110];
    if cfg!(target_os = "linux") {
        raw[0..2].copy_from_slice(&1u16.to_ne_bytes());
    } else {
        raw[0] = (2 + bytes.len() + 1) as u8;
        raw[1] = 1;
    }
    raw[2..2 + bytes.len()].copy_from_slice(bytes);
    let len = (2 + bytes.len() + 1) as u32;
    // SAFETY: plain values; a socket or -1 comes back.
    let fd = unsafe { socket(1, 1, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let fail = |error: std::io::Error| {
        // SAFETY: the socket was made here and nothing else holds it.
        unsafe { close(fd) };
        Err(error)
    };
    // SAFETY: the socket is open; F_SETFD FD_CLOEXEC, then F_GETFL and F_SETFL with O_NONBLOCK.
    let set = unsafe { fcntl(fd, 2, 1) == 0 && fcntl(fd, 4, fcntl(fd, 3) | nonblock) == 0 };
    if !set {
        return fail(std::io::Error::last_os_error());
    }
    #[cfg(not(target_os = "linux"))]
    {
        let one: c_int = 1;
        extern "C" {
            fn setsockopt(fd: c_int, level: c_int, name: c_int, value: *const c_void, len: u32) -> c_int;
        }
        // SO_NOSIGPIPE: a send after the other side has gone is an error, not a signal.
        // SAFETY: `one` is a whole `int` that lives across the call.
        unsafe { setsockopt(fd, level, 0x1022, (&one as *const c_int).cast(), 4) };
    }
    loop {
        // SAFETY: `raw` holds an address of `len` bytes.
        if unsafe { connect(fd, raw.as_ptr(), len) } == 0 {
            return Ok(fd);
        }
        let error = std::io::Error::last_os_error();
        match error.raw_os_error() {
            Some(code) if code == again || code == not_socket => return fail(std::io::Error::from_raw_os_error(refused)),
            Some(code) if code == progress => break,
            _ if error.kind() == std::io::ErrorKind::Interrupted => {}
            _ => return fail(error),
        }
    }
    // A connect that goes on: done when the socket can be written to, with its error.
    while !crate::net::wait(&[(fd, true)], None).first().copied().unwrap_or(false) {}
    let (mut code, mut size): (c_int, u32) = (0, 4);
    // SAFETY: `code` is a whole `int` and `size` says so.
    if unsafe { getsockopt(fd, level, so_error, (&mut code as *mut c_int).cast(), &mut size) } != 0 {
        return fail(std::io::Error::last_os_error());
    }
    match code {
        0 => Ok(fd),
        code => fail(std::io::Error::from_raw_os_error(code)),
    }
}

/// `stream.setKeepAlive(idle)` (1967): the system asks an idle connection whether the other side is
/// still there after `ms` milliseconds, rounded up to whole seconds, and again as often; 0 turns it
/// off. How many unanswered asks end the connection is the system's.
pub(crate) fn keep_alive(stream: &std::net::TcpStream, ms: u32) -> std::io::Result<()> {
    use std::ffi::{c_int, c_void};
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn setsockopt(fd: c_int, level: c_int, name: c_int, value: *const c_void, len: u32) -> c_int;
    }
    #[cfg(target_os = "linux")]
    const OPTIONS: (c_int, c_int, c_int, c_int) = (1, 9, 4, 5); // SOL_SOCKET, SO_KEEPALIVE, TCP_KEEPIDLE, TCP_KEEPINTVL
    #[cfg(not(target_os = "linux"))]
    const OPTIONS: (c_int, c_int, c_int, c_int) = (0xffff, 8, 0x10, 0x101); // TCP_KEEPALIVE, TCP_KEEPINTVL of macOS
    const IPPROTO_TCP: c_int = 6;
    let (level, keep, idle, interval) = OPTIONS;
    let set = |level: c_int, name: c_int, value: c_int| {
        // SAFETY: the value is a `c_int` that lives across the call, and its length is given.
        match unsafe { setsockopt(stream.as_raw_fd(), level, name, (&value as *const c_int).cast(), 4) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        }
    };
    if ms > 0 {
        let seconds = c_int::try_from(ms.div_ceil(1000)).unwrap_or(c_int::MAX);
        set(IPPROTO_TCP, idle, seconds)?;
        set(IPPROTO_TCP, interval, seconds)?;
    }
    set(level, keep, c_int::from(ms > 0))
}

extern "C" {
    fn dlopen(path: *const std::ffi::c_char, flags: std::ffi::c_int) -> *mut std::ffi::c_void;
    fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    fn dlerror() -> *const std::ffi::c_char;
}

/// What `dlerror` says, as text.
fn dl_error() -> String {
    // SAFETY: `dlerror` gives a text that ends in a zero byte, or `null`.
    let text = unsafe { dlerror() };
    if text.is_null() {
        return "nothing".to_string();
    }
    // SAFETY: as above.
    unsafe { std::ffi::CStr::from_ptr(text) }.to_string_lossy().into_owned()
}

/// Opens the library of wrappers at `path`, every symbol found now (`RTLD_NOW`), so that a
/// missing one is an error here and not in the middle of the run. The libraries it needs are
/// found where it was linked to look (`rpath`), so `_folders` is not needed here.
pub(crate) fn open_library(path: &std::path::Path, _folders: &[std::path::PathBuf]) -> Result<*mut std::ffi::c_void, String> {
    /// The same value on Linux and macOS.
    const RTLD_NOW: std::ffi::c_int = 2;
    let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| "the path of the library holds a zero byte".to_string())?;
    // SAFETY: `path` ends in a zero byte; the library was built by the interpreter.
    let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };
    match handle.is_null() {
        true => Err(format!("`dlopen` says: {}", dl_error())),
        false => Ok(handle),
    }
}

/// The address of `name` in a library `open_library` opened.
pub(crate) fn library_symbol(handle: *mut std::ffi::c_void, name: &str) -> Result<*mut std::ffi::c_void, String> {
    let symbol = std::ffi::CString::new(name).expect("no zero byte");
    // SAFETY: `handle` is open and `symbol` ends in a zero byte.
    let found = unsafe { dlsym(handle, symbol.as_ptr()) };
    match found.is_null() {
        true => Err(format!("`dlsym` says: {}", dl_error())),
        false => Ok(found),
    }
}

/// The folder for files that do not have to stay, as the system gives it. Only Windows asks:
/// on Linux and macOS the language's own module reads `TMPDIR` itself.
/// A terminal of Linux or macOS takes the escape sequences of colours as they are (choice 1455).
pub(crate) fn colour_console() -> bool {
    true
}

pub(crate) fn temp_folder() -> String {
    crate::names::text_of_os(std::env::temp_dir().as_os_str())
}

/// The error of a call on the path, as Linux and macOS give it already (see `windows.rs`).
pub(crate) fn refine(_path: &str, error: std::io::Error) -> std::io::Error {
    error
}

/// Whether `fd` is an open socket of datagrams (`SO_TYPE` is `SOCK_DGRAM`), for `System.udpAdopt`.
pub(crate) fn is_datagram_socket(fd: RawFd) -> bool {
    use std::ffi::{c_int, c_void};
    extern "C" {
        fn getsockopt(fd: c_int, level: c_int, name: c_int, value: *mut c_void, len: *mut u32) -> c_int;
    }
    #[cfg(target_os = "linux")]
    const NAMES: (c_int, c_int) = (1, 3); // SOL_SOCKET, SO_TYPE
    #[cfg(not(target_os = "linux"))]
    const NAMES: (c_int, c_int) = (0xffff, 0x1008);
    const SOCK_DGRAM: c_int = 2;
    let (mut kind, mut len): (c_int, u32) = (0, 4);
    // SAFETY: `kind` is a whole `int` that lives across the call, and `len` says so.
    let got = unsafe { getsockopt(fd, NAMES.0, NAMES.1, (&mut kind as *mut c_int).cast(), &mut len) };
    got == 0 && kind == SOCK_DGRAM
}

/// A socket not bound yet has a name on Linux and macOS (`0.0.0.0:0`), so its family is never asked
/// this way there.
pub(crate) fn unbound_v6(_fd: RawFd) -> Option<bool> {
    None
}

/// A socket the program made itself, taken by a `UdpSocket`: not handed to programs this one
/// starts, as one of `System.udpBind` is not (`connected` is for Windows).
pub(crate) fn adopted(fd: RawFd, _connected: bool) -> std::io::Result<()> {
    // SAFETY: the socket is open (its kind was just read); F_SETFD, FD_CLOEXEC.
    match unsafe { fcntl(fd, 2, 1) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// `System.interfaceIndex`: the number of the network interface of that name, 0 for none.
pub(crate) fn interface_index(name: &str) -> u32 {
    extern "C" {
        fn if_nametoindex(name: *const std::ffi::c_char) -> std::ffi::c_uint;
    }
    let Ok(name) = std::ffi::CString::new(name) else { return 0 };
    // SAFETY: a text ended by a zero byte, which lives across the call.
    unsafe { if_nametoindex(name.as_ptr()) }
}
