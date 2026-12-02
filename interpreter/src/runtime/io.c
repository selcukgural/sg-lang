#include <errno.h>
#if !defined(_WIN32)
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

/* The variant of `IoError` for a code the system gave: 0 NotFound, 1 PermissionDenied,
   2 IsDirectory, 3 NoSpace, 7 ConnectionRefused, 8 ConnectionReset, 9 AddressInUse; 5 is Other,
   which keeps the code. A host that could not be found, or an address that is not `host:port`,
   has a code of its own (10 HostNotFound), and so has a line longer than the limit of the reader
   of a connection (11 LineTooLong). 12 AlreadyExists, 13 NotDirectory, 14 DirectoryNotEmpty; 15 InvalidInput, which only
   the language's own module gives; 16 MessageTooLong, a datagram too long to send whole or for the
   buffer it was received into; 17 NotSeekable, `seek` on a stream that is not a file opened to
   seek; 18 TooLong, `fill` on a reader whose block holds its limit already; 19 AddressNotAvailable,
   an address not of the machine or no local port left; 20 NotAFile, a pipe, a device or a socket
   that `File.openRegular` did not open (1873); 21 NotATerminal, no terminal where one was asked
   for (ENOTTY, 2033); 22 OutsideRoot, a path that leads out of a `DirectoryRoot` (2068). The runtime gives
   these itself as codes of its own, as it gives a place before the start of a file to `seek` as
   `InvalidInput`. */
#define SG_HOST_NOT_FOUND (-10)
#define SG_LINE_TOO_LONG (-11)
#define SG_INVALID_INPUT (-15)
#define SG_NOT_SEEKABLE (-17)
#define SG_TOO_LONG (-18)
#define SG_NOT_A_FILE (-20)
#define SG_NOT_A_TERMINAL (-22)
#define SG_OUTSIDE_ROOT (-23)
#if defined(_WIN32)
/* The codes of Windows, as Rust tells them apart; a code the runtime gives itself is one of them
   too: a folder where a file was is `ERROR_DIRECTORY_NOT_SUPPORTED`, a file where a folder was
   `ERROR_DIRECTORY`. */
#define SG_E_NOT_FOUND ERROR_FILE_NOT_FOUND
#define SG_E_IS_DIR ERROR_DIRECTORY_NOT_SUPPORTED
#define SG_E_NOT_DIR ERROR_DIRECTORY
#define SG_E_EXISTS ERROR_ALREADY_EXISTS
static int sg_io_kind(int code) {
    switch (code) {
    case SG_HOST_NOT_FOUND: return 10;
    case SG_LINE_TOO_LONG: return 11;
    case SG_INVALID_INPUT: return 15;
    case SG_NOT_SEEKABLE: return 17;
    case SG_TOO_LONG: return 18;
    case SG_NOT_A_FILE: return 20;
    case SG_NOT_A_TERMINAL: return 21;
    case SG_OUTSIDE_ROOT: return 22;
    case ERROR_FILE_NOT_FOUND: case ERROR_PATH_NOT_FOUND: case ERROR_INVALID_DRIVE: case ERROR_BAD_NETPATH: case ERROR_BAD_NET_NAME: return 0;
    /* WSAEACCES: a broadcast without `SO_BROADCAST`, or a port another socket holds alone; EACCES elsewhere. */
    case ERROR_ACCESS_DENIED: case ERROR_WRITE_PROTECT: case ERROR_PRIVILEGE_NOT_HELD: case WSAEACCES: return 1;
    case ERROR_DIRECTORY_NOT_SUPPORTED: return 2;
    case ERROR_HANDLE_DISK_FULL: case ERROR_DISK_FULL: case ERROR_DISK_QUOTA_EXCEEDED: return 3;
    case WSAECONNREFUSED: return 7;
    /* WSAESHUTDOWN: a send after `closeSending`, which is EPIPE on Linux and macOS (1965). */
    case WSAECONNRESET: case WSAECONNABORTED: case WSAENOTCONN: case WSAESHUTDOWN: case ERROR_BROKEN_PIPE: case ERROR_NO_DATA: return 8;
    case WSAEADDRINUSE: return 9;
    case WSAEADDRNOTAVAIL: return 19;
    case ERROR_FILE_EXISTS: case ERROR_ALREADY_EXISTS: return 12;
    case ERROR_DIRECTORY: return 13;
    case ERROR_DIR_NOT_EMPTY: return 14;
    case ERROR_INVALID_PARAMETER: case ERROR_INVALID_NAME: return 15;
    case WSAEMSGSIZE: return 16;
    default: return 5;
    }
}
/* Text of UTF-16 from Windows as UTF-8 (`sg_from_wide`) into a block of the program's own, which
   it gives back as it gives back a text, and which the count of blocks sees. */
static char* sg_owned_from_wide(const wchar_t* w, int64_t n, int64_t* len) {
    char* text = sg_from_wide(w, n, len);
    char* out = malloc((size_t)*len + 1);
    if (!out) abort();
    memcpy(out, text, (size_t)*len + 1);
    (free)(text);
    return out;
}

/* The last error of Windows; a call that failed and left none is a failure of its own. */
static inline int sg_win_error(void) { DWORD code = GetLastError(); return code ? (int)code : ERROR_GEN_FAILURE; }
/* A handle is kept where a descriptor is on Linux and macOS: Windows gives handles of 32 bits
   that may be cut to that size and widened back (so that 32- and 64-bit programs can share them).
   The input is 0. The end of a pipe this program keeps of another program's input or output is
   opened for overlapped calls (see `PROCESS_RUNTIME`) and kept with its lowest bit set, which no
   handle has: a read or a write of it waits for its own call (`SG_LAPPED`). */
#define SG_LAPPED(fd) ((fd) > 2 && ((fd) & 1))
static inline HANDLE sg_handle(int fd) { return fd == 0 ? GetStdHandle(STD_INPUT_HANDLE) : (HANDLE)(intptr_t)(SG_LAPPED(fd) ? fd - 1 : fd); }
/* One call on an overlapped handle, waited for on the handle itself (one call at a time is out
   on each end): what it moved goes into `*done`. */
static int sg_lapped_call(int fd, void* bytes, DWORD n, DWORD* done, bool write) {
    OVERLAPPED o;
    memset(&o, 0, sizeof o);
    HANDLE h = sg_handle(fd);
    *done = 0;
    BOOL ok = write ? WriteFile(h, bytes, n, NULL, &o) : ReadFile(h, bytes, n, NULL, &o);
    if (!ok && GetLastError() != ERROR_IO_PENDING) return sg_win_error();
    if (!GetOverlappedResult(h, &o, done, TRUE)) return sg_win_error();
    return 0;
}
/* A path as Windows takes it: UTF-16 ended by a zero, in a block of `malloc`. One of 248
   characters or more is made whole and given with `\\?\` in front, as Rust gives it, so that
   it opens whether long paths are turned on or not. A path with a zero byte in it is not found,
   as elsewhere; one that is not UTF-8 cannot be a `string`. */
static wchar_t* sg_wide(sg_str path, int* code) {
    if (path.len > 0 && memchr(path.ptr, 0, (size_t)path.len)) { *code = ERROR_FILE_NOT_FOUND; return NULL; }
    int64_t n;
    wchar_t* w = sg_name_wide(path.ptr, path.len, &n);
    if (n < 248 || wcsncmp(w, L"\\\\?\\", 4) == 0) return w;
    DWORD full = GetFullPathNameW(w, 0, NULL, NULL);
    if (full == 0) return w;
    wchar_t* whole = malloc(((size_t)full + 8) * sizeof(wchar_t));
    if (!whole) abort();
    bool share = w[0] == L'\\' && w[1] == L'\\';
    wcscpy(whole, share ? L"\\\\?\\UNC" : L"\\\\?\\");
    size_t front = wcslen(whole);
    DWORD got = GetFullPathNameW(w, full, whole + front, NULL);
    if (got == 0 || got >= full) { free(whole); return w; }
    /* `\\server\share` becomes `\\?\UNC\server\share`: one of the two `\` goes. */
    if (share) memmove(whole + front, whole + front + 1, (wcslen(whole + front + 1) + 1) * sizeof(wchar_t));
    free(w);
    return whole;
}
/* Whether the nearest folder on the way to the path that is there is a file. */
static bool sg_win_file_on_the_way(const wchar_t* path) {
    size_t n = wcslen(path);
    wchar_t* up = malloc((n + 1) * sizeof(wchar_t));
    if (!up) abort();
    wcscpy(up, path);
    bool found = false;
    while (n > 0) {
        while (n > 0 && up[n - 1] != L'\\' && up[n - 1] != L'/') n--;
        while (n > 0 && (up[n - 1] == L'\\' || up[n - 1] == L'/')) n--;
        if (n == 0 || (n == 2 && up[1] == L':')) break;
        up[n] = 0;
        DWORD attributes = GetFileAttributesW(up);
        if (attributes != INVALID_FILE_ATTRIBUTES) { found = !(attributes & FILE_ATTRIBUTE_DIRECTORY); break; }
    }
    free(up);
    return found;
}
/* The code of a call on the path, as Linux and macOS give it: a folder opened as a file, which
   Windows refuses as `ERROR_ACCESS_DENIED`, is `IsDirectory`; a path with a file on the way,
   which Windows does not find, is `NotDirectory`. */
static int sg_win_refine(const wchar_t* path, int code) {
    if (code == ERROR_ACCESS_DENIED) {
        DWORD attributes = GetFileAttributesW(path);
        if (attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_DIRECTORY)) return ERROR_DIRECTORY_NOT_SUPPORTED;
    }
    if (code == ERROR_PATH_NOT_FOUND && sg_win_file_on_the_way(path)) return ERROR_DIRECTORY;
    return code;
}
/* Opens the file for `how`: 0 to read, 1 to write it new (made or emptied), 2 to write after
   what it holds (made if missing), 3 to write from its start, keeping what it holds (made if
   missing), 4 to read and write one that is there. Others may read, write, rename and delete it meanwhile, as on
   Linux and macOS. A folder is `IsDirectory`. Gives 0 and the handle in `*fd`, or the code. */
static int sg_sys_open(sg_str path, int how, int* fd) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    DWORD access = how == 0 ? GENERIC_READ : how == 2 ? FILE_APPEND_DATA | SYNCHRONIZE : how == 4 ? GENERIC_READ | GENERIC_WRITE : GENERIC_WRITE;
    DWORD disposition = how == 0 || how == 4 ? OPEN_EXISTING : how == 1 ? CREATE_ALWAYS : OPEN_ALWAYS;
    HANDLE h = CreateFileW(name, access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, disposition, FILE_ATTRIBUTE_NORMAL, NULL);
    if (h == INVALID_HANDLE_VALUE) {
        code = sg_win_refine(name, sg_win_error());
        free(name);
        return code;
    }
    free(name);
    *fd = (int)(intptr_t)h;
    return 0;
}
/* Whether what the handle reads is a folder. */
static bool sg_sys_is_folder(int fd) {
    BY_HANDLE_FILE_INFORMATION info;
    return GetFileInformationByHandle(sg_handle(fd), &info) && (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY);
}
/* The size of a file, or -1 for what is not one. */
static int64_t sg_sys_size(int fd) {
    LARGE_INTEGER size;
    if (GetFileType(sg_handle(fd)) != FILE_TYPE_DISK || !GetFileSizeEx(sg_handle(fd), &size)) return -1;
    return size.QuadPart;
}
/* `seek`: the file goes on from `to`, and `sg_sys_end` gives its size, `sg_sys_where` where it
   stands. What is not a file on a disk (a pipe, a console) is `NotSeekable`. */
static int sg_sys_seek(int fd, int64_t to) {
    HANDLE h = sg_handle(fd);
    if (GetFileType(h) != FILE_TYPE_DISK) return SG_NOT_SEEKABLE;
    LARGE_INTEGER d;
    d.QuadPart = to;
    return SetFilePointerEx(h, d, NULL, FILE_BEGIN) ? 0 : sg_win_error();
}
static int sg_sys_end(int fd, int64_t* size) {
    HANDLE h = sg_handle(fd);
    if (GetFileType(h) != FILE_TYPE_DISK) return SG_NOT_SEEKABLE;
    LARGE_INTEGER n;
    if (!GetFileSizeEx(h, &n)) return sg_win_error();
    *size = n.QuadPart;
    return 0;
}
static int sg_sys_where(int fd, int64_t* at) {
    HANDLE h = sg_handle(fd);
    if (GetFileType(h) != FILE_TYPE_DISK) return SG_NOT_SEEKABLE;
    LARGE_INTEGER zero, p;
    zero.QuadPart = 0;
    if (!SetFilePointerEx(h, zero, &p, FILE_CURRENT)) return sg_win_error();
    *at = p.QuadPart;
    return 0;
}
/* `syncData` and `sync`: both `FlushFileBuffers`, as Rust's `sync_data` and `sync_all` are. */
static int sg_sys_sync(int fd, bool data) {
    (void)data;
    return FlushFileBuffers(sg_handle(fd)) ? 0 : sg_win_error();
}
/* The lock of a file (1979): `kind` 0 alone and 1 shared, waited for; 2 alone and 3 shared, tried
   (SG_LOCK_BUSY where another holds it); 4 let go. `LockFileEx` of the whole file, on the handle of
   the stream. A second lock changes the kind, as `flock` does: the lock held is let go first. Only
   a file of the disk has one (`NotAFile`). */
#define SG_LOCK_BUSY (-21)
static int sg_sys_lock(int fd, int kind) {
    HANDLE h = sg_handle(fd);
    if (GetFileType(h) != FILE_TYPE_DISK) return SG_NOT_A_FILE;
    OVERLAPPED at;
    memset(&at, 0, sizeof at);
    if (!UnlockFileEx(h, 0, MAXDWORD, MAXDWORD, &at)) {
        int code = sg_win_error();
        if (kind == 4 && code != ERROR_NOT_LOCKED) return code;
    }
    if (kind == 4) return 0;
    DWORD flags = (kind == 0 || kind == 2) ? LOCKFILE_EXCLUSIVE_LOCK : 0;
    if (kind >= 2) flags |= LOCKFILE_FAIL_IMMEDIATELY;
    memset(&at, 0, sizeof at);
    if (LockFileEx(h, flags, 0, MAXDWORD, MAXDWORD, &at)) return 0;
    int code = sg_win_error();
    return kind >= 2 && code == ERROR_LOCK_VIOLATION ? SG_LOCK_BUSY : code;
}
/* `setLength`: the end of the file moved to `n` without moving where it is written. A writer of
   `openAppend` holds only the right to append (`FILE_APPEND_DATA`), so the file is opened once more
   through its handle with the right to write, and its end set there; the writer still appends. */
static int sg_sys_set_length(int fd, int64_t n) {
    HANDLE h = sg_handle(fd);
    if (GetFileType(h) != FILE_TYPE_DISK) return SG_NOT_SEEKABLE;
    FILE_END_OF_FILE_INFO end;
    end.EndOfFile.QuadPart = n;
    if (SetFileInformationByHandle(h, FileEndOfFileInfo, &end, sizeof end)) return 0;
    int code = sg_win_error();
    if (code != ERROR_ACCESS_DENIED) return code;
    HANDLE again = ReOpenFile(h, GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, 0);
    if (again == INVALID_HANDLE_VALUE) return sg_win_error();
    code = SetFileInformationByHandle(again, FileEndOfFileInfo, &end, sizeof end) ? 0 : sg_win_error();
    CloseHandle(again);
    return code;
}
/* The input when it is a console: read as UTF-16 with `ReadConsoleW` and given as UTF-8, a pair
   of UTF-16 cut between two reads kept until it is whole. A Ctrl-Z at the start of a line ends
   the input, as it does for the programs of Windows. */
static int sg_con_in = -1;
static wchar_t sg_con_in_high = 0;
static bool sg_con_in_line_start = true;
static int sg_con_read(uint8_t* to, int64_t n, int64_t* got) {
    *got = 0;
    if (n < 8) return ERROR_INSUFFICIENT_BUFFER;
    wchar_t w[4096];
    DWORD want = (DWORD)((n - 4) / 3);
    if (want > 4096) want = 4096;
    if (want < 1) want = 1;
    int64_t k = 0;
    while (k == 0) {
        DWORD read = 0;
        size_t start = 0;
        if (sg_con_in_high) { w[0] = sg_con_in_high; sg_con_in_high = 0; start = 1; }
        if (!ReadConsoleW(sg_handle(0), w + start, want - (DWORD)start > 0 ? want - (DWORD)start : 1, &read, NULL)) return sg_win_error();
        if (read == 0) return 0;
        size_t count = start + read;
        /* A high half at the end waits for its low half. */
        if (count > 0 && w[count - 1] >= 0xD800 && w[count - 1] < 0xDC00) sg_con_in_high = w[--count];
        if (count > 0 && w[0] == 0x1A && sg_con_in_line_start) return 0;
        int64_t len = 0;
        char* text = sg_from_wide(w, (int64_t)count, &len);
        memcpy(to, text, (size_t)len);
        (free)(text);
        k = len;
        if (len > 0) sg_con_in_line_start = to[len - 1] == '\n';
    }
    *got = k;
    return 0;
}
/* Up to `n` bytes into `to`; `*got` 0 at the end. A pipe whose writer has gone is the end. */
static int sg_sys_read(int fd, uint8_t* to, int64_t n, int64_t* got) {
    if (fd == 0) {
        if (sg_con_in < 0) { DWORD mode; sg_con_in = GetConsoleMode(sg_handle(0), &mode) ? 1 : 0; }
        if (sg_con_in) return sg_con_read(to, n, got);
    }
    DWORD read = 0;
    *got = 0;
    if (SG_LAPPED(fd)) {
        int code = sg_lapped_call(fd, to, n > 0x40000000 ? 0x40000000 : (DWORD)n, &read, false);
        if (code == ERROR_BROKEN_PIPE || code == ERROR_HANDLE_EOF) return 0;
        if (code) return code;
        *got = read;
        return 0;
    }
    if (!ReadFile(sg_handle(fd), to, n > 0x40000000 ? 0x40000000 : (DWORD)n, &read, NULL)) {
        DWORD code = GetLastError();
        if (code == ERROR_BROKEN_PIPE || code == ERROR_HANDLE_EOF) return 0;
        return code ? (int)code : ERROR_GEN_FAILURE;
    }
    *got = read;
    return 0;
}
/* Up to `n` bytes from the place `at` of a file of the disk: the read of a reader
   `writer.openReader()` gave (2074), which keeps its place itself. */
static int sg_sys_read_at(int fd, uint8_t* to, int64_t n, int64_t at, int64_t* got) {
    OVERLAPPED o;
    memset(&o, 0, sizeof o);
    o.Offset = (DWORD)((uint64_t)at & 0xFFFFFFFFu);
    o.OffsetHigh = (DWORD)((uint64_t)at >> 32);
    DWORD read = 0;
    *got = 0;
    if (!ReadFile(sg_handle(fd), to, n > 0x40000000 ? 0x40000000 : (DWORD)n, &read, &o)) {
        DWORD code = GetLastError();
        if (code == ERROR_HANDLE_EOF) return 0;
        return code ? (int)code : ERROR_GEN_FAILURE;
    }
    *got = read;
    return 0;
}
static int sg_sys_close(int fd) { return CloseHandle(sg_handle(fd)) ? 0 : sg_win_error(); }
/* Whether the input is a console, where what was printed goes out before the program waits. */
static bool sg_sys_terminal(int fd) { DWORD mode; return GetConsoleMode(sg_handle(fd), &mode) != 0; }
/* Whether the standard error is a console that shows colours: the escape sequences are turned on
   when they are not yet; an old console that refuses them shows no colour (choice 1455). */
static bool sg_sys_colour(void) {
    HANDLE h = GetStdHandle(STD_ERROR_HANDLE);
    DWORD mode;
    if (!h || h == INVALID_HANDLE_VALUE || !GetConsoleMode(h, &mode)) return false;
    return (mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING) || SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
}
#else
#define SG_E_NOT_FOUND ENOENT
#define SG_E_IS_DIR EISDIR
#define SG_E_NOT_DIR ENOTDIR
#define SG_E_EXISTS EEXIST
#if defined(__linux__)
#include <sys/syscall.h>
#include <sys/uio.h>
/* Choice 1872: on Linux an async call of the disk is first tried on the task's own thread, in the
   forms the kernel keeps from waiting: a path found from the cache alone (`openat2` with
   `RESOLVE_CACHED`), a read of what the cache holds (`preadv2` with `RWF_NOWAIT`). When the kernel
   says it would wait (`EAGAIN`), or has neither (an old kernel, a filter of system calls, a file
   system without them), `sg_would_wait` is set, nothing of the call has been done, and it goes to a
   thread of input and output as before. io_uring tries an operation the same way before it gives it
   to a thread of its own. */
static _Thread_local bool sg_nowait = false;
static _Thread_local bool sg_would_wait = false;
#ifndef RWF_NOWAIT
#define RWF_NOWAIT 0x00000008
#endif
#ifndef RESOLVE_CACHED
#define RESOLVE_CACHED 0x20
#endif
static inline bool sg_wait_told(int e) { return e == EAGAIN || e == ENOSYS || e == EINVAL || e == E2BIG || e == EPERM || e == EOPNOTSUPP; }
/* `openat2(name, flags)` with `RESOLVE_CACHED`: the descriptor, or -1 with `errno`, and
   `sg_would_wait` set when only a path not in the cache, or no `openat2`, stopped it. */
static int sg_open_cached(const char* name, int flags) {
#ifdef SYS_openat2
    struct { uint64_t flags, mode, resolve; } how = { (uint64_t)flags, 0, RESOLVE_CACHED };
    int fd = (int)syscall(SYS_openat2, AT_FDCWD, name, &how, sizeof how);
    if (fd < 0 && sg_wait_told(errno)) sg_would_wait = true;
    return fd;
#else
    (void)name;
    (void)flags;
    sg_would_wait = true;
    errno = ENOSYS;
    return -1;
#endif
}
#endif
static int sg_sys_read(int fd, uint8_t* to, int64_t n, int64_t* got) {
    for (;;) {
#if defined(__linux__)
        if (sg_nowait) {
            struct iovec v = { to, sg_call_most(n) };
            long r = syscall(SYS_preadv2, fd, &v, 1, -1L, -1L, RWF_NOWAIT);
            if (r < 0 && errno == EINTR) continue;
            if (r < 0) {
                *got = 0;
                if (sg_wait_told(errno)) { sg_would_wait = true; return EAGAIN; }
                return sg_os_error();
            }
            *got = r;
            return 0;
        }
#endif
        ssize_t read_n = read(fd, to, sg_call_most(n));
        if (read_n < 0) { if (errno == EINTR) continue; *got = 0; return sg_os_error(); }
        *got = read_n;
        return 0;
    }
}
/* Up to `n` bytes from the place `at` of the file, which leaves where the file itself stands
   alone (`pread`): the read of a reader that shares the open file of a writer (2074). */
static int sg_sys_read_at(int fd, uint8_t* to, int64_t n, int64_t at, int64_t* got) {
    for (;;) {
#if defined(__linux__)
        if (sg_nowait) {
            struct iovec v = { to, sg_call_most(n) };
            long r = syscall(SYS_preadv2, fd, &v, 1, (long)at, 0L, RWF_NOWAIT);
            if (r < 0 && errno == EINTR) continue;
            if (r < 0) {
                *got = 0;
                if (sg_wait_told(errno)) { sg_would_wait = true; return EAGAIN; }
                return sg_os_error();
            }
            *got = r;
            return 0;
        }
#endif
        ssize_t read_n = pread(fd, to, sg_call_most(n), (off_t)at);
        if (read_n < 0) { if (errno == EINTR) continue; *got = 0; return sg_os_error(); }
        *got = read_n;
        return 0;
    }
}
static inline int sg_sys_close(int fd) { return close(fd) == 0 ? 0 : sg_os_error(); }
static inline bool sg_sys_terminal(int fd) { return isatty(fd); }
static inline bool sg_sys_colour(void) { return isatty(2); }
/* `seek`: the file goes on from `to`, and `sg_sys_end` gives its size, `sg_sys_where` where it
   stands. A pipe or a socket is `NotSeekable` (`ESPIPE`). */
static int sg_sys_seek(int fd, int64_t to) { return lseek(fd, (off_t)to, SEEK_SET) < 0 ? sg_os_error() : 0; }
static int sg_sys_end(int fd, int64_t* size) {
    struct stat info;
    if (fstat(fd, &info) != 0) return sg_os_error();
    if (S_ISFIFO(info.st_mode) || S_ISSOCK(info.st_mode)) return SG_NOT_SEEKABLE;
    *size = (int64_t)info.st_size;
    return 0;
}
static int sg_sys_where(int fd, int64_t* at) {
    off_t p = lseek(fd, 0, SEEK_CUR);
    if (p < 0) return sg_os_error();
    *at = (int64_t)p;
    return 0;
}
/* `syncData` (`data`) and `sync`: as Rust's `sync_data` and `sync_all`, `fdatasync` and `fsync`;
   on macOS both are `F_FULLFSYNC`, since its `fsync` leaves the bytes in the disk's own cache. */
static int sg_sys_sync(int fd, bool data) {
    for (;;) {
#if defined(__APPLE__)
        (void)data;
        int r = fcntl(fd, F_FULLFSYNC);
#else
        int r = data ? fdatasync(fd) : fsync(fd);
#endif
        if (r == 0) return 0;
        if (errno != EINTR) return sg_os_error();
    }
}
/* The lock of a file (1979): `kind` 0 alone and 1 shared, waited for; 2 alone and 3 shared, tried
   (SG_LOCK_BUSY where another holds it); 4 let go. `flock`: of the whole file, on the file the
   stream opened, and for programs that ask for it. A second lock changes the kind: the lock held
   is let go first. Only a regular file has one (`NotAFile`). */
#include <sys/file.h>
#define SG_LOCK_BUSY (-21)
static int sg_sys_lock(int fd, int kind) {
    struct stat info;
    if (fstat(fd, &info) != 0) return sg_os_error();
    if (!S_ISREG(info.st_mode)) return SG_NOT_A_FILE;
    int op = kind == 4 ? LOCK_UN : (kind == 0 || kind == 2) ? LOCK_EX : LOCK_SH;
    if (kind == 2 || kind == 3) op |= LOCK_NB;
    for (;;) {
        if (flock(fd, op) == 0) return 0;
        if (errno == EINTR) continue;
        if (errno == EWOULDBLOCK && (op & LOCK_NB)) return SG_LOCK_BUSY;
        return sg_os_error();
    }
}
/* `setLength`: `ftruncate`, which does not move where the file is written. */
static int sg_sys_set_length(int fd, int64_t n) {
    for (;;) {
        if (ftruncate(fd, (off_t)n) == 0) return 0;
        if (errno != EINTR) return sg_os_error();
    }
}
static int sg_io_kind(int code) {
    switch (code) {
    case SG_HOST_NOT_FOUND: return 10;
    case SG_LINE_TOO_LONG: return 11;
    case SG_INVALID_INPUT: return 15;
    case SG_NOT_SEEKABLE: return 17;
    case SG_TOO_LONG: return 18;
    case SG_NOT_A_FILE: return 20;
    case ENOTTY: return 21;
    case SG_OUTSIDE_ROOT: return 22;
    case ECONNREFUSED: return 7;
    case ECONNRESET: case ECONNABORTED: case EPIPE: case ENOTCONN: return 8;
    case EMSGSIZE: return 16;
    case ESPIPE: return 17;
    case EADDRINUSE: return 9;
    case EADDRNOTAVAIL: return 19;
    case ENOENT: return 0;
    case EEXIST: return 12;
    case ENOTDIR: return 13;
    case ENOTEMPTY: return 14;
    case EPERM: case EACCES: case EROFS: return 1;
    case EISDIR: return 2;
    case ENOSPC:
#ifdef EDQUOT
    case EDQUOT:
#endif
        return 3;
    default: return 5;
    }
}
#endif
/* A path as the system takes it, the bytes it stands for (`sg_name_unescape`, choice 1950) ended
   by a zero byte. No file has a zero byte in its name (the system would see the name end there),
   so such a path is not found. */
static char* sg_path(sg_str path, int* code) {
    if (path.len > 0 && memchr(path.ptr, 0, (size_t)path.len)) { *code = ENOENT; return NULL; }
    char* name = malloc((size_t)path.len + 1);
    if (!name) abort();
    int64_t n = sg_name_unescape(path.ptr, path.len, (uint8_t*)name);
    name[n] = 0;
    return name;
}
#if defined(_WIN32)
/* The whole file into a block of its own: 0, or the code the system gave. */
static int sg_read_file(sg_str path, uint8_t** bytes, int64_t* len) {
    int fd = 0;
    int code = sg_sys_open(path, 0, &fd);
    if (code) return code;
    if (sg_sys_is_folder(fd)) { sg_sys_close(fd); return ERROR_DIRECTORY_NOT_SUPPORTED; }
    int64_t size = sg_sys_size(fd);
    size_t cap = size > 0 ? (size_t)size + 1 : 4096;
    uint8_t* block = malloc(cap);
    if (!block) abort();
    size_t n = 0;
    for (;;) {
        if (n == cap) { cap *= 2; block = realloc(block, cap); if (!block) abort(); }
        int64_t got = 0;
        code = sg_sys_read(fd, block + n, (int64_t)(cap - n), &got);
        if (code || got == 0) break;
        n += (size_t)got;
    }
    sg_sys_close(fd);
    if (code) { free(block); return code; }
    *bytes = block;
    *len = (int64_t)n;
    return 0;
}
static int sg_write_all(int fd, const uint8_t* bytes, int64_t len) {
    while (len > 0) {
        DWORD put = 0;
        DWORD n = len > 0x40000000 ? 0x40000000 : (DWORD)len;
        if (SG_LAPPED(fd)) {
            int code = sg_lapped_call(fd, (void*)bytes, n, &put, true);
            if (code) return code;
        } else if (!WriteFile(sg_handle(fd), bytes, n, &put, NULL)) {
            return sg_win_error();
        }
        bytes += put;
        len -= put;
    }
    return 0;
}
/* The bytes into the file, which is made if it is not there; `append` keeps what it holds. */
static int sg_write_file(sg_str path, const uint8_t* bytes, int64_t len, bool append) {
    int fd = 0;
    int code = sg_sys_open(path, append ? 2 : 1, &fd);
    if (code) return code;
    code = sg_write_all(fd, bytes, len);
    int closed = sg_sys_close(fd);
    return code ? code : closed;
}
#else
/* The whole file into a block of its own: 0, or the code the system gave. */
static int sg_read_file(sg_str path, uint8_t** bytes, int64_t* len) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int fd = open(name, O_RDONLY | O_CLOEXEC);
    free(name);
    if (fd < 0) return sg_os_error();
    struct stat info;
    size_t cap = fstat(fd, &info) == 0 && S_ISREG(info.st_mode) && info.st_size > 0 ? (size_t)info.st_size + 1 : 4096;
    uint8_t* block = malloc(cap);
    if (!block) abort();
    size_t n = 0;
    for (;;) {
        if (n == cap) { cap *= 2; block = realloc(block, cap); if (!block) abort(); }
        ssize_t got = read(fd, block + n, sg_call_most((int64_t)(cap - n)));
        if (got < 0) { if (errno == EINTR) continue; code = sg_os_error(); break; }
        if (got == 0) break;
        n += (size_t)got;
    }
    close(fd);
    if (code) { free(block); return code; }
    *bytes = block;
    *len = (int64_t)n;
    return 0;
}
/* The bytes into the file, which is made if it is not there; `append` keeps what it holds. */
static int sg_write_file(sg_str path, const uint8_t* bytes, int64_t len, bool append) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int fd = open(name, O_WRONLY | O_CREAT | O_CLOEXEC | (append ? O_APPEND : O_TRUNC), 0666);
    free(name);
    if (fd < 0) return sg_os_error();
    int64_t done = 0;
    while (done < len) {
        ssize_t put = write(fd, bytes + done, sg_call_most(len - done));
        if (put < 0) { if (errno == EINTR) continue; code = sg_os_error(); break; }
        if (put == 0) { code = EIO; break; }
        done += put;
    }
    if (close(fd) != 0 && !code) code = sg_os_error();
    return code;
}
#endif
/* A file or the input, read in blocks of 64 KB that the reader keeps. `done` counts the bytes
   given out: where an `InvalidText` lies. A reader that was moved has no block. On a terminal,
   what was printed goes out before the program waits for the input.
   The reader of a connection (`conn.reader()`, see `NET_RUNTIME`) has `sock`, the connection it
   borrows, and keeps in its block all that has come and has not been given out, so that a read
   that has to wait for more, and is cancelled, loses nothing: the block grows (`cap`) until it
   holds what the read needs. A line, or a text, longer than `limit` is an error, and so is every
   read after it (`too_long`).
   `checked`: how far, counted as `done` counts, the bytes are known to be UTF-8 (see
   `sg_block_bad`).
   The reader of a pipe from another program (`Process`, see `PROCESS_PIPES_RUNTIME`) is read as
   a connection is, so that an async read waits on the loop and a cancel ends the wait; it owns
   its `sock` (`own`), and has no longest line.
   `placed`: the reader `writer.openReader()` gave (2074). On Linux and macOS it shares the open
   file of its writer, where the file stands with it, so it reads at the place it stands at
   itself, `done` and what the block holds beyond it, and leaves the file's own alone; on
   Windows it reads its own handle the same way. A seek of it always lets its block go, so that
   it reads again what its writer has written since. */
struct sg_socket_s;
#if defined(_WIN32)
/* An async read of the pipe of another program out on a thread of input and output, into the
   free end of the block of its reader (see `ASYNC_IO_RUNTIME`): `over` is set last, by the
   thread; `stop` asks it to cancel its call. The reader takes in what it read before it reads
   again (`sg_lap_settle`). */
typedef struct sg_lap_got { int code; int64_t got; int over; int stop; } sg_lap_got;
#endif
/* The fields lie so that none leaves room after it: a reader of a connection is in the frame of
   every task that serves one. */
typedef struct { uint8_t* block; struct sg_socket_s* sock; int64_t at, len, done, cap, limit, checked; int fd; bool ended, too_long, own, placed;
#if defined(_WIN32)
    sg_lap_got* fill;
#endif
} sg_reader;
#if defined(_WIN32)
#define SG_FILL_OUT(r) ((r)->fill != NULL)
/* What the read out on a thread gave goes into the reader: the bytes, the end, or the error. One
   that was cancelled before anything came gives nothing. */
static int sg_lap_settle(sg_reader* r) {
    sg_lap_got* g = r->fill;
    if (!g) return 0;
    while (!__atomic_load_n(&g->over, __ATOMIC_ACQUIRE)) SwitchToThread();
    int code = g->code;
    int64_t got = g->got;
    r->fill = NULL;
    free(g);
    if (code == ERROR_OPERATION_ABORTED) return 0;
    if (code) return code;
    if (got == 0) r->ended = true;
    else r->len += got;
    return 0;
}
/* The read out on a thread is cancelled and waited for. */
static void sg_lap_end(sg_reader* r) {
    if (!r->fill) return;
    __atomic_store_n(&r->fill->stop, 1, __ATOMIC_SEQ_CST);
    CancelIoEx(sg_handle(r->fd), NULL);
    (void)sg_lap_settle(r);
}
#else
#define SG_FILL_OUT(r) false
#endif
static uint8_t sg_in_block[65536];
static sg_reader sg_stdin = { .block = sg_in_block, .cap = 65536 };
/* Where the first byte that is not UTF-8 lies in the bytes `from` to `to` of the block, from
   `from`, or -1. A line is checked with the rest of the block, at once, from where the check
   stands: the lines after it inside the part known to be text cost nothing, where a check of
   each short line costs about as much again as reading it. `from` starts a line, after a `\n`, so
   it starts a character whenever the bytes before it are text: what is found is what a check of
   the line alone finds. A read that takes bytes and not lines (`readBytes`, `readSome`) can stop
   inside a character, so it lets go of what is known (`checked = done`). */
static int64_t sg_block_bad(sg_reader* r, int64_t from, int64_t to) {
    int64_t base = r->done - r->at;
    if (r->checked < base + from) r->checked = base + from;
    if (base + to > r->checked) {
        int64_t i = r->checked - base;
        r->checked += sg_utf8_valid(r->block + i, r->len - i);
    }
    if (base + to <= r->checked) return -1;
    return sg_utf8_bad(r->block + from, to - from);
}
static int sg_in_terminal = -1;
/* Where several tasks run, one of them at a time reads the input. */
#if SG_THREADS
static sg_mtx sg_in_lock = SG_MTX_INIT;
#define SG_IN_TAKE(r) do { if ((r) == &sg_stdin) sg_mtx_lock(&sg_in_lock); } while (0)
#define SG_IN_GIVE(r) do { if ((r) == &sg_stdin) sg_mtx_unlock(&sg_in_lock); } while (0)
/* A thread of input and output that reads the input into its block for an async read (see
   `sg_in_wait`): while it is out, a read that would read the input waits for it, so what it
   reads comes first. Under `sg_in_lock`. */
static void* sg_in_filling = NULL;
static sg_cnd sg_in_filled = SG_CND_INIT;
static inline bool sg_in_after_fill(sg_reader* r) {
    if (r != &sg_stdin || !sg_in_filling) return false;
    while (sg_in_filling) sg_cnd_wait(&sg_in_filled, &sg_in_lock);
    return r->at < r->len || r->ended;
}
/* The block of the input is one for every task, and `buffered` lends it where it lies: the first
   task that calls `fill`, `buffered` or `consume` on the input holds it, and a read of the input
   by any other task after that is a panic (choice 1746), so the bytes under a borrow do not
   change. 0 while nobody holds it, 1 when the program holds it outside of any task, 2 when a
   task does, the one marked `holds_in`. The claim is made under `sg_in_lock`, so a read another
   task has begun ends first; an async read looks again each time it goes on (`sg_io_go_`), so
   one that waited while the input was claimed stops before it moves the bytes of the block. */
static int sg_in_held = 0;
static inline void sg_in_hold(bool claim, const char* loc) {
    sg_task* me = sg_task_now;
    int held = __atomic_load_n(&sg_in_held, __ATOMIC_ACQUIRE);
    if (held == 0) {
        if (!claim) return;
        sg_mtx_lock(&sg_in_lock);
        held = sg_in_held;
        if (held == 0) {
            if (me) me->holds_in = true;
            __atomic_store_n(&sg_in_held, me ? 2 : 1, __ATOMIC_RELEASE);
        }
        sg_mtx_unlock(&sg_in_lock);
        if (held == 0) return;
    }
    if (held == 1 ? !me : me && me->holds_in) return;
    sg_panicf(loc, "another task holds `Stdin`: the first that called `fill`, `buffered` or `consume` on it\n  the input is read by that task alone once it looks at its block");
}
#define SG_IN_HOLD(r, claim, loc) do { if ((r) == &sg_stdin) sg_in_hold((claim), (loc)); } while (0)
#else
#define SG_IN_TAKE(r) ((void)0)
#define SG_IN_GIVE(r) ((void)0)
/* Without tasks nobody else reads the input; the place a panic would name is still used. */
#define SG_IN_HOLD(r, claim, loc) ((void)(r), (void)(claim), (void)(loc))
#define sg_in_after_fill(r) false
#endif
#if SG_NET
static int sg_net_recv(struct sg_socket_s* s, uint8_t* to, int64_t len, int64_t* got, bool pipe);
/* What a read of the reader of a connection needs before it can be done. SG_NEED_MORE: more than
   the block held when `fillAsync` began, where the bytes it held ended at `want`, counted as
   `done` counts. */
enum { SG_NEED_LINE, SG_NEED_TEXT, SG_NEED_BYTES, SG_NEED_SOME, SG_NEED_MORE };
/* What the read can do with what the block holds: -1 when it needs more to come, -2 when the line
   or the text is longer than the limit, or how many bytes it takes. `want`: the size of the buffer
   of `readBytes` and `readSome`. */
static int64_t sg_sock_ready(const sg_reader* r, int need, int64_t want) {
    if (r->too_long) return -2;
    int64_t held = r->len - r->at;
    const uint8_t* from = r->block + r->at;
    switch (need) {
    case SG_NEED_LINE: {
        const uint8_t* end = held > 0 ? memchr(from, '\n', (size_t)held) : NULL;
        if (end) {
            int64_t n = end - from;
            int64_t content = n - (n > 0 && from[n - 1] == '\r');
            return content > r->limit ? -2 : n + 1;
        }
        /* A line of `limit` bytes may still end with `\r\n`. */
        if (held - 1 > r->limit) return -2;
        if (r->ended) return held > r->limit ? -2 : held;
        return -1;
    }
    case SG_NEED_TEXT:
        if (held > r->limit) return -2;
        return r->ended ? held : -1;
    case SG_NEED_BYTES:
        return held >= want || r->ended ? (held < want ? held : want) : -1;
    case SG_NEED_MORE:
        return r->done + held > want || r->ended ? 0 : -1;
    default:
        return held > 0 || r->ended || want == 0 ? (held < want ? held : want) : -1;
    }
}
/* Room at the end of the block for what comes next: what was given out goes, and a full block
   grows to twice its size. */
static void sg_sock_room(sg_reader* r) {
    if (r->at > 0) {
        memmove(r->block, r->block + r->at, (size_t)(r->len - r->at));
        r->len -= r->at;
        r->at = 0;
    }
    if (r->len == r->cap) {
        r->cap *= 2;
        r->block = realloc(r->block, (size_t)r->cap);
        if (!r->block) abort();
    }
}
/* What has come goes behind what the block holds, waiting with `poll` until something has. */
static int sg_sock_fill(sg_reader* r) {
    sg_sock_room(r);
    int64_t got = 0;
    int code = sg_net_recv(r->sock, r->block + r->len, r->cap - r->len, &got, r->own);
    if (code) return code;
    if (got == 0) r->ended = true;
    r->len += got;
    return 0;
}
/* The block holds what the read needs (as many as it takes, or SG_LINE_TOO_LONG), receiving
   until it does; with `now`, -2 when it does not, and nothing is received. */
static int64_t sg_sock_wait(sg_reader* r, int need, int64_t want, bool now) {
    for (;;) {
        int64_t n = sg_sock_ready(r, need, want);
        if (n == -2) {
            r->too_long = true;
            return SG_LINE_TOO_LONG;
        }
        if (n >= 0) return n;
        if (now) return -2;
        int code = sg_sock_fill(r);
        if (code) return code;
    }
}
/* `readLine` of the reader of a connection, as `sg_read_line_at`. */
static int sg_sock_line(sg_reader* r, sg_string* line, bool* more, int64_t* bad, bool now, bool text) {
    line->len = 0;
    int64_t n = sg_sock_wait(r, SG_NEED_LINE, 0, now);
    if (n < 0) return (int)n;
    const uint8_t* from = r->block + r->at;
    int64_t start = r->done, keep = n;
    if (keep > 0 && from[keep - 1] == '\n') {
        keep--;
        if (keep > 0 && from[keep - 1] == '\r') keep--;
    }
    int64_t at = text ? sg_block_bad(r, r->at, r->at + keep) : -1;
    r->at += n;
    r->done += n;
    *more = n > 0;
    if (at >= 0) { *bad = start + at; return -1; }
    sg_put(line, from, keep);
    return 0;
}
#endif
/* One read of the system for the reader, behind what its block holds. A reader with a place of
   its own reads there: every read counts what it gives out in `done` as it gives it. */
static inline int sg_reader_read(sg_reader* r, uint8_t* to, int64_t n, int64_t* got) {
    if (r->placed) return sg_sys_read_at(r->fd, to, n, r->done + (r->len - r->at), got);
    return sg_sys_read(r->fd, to, n, got);
}
static int sg_reader_fill(sg_reader* r) {
    if (sg_in_after_fill(r)) return 0;
#if defined(_WIN32)
    if (r->fill) return sg_lap_settle(r);
#endif
    if (r == &sg_stdin) {
        if (sg_in_terminal < 0) sg_in_terminal = sg_sys_terminal(0);
        if (sg_in_terminal) sg_out_flush();
    }
    int64_t got = 0;
    int code = sg_reader_read(r, r->block, 65536, &got);
    if (code) return code;
    r->at = 0;
    r->len = got;
    if (got == 0) r->ended = true;
    return 0;
}
/* The next line into `line`, without its `\n` or `\r\n`: 0 with `*more` false at the end,
   the code the system gave, or -1 with `*bad` where the line is not UTF-8. With `now`, the line
   is read only if the block holds all of it, or the end was met: otherwise -2, and nothing of
   the reader is used (the async read done in place, see `ASYNC_IO_RUNTIME`). */
/* The next line into `line`, without its `\n` or `\r\n`; with `text`, checked to be UTF-8 (-1 and
   `bad` when it is not), otherwise its bytes as they are (`readLineBytes`, choice 1840). */
static int sg_read_line_any(sg_reader* r, sg_string* line, bool* more, int64_t* bad, bool now, bool text) {
#if SG_NET
    if (r->sock) return sg_sock_line(r, line, more, bad, now, text);
#endif
    line->len = 0;
    int64_t start = r->done;
    bool any = false;
    /* The line lies whole in the block, from `first`: it is checked with the block. */
    int64_t first = -1;
    for (;;) {
        if (r->at == r->len) {
            if (r->ended) break;
            if (now) return -2;
            int code = sg_reader_fill(r);
            if (code) return code;
            continue;
        }
        const uint8_t* from = r->block + r->at;
        const uint8_t* end = memchr(from, '\n', (size_t)(r->len - r->at));
        if (now && !end) return -2;
        if (end && !any) first = r->at;
        any = true;
        int64_t n = end ? end - from + 1 : r->len - r->at;
        sg_put(line, from, n);
        r->at += n;
        r->done += n;
        if (end) break;
    }
    *more = any;
    if (!any) return 0;
    if (line->len > 0 && line->ptr[line->len - 1] == '\n') {
        line->len--;
        if (line->len > 0 && line->ptr[line->len - 1] == '\r') line->len--;
    }
    if (!text) return 0;
    int64_t at = first >= 0 ? sg_block_bad(r, first, first + line->len) : sg_utf8_bad(line->ptr, line->len);
    if (at >= 0) { line->len = 0; *bad = start + at; return -1; }
    return 0;
}
static inline int sg_read_line_at(sg_reader* r, sg_string* line, bool* more, int64_t* bad, bool now) { return sg_read_line_any(r, line, more, bad, now, true); }
static inline int sg_read_line(sg_reader* r, sg_string* line, bool* more, int64_t* bad) { return sg_read_line_at(r, line, more, bad, false); }
/* What is left. */
static int sg_read_rest(sg_reader* r, sg_string* text) {
    *text = SG_LIT("", 0);
#if SG_NET
    if (r->sock) {
        int64_t n = sg_sock_wait(r, SG_NEED_TEXT, 0, false);
        if (n < 0) return (int)n;
        sg_put(text, r->block + r->at, n);
        r->at += n;
        r->done += n;
        return 0;
    }
#endif
    for (;;) {
        if (r->at < r->len) {
            sg_put(text, r->block + r->at, r->len - r->at);
            r->done += r->len - r->at;
            r->at = r->len;
        }
        if (r->ended) return 0;
        int code = sg_reader_fill(r);
        if (code) { sg_drop_string(text); *text = SG_LIT("", 0); return code; }
    }
}
/* Bytes into `to`, as many as `len` unless the end comes first; `*got` says how many. What the
   block holds goes first, and a rest of 64 KB or more is read straight into `to`. */
static int sg_read_bytes(sg_reader* r, uint8_t* to, int64_t len, int64_t* got) {
    int64_t n = 0;
    int code = 0;
    r->checked = r->done;
#if SG_NET
    /* A connection: what the block holds first, the rest received straight into `to`. A read
       done in place by an async call (see `sg_reader_net`) finds all of it in the block. */
    if (r->sock) {
        if (r->too_long) return SG_LINE_TOO_LONG;
        n = r->len - r->at < len ? r->len - r->at : len;
        if (n > 0) memcpy(to, r->block + r->at, (size_t)n);
        r->at += n;
        while (n < len && !r->ended) {
            int64_t put = 0;
            if ((code = sg_net_recv(r->sock, to + n, len - n, &put, r->own))) break;
            if (put == 0) r->ended = true;
            n += put;
        }
        r->done += n;
        *got = n;
        return code;
    }
#endif
    while (n < len) {
        if (r->at < r->len) {
            int64_t take = r->len - r->at < len - n ? r->len - r->at : len - n;
            memcpy(to + n, r->block + r->at, (size_t)take);
            r->at += take;
            r->done += take;
            n += take;
            continue;
        }
        if (r->ended) break;
        /* `n < 0` never holds; it tells GCC so, which otherwise takes the read straight into `to`
           below to overflow a small buffer (`-Wstringop-overflow`). */
        if (n < 0 || len - n < 65536 || sg_in_after_fill(r) || SG_FILL_OUT(r)) {
            code = sg_reader_fill(r);
            if (code) break;
            continue;
        }
        if (r == &sg_stdin) {
            if (sg_in_terminal < 0) sg_in_terminal = sg_sys_terminal(0);
            if (sg_in_terminal) sg_out_flush();
        }
        int64_t put = 0;
        if ((code = sg_reader_read(r, to + n, len - n, &put))) break;
        if (put == 0) { r->ended = true; break; }
        r->done += put;
        n += put;
    }
    *got = n;
    return code;
}
/* `readSome`: what the block holds, or, when it is empty, what one read of the system gives; at
   most `len` bytes, `*got` says how many (0 at the end). */
static int sg_read_some(sg_reader* r, uint8_t* to, int64_t len, int64_t* got) {
    *got = 0;
    r->checked = r->done;
#if SG_NET
    if (r->sock) {
        int64_t n = sg_sock_wait(r, SG_NEED_SOME, len, false);
        if (n < 0) return (int)n;
        if (n > 0) memcpy(to, r->block + r->at, (size_t)n);
        r->at += n;
        r->done += n;
        *got = n;
        return 0;
    }
#endif
    if (len == 0) return 0;
    /* A block as large as the reader's, asked for when the reader's is empty, is read into
       straight, as Rust's `BufReader` does and as the interpreter reads a file: no copy, and the
       reader's own block is never touched, so a pool of workers that read files does not hold one
       more for each. The input keeps its block, which every task shares, as the interpreter's
       does: one read of it gives at most 64 KB in both. */
    if (r != &sg_stdin && r->at == r->len && !r->ended && len >= r->cap && !SG_FILL_OUT(r)) {
        int64_t n = 0;
        int code = sg_reader_read(r, to, len > 0x40000000 ? 0x40000000 : len, &n);
        if (code) return code;
        if (n == 0) r->ended = true;
        r->done += n;
        *got = n;
        return 0;
    }
    if (r->at == r->len && !r->ended) {
        int code = sg_reader_fill(r);
        if (code) return code;
    }
    int64_t n = r->len - r->at < len ? r->len - r->at : len;
    if (n > 0) memcpy(to, r->block + r->at, (size_t)n);
    r->at += n;
    r->done += n;
    *got = n;
    return 0;
}
/* The most `fill` lets the block hold: the longest line of the reader of a connection, 64 KB for
   a file, the input and the pipe of another program (1736). */
#define SG_FILL_LIMIT(r) ((r)->sock && !(r)->own ? (r)->limit : 65536)
/* Why `fill` cannot read more: after a line too long, every read fails; a block that holds its
   limit is `TooLong`, until `consume` gives out of it. */
static inline int sg_reader_full(const sg_reader* r) {
    if (r->too_long) return SG_LINE_TOO_LONG;
    return r->len - r->at >= SG_FILL_LIMIT(r) ? SG_TOO_LONG : 0;
}
/* `fill`: one more read of the system, behind what the block holds, which keeps its place for
   `buffered`; `*more` is false at the end. What a thread of input and output read into the block
   meanwhile counts as the read. What was given out leaves the block first. */
static int sg_reader_more(sg_reader* r, bool* more) {
    *more = false;
    int64_t end = r->done + (r->len - r->at);
#if defined(_WIN32)
    if (r->fill) {
        int code = sg_lap_settle(r);
        if (code) return code;
    }
#endif
    (void)sg_in_after_fill(r);
    if (r->done + (r->len - r->at) > end) { *more = true; return 0; }
    if (r->ended) return 0;
    int code = sg_reader_full(r);
    if (code) return code;
#if SG_NET
    if (r->sock) {
        if ((code = sg_sock_fill(r))) return code;
        *more = !r->ended;
        return 0;
    }
#endif
    if (r->at > 0) {
        memmove(r->block, r->block + r->at, (size_t)(r->len - r->at));
        r->len -= r->at;
        r->at = 0;
    }
    if (r == &sg_stdin) {
        if (sg_in_terminal < 0) sg_in_terminal = sg_sys_terminal(0);
        if (sg_in_terminal) sg_out_flush();
    }
    int64_t got = 0;
    if ((code = sg_reader_read(r, r->block + r->len, r->cap - r->len, &got))) return code;
    if (got == 0) r->ended = true;
    r->len += got;
    *more = got > 0;
    return 0;
}
/* `consume(n)`: the first `n` bytes of the block are given out. A read that takes bytes lets go
   of what is known to be UTF-8, as `readBytes` does. */
static void sg_reader_consume(sg_reader* r, int64_t n, const char* loc) {
    int64_t held = r->len - r->at;
    if (n < 0 || n > held) {
        sg_panicf(loc, "`consume(%lld)` gives out more than the reader holds: it holds %lld byte(s)\n  `buffered().length()` is what it holds", (long long)n, (long long)held);
    }
    r->at += n;
    r->done += n;
    r->checked = r->done;
}
/* A folder opens, but cannot be read: it is told at once. */
#if defined(_WIN32)
static int sg_open_reader(sg_str path, sg_reader* out) {
    int fd = 0;
    int code = sg_sys_open(path, 0, &fd);
    if (code) return code;
    if (sg_sys_is_folder(fd)) { sg_sys_close(fd); return ERROR_DIRECTORY_NOT_SUPPORTED; }
    uint8_t* block = malloc(65536);
    if (!block) abort();
    *out = (sg_reader){ .block = block, .cap = 65536, .fd = fd };
    return 0;
}
/* `File.openRegular(path)` (1873): only a file of the disk. A folder is told by its attributes
   before it is opened; a device (`NUL`, `COM1`) or a pipe only by its handle (`GetFileType`), so it
   is opened and closed again. */
static int sg_open_regular(sg_str path, sg_reader* out) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    DWORD attributes = GetFileAttributesW(name);
    free(name);
    if (attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_DIRECTORY)) return ERROR_DIRECTORY_NOT_SUPPORTED;
    if ((code = sg_open_reader(path, out))) return code;
    if (GetFileType(sg_handle(out->fd)) != FILE_TYPE_DISK) {
        sg_sys_close(out->fd);
        free(out->block);
        out->block = NULL;
        return SG_NOT_A_FILE;
    }
    return 0;
}
#else
static int sg_open_reader(sg_str path, sg_reader* out) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    struct stat info;
#if defined(__linux__)
    if (sg_nowait) {
        /* 1872: only a file the cache finds is opened here, and only a plain file, so that nothing
           waits and no FIFO is opened (opening one waits for a writer, and would let one go);
           it is looked at first through a descriptor of the path alone. Opened without waiting,
           and looked at again, for a path changed in between. */
        int look = sg_open_cached(name, O_PATH | O_CLOEXEC);
        if (look < 0) { int error = sg_os_error(); free(name); return error; }
        bool plain = fstat(look, &info) == 0 && S_ISREG(info.st_mode);
        close(look);
        if (!plain) { free(name); sg_would_wait = true; return EAGAIN; }
        /* `O_NONBLOCK` keeps a path made a FIFO in between from waiting; on a plain file it does
           nothing (open(2)), so it is left on. A FIFO opened so is read on a thread of input and
           output, where its reads may wait. */
        int fd = sg_open_cached(name, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
        int error = sg_os_error();
        free(name);
        if (fd < 0) return error;
        uint8_t* block = malloc(65536);
        if (!block) abort();
        *out = (sg_reader){ .block = block, .cap = 65536, .fd = fd };
        return 0;
    }
#endif
    int fd = open(name, O_RDONLY | O_CLOEXEC);
    free(name);
    if (fd < 0) return sg_os_error();
    if (fstat(fd, &info) == 0 && S_ISDIR(info.st_mode)) { close(fd); return EISDIR; }
    uint8_t* block = malloc(65536);
    if (!block) abort();
    *out = (sg_reader){ .block = block, .cap = 65536, .fd = fd };
    return 0;
}
/* `File.openRegular(path)` (1873): only a regular file is opened. What the path is is asked
   before, through a descriptor of the path alone on Linux (`O_PATH`, which opens nothing) and with
   `stat` on macOS, so a pipe is never opened and no writer waiting on it is let go; the file is
   opened without waiting (`O_NONBLOCK`, which a regular file does not heed) and looked at again,
   for a path changed in between. On Linux, in an async call, the path is found from the cache
   alone first (`sg_nowait`, 1872). */
static int sg_open_regular(sg_str path, sg_reader* out) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    struct stat info;
#if defined(__linux__)
    int look = sg_nowait ? sg_open_cached(name, O_PATH | O_CLOEXEC) : open(name, O_PATH | O_CLOEXEC);
    if (look < 0) { int error = sg_os_error(); free(name); return error; }
    int looked = fstat(look, &info) == 0 ? 0 : sg_os_error();
    close(look);
    if (looked) { free(name); return looked; }
#else
    if (stat(name, &info) != 0) { int error = sg_os_error(); free(name); return error; }
#endif
    if (!S_ISREG(info.st_mode)) { free(name); return S_ISDIR(info.st_mode) ? EISDIR : SG_NOT_A_FILE; }
    int flags = O_RDONLY | O_CLOEXEC | O_NONBLOCK | O_NOCTTY;
#if defined(__linux__)
    int fd = sg_nowait ? sg_open_cached(name, flags) : open(name, flags);
#else
    int fd = open(name, flags);
#endif
    int error = sg_os_error();
    free(name);
    if (fd < 0) return error;
    int again = fstat(fd, &info) == 0 ? 0 : sg_os_error();
    if (again || !S_ISREG(info.st_mode)) {
        close(fd);
        return again ? again : S_ISDIR(info.st_mode) ? EISDIR : SG_NOT_A_FILE;
    }
    uint8_t* block = malloc(65536);
    if (!block) abort();
    *out = (sg_reader){ .block = block, .cap = 65536, .fd = fd };
    return 0;
}
#endif
/* The reader of a pipe closes it and frees the socket it reads it through. */
#if SG_NET
static inline void sg_net_close(int fd);
#endif
static inline void sg_drop_owned_sock(sg_reader* r) {
#if SG_NET
    sg_net_close(r->fd);
#else
    sg_sys_close(r->fd);
#endif
    free(r->sock);
}
static inline void sg_drop_reader(sg_reader* r) {
    if (!r->block) return;
#if defined(_WIN32)
    sg_lap_end(r);
#endif
    if (r->own) sg_drop_owned_sock(r);
    else if (!r->sock) sg_sys_close(r->fd);
    free(r->block);
    r->block = NULL;
}
static inline sg_reader sg_move_reader(sg_reader* r) { sg_reader out = *r; r->block = NULL; return out; }
/* `reader.lines()`: where it reads from, and whether it has met the end or an error. */
typedef struct { sg_reader* r; bool done; const char* loc; } sg_read_lines;

/* A file written through a block of 64 KB, or the output and the standard error (`std` 1 and
   2): the output through the block `print` writes into (`sg_out_bytes`), the standard error
   through C's `stderr` after that block is given on, so that they keep their order with `print`.
   `failed`: the first error, which every later call gives again. A writer that was moved or
   closed has `fd` -1. `pipe`: the input of another program, written without the signal of a
   pipe nobody reads (see `sg_write_pipe`). `append`: `File.openAppend` opened it, so every write
   goes to the end, and it cannot seek. `both`: a file opened to be read too (`File.openUpdate`,
   `File.openTemp`), which `openReader` gives a reader of (2074). */
typedef struct { int fd; int std; int failed; sg_string buf; int pipe; int append; int both; } sg_writer;
static sg_writer sg_stdout __attribute__((unused)) = { 1, 1, 0, { (uint8_t*)"", 0, 0 }, 0, 0, 0 };
static sg_writer sg_stderr __attribute__((unused)) = { 2, 2, 0, { (uint8_t*)"", 0, 0 }, 0, 0, 0 };
/* `isTerminal()` (choice 1901): whether the stream is a terminal, or on Windows a console. A
   connection and the pipe of another program are not; the input is fd 0. On Windows the output
   and the standard error are asked through their handles, which their `fd` does not name. */
static bool __attribute__((unused)) sg_reader_terminal(const sg_reader* r) { return r->sock == NULL && sg_sys_terminal(r->fd); }
static bool __attribute__((unused)) sg_writer_terminal(const sg_writer* w) {
    if (w->pipe || w->fd < 0) return false;
#if defined(_WIN32)
    if (w->std != 0) {
        DWORD mode;
        return GetConsoleMode(GetStdHandle(w->std == 1 ? STD_OUTPUT_HANDLE : STD_ERROR_HANDLE), &mode) != 0;
    }
#endif
    return sg_sys_terminal(w->fd);
}
#if !defined(_WIN32)
static int sg_write_all(int fd, const uint8_t* bytes, int64_t len) {
    while (len > 0) {
        ssize_t put = write(fd, bytes, sg_call_most(len));
        if (put < 0 && errno == EAGAIN) {
            /* A descriptor another made not to block (the end of a terminal is shared by its
               reader, which an async read sets so): this writer waits until there is room. */
            struct pollfd room = { fd, POLLOUT, 0 };
            (void)poll(&room, 1, -1);
            continue;
        }
        if (put < 0) { if (errno == EINTR) continue; return sg_os_error(); }
        /* No byte taken and no error: said as one, where asking again could go on for ever. */
        if (put == 0) return EIO;
        bytes += put;
        len -= put;
    }
    return 0;
}
#endif
/* Writing into a pipe that nobody reads any more gives EPIPE, not the signal that would end the
   program: macOS leaves the signal out for the pipe (`F_SETNOSIGPIPE`, set where the writer is
   made); Linux has the thread hold it back while it writes, and takes away the one it raised.
   Windows has no such signal. */
static int sg_write_pipe(int fd, const uint8_t* bytes, int64_t len) {
#if defined(F_SETNOSIGPIPE) || defined(_WIN32)
    return sg_write_all(fd, bytes, len);
#else
    sigset_t pipe_signal, before, pending;
    sigemptyset(&pipe_signal);
    sigaddset(&pipe_signal, SIGPIPE);
    pthread_sigmask(SIG_BLOCK, &pipe_signal, &before);
    sigpending(&pending);
    bool held = sigismember(&pending, SIGPIPE);
    int code = sg_write_all(fd, bytes, len);
    if (code == EPIPE && !held) {
        sigpending(&pending);
        if (sigismember(&pending, SIGPIPE)) {
            int taken;
            sigwait(&pipe_signal, &taken);
        }
    }
    pthread_sigmask(SIG_SETMASK, &before, NULL);
    return code;
#endif
}
static inline int sg_writer_put(sg_writer* w, const uint8_t* bytes, int64_t len) {
    return w->pipe ? sg_write_pipe(w->fd, bytes, len) : sg_write_all(w->fd, bytes, len);
}
static int sg_writer_out(sg_writer* w) {
    int code = sg_writer_put(w, w->buf.ptr, w->buf.len);
    w->buf.len = 0;
    if (code) w->failed = code;
    return code;
}
/* A writer of a standard stream met a pipe whose reader is gone (choice 2055): the program ends
   as `print` and `printError` end it, by `SIGPIPE` where there is one, at once, since macOS gives
   the signal only after the write has returned `EPIPE` and the end of `main` would leave it out.
   The output on Windows ends the program with 0 as `print` does; the standard error there gives the
   error, as the interpreter's does. A panic that has taken the output is not ended so (1602). */
static int sg_std_ended(int std, int code) {
    if (code != EPIPE || __atomic_load_n(&sg_out_ended, __ATOMIC_ACQUIRE)) return code;
    if (std == 1) {
        sg_out_lock();
        sg_out_failed(EPIPE, false);
    }
#if !defined(_WIN32)
    signal(SIGPIPE, SIG_DFL);
    raise(SIGPIPE);
#endif
    return code;
}
/* A call's bytes to a standard stream: the output's go into its block (`sg_out_bytes`, choice
   1545); the standard error's are written after what the output holds. 0, or the error. */
static int sg_std_write(int std, const void* bytes, int64_t len) {
    if (len <= 0) return 0;
    if (std == 1) return sg_std_ended(1, sg_out_bytes(bytes, len));
    sg_out_flush();
#if defined(_WIN32)
    /* C's `stderr` on Windows takes what a pipe whose reader is gone refuses and says it was
       written; the writer of a pipe or a file writes itself, so that it gets the error, as the
       interpreter's does (2055). No standard error at all takes it and drops it. */
    if (!sg_con_is(2)) {
        HANDLE h = GetStdHandle(STD_ERROR_HANDLE);
        if (h == NULL || h == INVALID_HANDLE_VALUE) return 0;
        fflush(stderr);
        const char* at = (const char*)bytes;
        while (len > 0) {
            DWORD put = 0;
            DWORD part = len > 0x40000000 ? 0x40000000 : (DWORD)len;
            if (!WriteFile(h, at, part, &put, NULL)) {
                DWORD e = GetLastError();
                return e == ERROR_NO_DATA || e == ERROR_BROKEN_PIPE ? EPIPE : EIO;
            }
            at += put;
            len -= put;
        }
        return 0;
    }
#endif
    errno = 0;
    return fwrite(bytes, 1, (size_t)len, stderr) == (size_t)len ? 0 : sg_std_ended(2, sg_os_error());
}
/* After something was put into the block: a standard stream writes it at once, a file when the
   block holds 64 KB. */
static int sg_writer_wrote(sg_writer* w) {
    if (w->failed) { w->buf.len = 0; return w->failed; }
    if (w->std) {
#if SG_COUNT
        /* The block of `Stdout` or `Stderr` lives as long as the process. */
        static bool kept[3];
        if (w->buf.cap > 0 && !kept[w->std]) { kept[w->std] = true; SG_KEPT(1); }
#endif
        int64_t len = w->buf.len;
        w->buf.len = 0;
        int code = sg_std_write(w->std, w->buf.ptr, len);
        if (code) w->failed = code;
        return code;
    }
    return w->buf.len >= 65536 ? sg_writer_out(w) : 0;
}
/* `Stdout` and `Stderr` may be written by several tasks at once: their first error is read and
   kept atomically. */
static inline int sg_failed(sg_writer* w) { return __atomic_load_n(&w->failed, __ATOMIC_RELAXED); }
static inline int sg_fail(sg_writer* w, int code) { __atomic_store_n(&w->failed, code, __ATOMIC_RELAXED); return code; }
/* What one call writes to a standard stream where several tasks run: put together in a block of
   its own (not the writer's, which the tasks share) and written with one call of C, which writes
   it whole. */
static int sg_std_put(sg_writer* w, sg_string* block) {
    int code = sg_failed(w);
    if (!code) {
        code = sg_std_write(w->std, block->ptr, block->len);
        if (code) sg_fail(w, code);
    }
    sg_drop_string(block);
    return code;
}
static int sg_writer_flush(sg_writer* w) {
    if (sg_failed(w)) return sg_failed(w);
    if (w->std == 1) { int code = sg_std_ended(1, sg_out_flushed()); return code ? sg_fail(w, code) : 0; }
    if (w->std) return fflush(stderr) == 0 ? 0 : sg_fail(w, sg_std_ended(2, sg_os_error()));
    return sg_writer_out(w);
}
/* The block goes out and the file is closed; the first error is given. */
static int sg_writer_close(sg_writer* w) {
    int code = w->failed ? w->failed : sg_writer_out(w);
    int closed = sg_sys_close(w->fd);
    if (!code) code = closed;
    w->fd = -1;
    sg_drop_string(&w->buf);
    w->buf = (sg_string){ (uint8_t*)"", 0, 0 };
    return code;
}
/* A writer that ends without `close` writes its block and closes, and the error is lost. */
static void sg_drop_writer_now(sg_writer* w) {
    if (!w->failed) (void)sg_writer_put(w, w->buf.ptr, w->buf.len);
    sg_sys_close(w->fd);
    w->fd = -1;
    sg_drop_string(&w->buf);
    w->buf = (sg_string){ (uint8_t*)"", 0, 0 };
}
#if SG_CLOSING
/* A writer an async task drops is put at the end of the task's list (`sg_task.closing`), and
   the task awaits its closing on a thread of input and output where it was dropped (see
   `sg_closing_run`): the threads of the pool never write a file. */
typedef struct sg_closing { struct sg_closing* next; sg_writer w; } sg_closing;
static void sg_closing_put(sg_writer* w) {
    sg_closing* c = malloc(sizeof *c);
    if (!c) abort();
    c->next = NULL;
    c->w = *w;
    sg_closing** at = (sg_closing**)&sg_job_now->closing;
    while (*at) at = &(*at)->next;
    *at = c;
    w->fd = -1;
    w->buf = (sg_string){ (uint8_t*)"", 0, 0 };
}
/* Writers an async task dropped where its machine does not await their closing: closed here,
   as the task ends. The compiler puts that await after every place a writer can be dropped, so
   this is a net under it. */
static void sg_closing_left(sg_task* job) {
    sg_closing* c = (sg_closing*)job->closing;
    job->closing = NULL;
    while (c) {
        sg_closing* next = c->next;
        sg_drop_writer_now(&c->w);
        free(c);
        c = next;
    }
}
#endif
static inline void sg_drop_writer(sg_writer* w) {
    if (w->fd < 0 || w->std) return;
#if SG_CLOSING
    if (sg_job_now) { sg_closing_put(w); return; }
#endif
    sg_drop_writer_now(w);
}
static inline sg_writer sg_move_writer(sg_writer* w) {
    sg_writer out = *w;
    w->fd = -1;
    w->buf = (sg_string){ (uint8_t*)"", 0, 0 };
    return out;
}
/* The bytes as they are: a standard stream writes them at once, a file puts them into its block,
   or, when they are 64 KB or more, writes the block and then them straight. */
static int sg_writer_bytes(sg_writer* w, const uint8_t* bytes, int64_t len) {
    if (sg_failed(w)) return sg_failed(w);
    if (len == 0) return 0;
    if (w->std) {
        int code = sg_std_write(w->std, bytes, len);
        return code ? sg_fail(w, code) : 0;
    }
    if (len < 65536) {
        sg_put(&w->buf, bytes, len);
        return sg_writer_wrote(w);
    }
    int code = sg_writer_out(w);
    if (code) return code;
    code = sg_writer_put(w, bytes, len);
    if (code) w->failed = code;
    return code;
}
/* A window of bytes, as an item of a `List<read byte[]>` lies in memory: the layout of `iovec`. */
typedef struct { const uint8_t* ptr; int64_t len; } sg_wpiece;
#include <stddef.h>
#if !defined(_WIN32)
#include <sys/uio.h>
#endif
/* The pieces straight into the file, after its block went out: on Linux and macOS with `writev`, up
   to 1,024 pieces a call (`IOV_MAX`) and no more bytes than one call takes (`SG_CALL_MOST`), a piece
   written in part or longer than that going on alone; on Windows, and into the pipe of another
   program, piece by piece. */
static int sg_write_pieces(sg_writer* w, const sg_wpiece* p, int64_t count) {
#if !defined(_WIN32)
    _Static_assert(sizeof(struct iovec) == sizeof(sg_wpiece) && offsetof(struct iovec, iov_base) == offsetof(sg_wpiece, ptr)
        && offsetof(struct iovec, iov_len) == offsetof(sg_wpiece, len), "a piece is laid out as an iovec");
    if (!w->pipe) {
        int64_t at = 0, off = 0;
        while (at < count) {
            if (p[at].len == off) { at++; off = 0; continue; }
            ssize_t put;
            int n = 0;
            if (off == 0) {
                int64_t sum = 0;
                while (n < 1024 && at + n < count && p[at + n].len <= SG_CALL_MOST - sum) sum += p[at + n++].len;
            }
            if (n == 0) put = write(w->fd, p[at].ptr + off, sg_call_most(p[at].len - off));
            else put = writev(w->fd, (const struct iovec*)(const void*)(p + at), n);
            if (put < 0) {
                if (errno == EINTR) continue;
                return sg_os_error();
            }
            if (put == 0) return EIO;
            off += put;
            while (at < count && off >= p[at].len) { off -= p[at].len; at++; }
        }
        return 0;
    }
#endif
    for (int64_t i = 0; i < count; i++) {
        int code = sg_writer_put(w, p[i].ptr, p[i].len);
        if (code) return code;
    }
    return 0;
}
/* `writePieces` (1970): as `writeBytes` of each piece in turn. Pieces that the block has room for are
   copied into it; others go out after the block, with one call of the system where they can. A
   standard stream writes them together, as one call of `write` would. */
static int sg_writer_pieces(sg_writer* w, const sg_wpiece* p, int64_t count) {
    if (sg_failed(w)) return sg_failed(w);
    int64_t total = 0;
    for (int64_t i = 0; i < count; i++) total += p[i].len;
    if (total == 0) return 0;
    if (w->std) {
        sg_string block = SG_LIT("", 0);
        for (int64_t i = 0; i < count; i++) sg_put(&block, p[i].ptr, p[i].len);
        return sg_std_put(w, &block);
    }
    if (w->buf.len + total < 65536) {
        for (int64_t i = 0; i < count; i++) sg_put(&w->buf, p[i].ptr, p[i].len);
        return 0;
    }
    int code = sg_writer_out(w);
    if (code) return code;
    if (total < 65536) {
        for (int64_t i = 0; i < count; i++) sg_put(&w->buf, p[i].ptr, p[i].len);
        return 0;
    }
    code = sg_write_pieces(w, p, count);
    if (code) w->failed = code;
    return code;
}
/* `File.create` (`how` 1) makes or empties the file; `File.openAppend` (2) makes a missing one
   and writes after what it holds; `File.openWrite` (3) makes a missing one and writes from its
   start over what it holds; `File.openUpdate` (4) opens one that is there, to be read too, and
   writes from its start over what it holds (2073). */
static int sg_open_writer(sg_str path, int how, sg_writer* out) {
#if defined(_WIN32)
    int fd = 0;
    int code = sg_sys_open(path, how, &fd);
    if (code) return code;
#else
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int fd = how == 4 ? open(name, O_RDWR | O_CLOEXEC) : open(name, O_WRONLY | O_CREAT | O_CLOEXEC | (how == 1 ? O_TRUNC : how == 2 ? O_APPEND : 0), 0666);
    free(name);
    if (fd < 0) return sg_os_error();
#endif
    *out = (sg_writer){ fd, 0, 0, { (uint8_t*)"", 0, 0 }, 0, how == 2, how == 4 };
    return 0;
}
/* `writer.openReader()` (2074): a reader of the file the writer writes, for a writer whose file
   was opened to be read too; any other is `InvalidInput`. On Linux and macOS it is one more
   descriptor of the same open file; on Windows the file is opened once more through its handle,
   so that a read does not move where the writer writes. It reads at a place of its own
   (`placed`). */
static int sg_writer_reader(sg_writer* w, sg_reader* out) {
    if (!w->both || w->fd < 0) return SG_INVALID_INPUT;
#if defined(_WIN32)
    HANDLE again = ReOpenFile(sg_handle(w->fd), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, 0);
    if (again == INVALID_HANDLE_VALUE) return sg_win_error();
    int fd = (int)(intptr_t)again;
#else
    int fd = fcntl(w->fd, F_DUPFD_CLOEXEC, 3);
    if (fd < 0) return sg_os_error();
#endif
    uint8_t* block = malloc(65536);
    if (!block) abort();
    *out = (sg_reader){ .block = block, .cap = 65536, .fd = fd, .placed = true };
    return 0;
}
/* Where `seek` goes: `kind` is the variant of `SeekFrom` (0 `Start`, 1 `End`, 2 `Current`), and
   `base` where it counts from. A place before the start, or past what a `long` holds, is
   `InvalidInput`. */
static int sg_seek_place(int64_t base, int64_t offset, int64_t* to) {
    if (__builtin_add_overflow(base, offset, to) || *to < 0) return SG_INVALID_INPUT;
    return 0;
}
/* `reader.seek(from)`. Only a file `File.open` opened seeks: not the input of the program,
   nor the reader of a connection or of a pipe (`sock`). The block holds the bytes of the file
   from `done - at` on, so a place inside it is reached without the system; elsewhere the block
   is let go. What is known to be UTF-8 starts again from the place. */
static int sg_reader_seek(sg_reader* r, int kind, int64_t offset, int64_t* at) {
    if (r == &sg_stdin || r->sock) return SG_NOT_SEEKABLE;
    int64_t base = kind == 2 ? r->done : 0;
    if (kind == 1) {
        int code = sg_sys_end(r->fd, &base);
        if (code) return code;
    }
    int64_t to = 0;
    int code = sg_seek_place(base, offset, &to);
    if (code) return code;
    int64_t first = r->done - r->at;
    if (!r->placed && to >= first && to - first <= r->len) {
        r->at = to - first;
    } else {
        code = r->placed ? 0 : sg_sys_seek(r->fd, to);
        if (code) return code;
        r->at = r->len = 0;
    }
    r->ended = false;
    r->done = r->checked = to;
    *at = to;
    return 0;
}
/* `reader.position()` (2075): where the file stands, less what the block still holds. Nothing
   moves. What `seek` cannot move has no place. */
static int sg_reader_position(sg_reader* r, int64_t* at) {
    if (r == &sg_stdin || r->sock) return SG_NOT_SEEKABLE;
    if (r->placed) { *at = r->done; return 0; }
    int64_t file = 0;
    int code = sg_sys_where(r->fd, &file);
    if (code) return code;
    *at = file - (r->len - r->at);
    return 0;
}
/* `writer.seek(from)`: what the block holds is written first. `Stdout`, `Stderr`, the input of
   another program and a writer that writes at the end are `NotSeekable`. */
static int sg_writer_seek(sg_writer* w, int kind, int64_t offset, int64_t* at) {
    if (w->std || w->pipe || w->append) return SG_NOT_SEEKABLE;
    if (w->failed) return w->failed;
    int code = w->buf.len > 0 ? sg_writer_out(w) : 0;
    if (code) return code;
    int64_t base = 0;
    if (kind == 1) code = sg_sys_end(w->fd, &base);
    else if (kind == 2) code = sg_sys_where(w->fd, &base);
    if (code) return code;
    int64_t to = 0;
    code = sg_seek_place(base, offset, &to);
    if (code) return code;
    code = sg_sys_seek(w->fd, to);
    if (code) return code;
    *at = to;
    return 0;
}
/* `writer.position()` (2075): where the file stands, and what the block holds beyond it. Nothing
   is written. */
static int sg_writer_position(sg_writer* w, int64_t* at) {
    if (w->std || w->pipe || w->append) return SG_NOT_SEEKABLE;
    if (w->failed) return w->failed;
    int64_t file = 0;
    int code = sg_sys_where(w->fd, &file);
    if (code) return code;
    *at = file + w->buf.len;
    return 0;
}
/* `writer.syncData()` (`data`) and `writer.sync()`: the block is written, then the system puts the
   file on the disk. A standard stream and the input of another program are written and are
   `InvalidInput`. A sync that failed is the writer's error from then on: the system may have let
   go of what it could not write, and a later sync that succeeded would not mean it is there. */
static int sg_writer_sync(sg_writer* w, bool data) {
    if (sg_failed(w)) return sg_failed(w);
    if (w->std || w->pipe) {
        int code = sg_writer_flush(w);
        return code ? code : SG_INVALID_INPUT;
    }
    int code = w->buf.len > 0 ? sg_writer_out(w) : 0;
    if (code) return code;
    code = sg_sys_sync(w->fd, data);
    if (code) w->failed = code;
    return code;
}
/* `writer.setLength(n)`: the block is written, then the file is cut to `n` bytes or made longer
   with zeros. A standard stream and the input of another program are `NotSeekable`. */
static int sg_writer_set_length(sg_writer* w, int64_t n) {
    if (w->std || w->pipe) return SG_NOT_SEEKABLE;
    if (w->failed) return w->failed;
    if (n < 0) return SG_INVALID_INPUT;
    int code = w->buf.len > 0 ? sg_writer_out(w) : 0;
    if (code) return code;
    return sg_sys_set_length(w->fd, n);
}
/* `stream.lock()` and the others (1979). The input of the program, a standard stream and the pipe
   of another program are `NotAFile`. A writer writes what its block holds before it lets its lock
   go (1985); the lock goes also when that fails, and the error is given. */
static int sg_reader_lock(sg_reader* r, int kind) {
    if (r == &sg_stdin || r->sock) return SG_NOT_A_FILE;
    return sg_sys_lock(r->fd, kind);
}
static int sg_writer_lock(sg_writer* w, int kind) {
    if (w->std || w->pipe) return SG_NOT_A_FILE;
    if (kind != 4) return sg_sys_lock(w->fd, kind);
    int code = sg_writer_flush(w);
    int unlocked = sg_sys_lock(w->fd, 4);
    return code ? code : unlocked;
}
