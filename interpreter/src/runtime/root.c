/* A path under a root is not handed to the system as a text counted from the folder the program
   works in: it is found from the handle of the root. Where the system can find it so itself and
   refuse a way out, it does, in one call: `openat2` with `RESOLVE_BENEATH` on Linux; on macOS
   `O_NOFOLLOW_ANY`, which refuses every link, for a path without `..`. Otherwise the path is
   walked part by part (`sg_root_reach`): each folder on the way is opened by its name in the one
   before it, a link not followed; a link is read and its parts put in front of what is left of
   the path; `..` goes back to the folder the walk came through, and what the system says is above
   a folder is taken only when it is that very folder. A link that starts at the root of the
   system, and a `..` with no folder left to go back to, are SG_OUTSIDE_ROOT. The walk gives the folder that holds the last part and
   the name of that part, and the call is made on the name without following a link, so a name
   changed to a link in between is an error and not a way out. */
#define SG_ROOT_LINKS 40
/* The path is to be walked: the system has no quick way, or met a link. */
#define SG_ROOT_WALK (-100)
#if !defined(_WIN32)
#include <dirent.h>
/* A folder opened only to find names in it needs no right to list it. */
#if defined(__linux__)
#define SG_ROOT_LOOK (O_PATH | O_DIRECTORY)
#elif defined(O_SEARCH)
#define SG_ROOT_LOOK O_SEARCH
#else
#define SG_ROOT_LOOK (O_RDONLY | O_DIRECTORY)
#endif
static int sg_root_openat(int dir, const char* name, int flags) {
    for (;;) {
        int fd = openat(dir, name, flags | O_CLOEXEC, 0666);
        if (fd >= 0 || errno != EINTR) {
#if !defined(__linux__) && defined(O_SEARCH)
            /* A macOS that does not know `O_SEARCH` opens the folder to be read. */
            if (fd < 0 && errno == EINVAL && (flags & O_SEARCH) == O_SEARCH) { flags = (flags & ~O_SEARCH) | O_RDONLY | O_DIRECTORY; continue; }
#endif
            return fd;
        }
    }
}
static inline void sg_root_done(int root, int dir) { if (dir != root) close(dir); }
/* Whether the path has no `..` part. */
static bool sg_root_plain(const char* path) {
    for (const char* p = path; *p;) {
        const char* end = p;
        while (*end && *end != '/') end++;
        if (end - p == 2 && p[0] == '.' && p[1] == '.') return false;
        p = *end ? end + 1 : end;
    }
    return true;
}
/* A folder the walk went into: where its name starts among the names, and, once a `..` may come,
   which folder of the system it was. */
typedef struct { size_t name; dev_t dev; ino_t ino; bool known; } sg_root_step;
/* Walks the path, ended by a zero, under the root. Gives 0, the folder that holds its last part
   in `*dir` (given back with `sg_root_done`) and the name of that part in `*leaf`, a block of
   `malloc`: no link when `follow` is set and the name is there. An empty name: the path is the
   folder `*dir` itself.
   `..` goes back to the folder the walk came through. The system is asked for what is above the
   folder at hand, and the answer is taken only when it is the very folder the walk went into
   before (the same device and file number, kept for a path with a `..` in it): one step, however
   deep the walk is. A folder moved in between makes the answer another; the names are then
   walked again from the root. The system is never trusted to say what is above. */
static int sg_root_reach(int root, const char* path, bool follow, int* dir, char** leaf) {
    size_t len = strlen(path);
    char* rest = malloc(len + 1);
    if (!rest) abort();
    memcpy(rest, path, len + 1);
    size_t at = 0;
    /* The names of the folders gone into, each ended by a zero, and what is kept of each. */
    char* names = NULL;
    size_t names_len = 0, names_cap = 0;
    sg_root_step* steps = NULL;
    size_t depth = 0, steps_cap = 0;
    bool told = !sg_root_plain(path);
    int cur = root, links = 0, code = 0;
    char* name = NULL;
    for (;;) {
        while (rest[at] == '/') at++;
        if (!rest[at]) { name = calloc(1, 1); if (!name) abort(); break; }
        size_t end = at;
        while (rest[end] && rest[end] != '/') end++;
        size_t after = end;
        while (rest[after] == '/') after++;
        bool last = rest[after] == 0;
        size_t n = end - at;
        if (n == 1 && rest[at] == '.') { at = after; continue; }
        if (n == 2 && rest[at] == '.' && rest[at + 1] == '.') {
            if (depth == 0) { code = SG_OUTSIDE_ROOT; break; }
            depth--;
            names_len = steps[depth].name;
            at = after;
            if (depth == 0) { sg_root_done(root, cur); cur = root; continue; }
            if (steps[depth - 1].known) {
                int up = sg_root_openat(cur, "..", SG_ROOT_LOOK | O_NOFOLLOW);
                struct stat seen;
                if (up >= 0 && fstat(up, &seen) == 0 && seen.st_dev == steps[depth - 1].dev && seen.st_ino == steps[depth - 1].ino) {
                    sg_root_done(root, cur);
                    cur = up;
                    continue;
                }
                if (up >= 0) close(up);
            }
            /* From the root again, by the names, and from here on each folder is kept. */
            told = true;
            sg_root_done(root, cur);
            cur = root;
            for (size_t i = 0; i < depth; i++) {
                int fd = sg_root_openat(cur, names + steps[i].name, SG_ROOT_LOOK | O_NOFOLLOW);
                if (fd < 0) { code = sg_os_error(); break; }
                sg_root_done(root, cur);
                cur = fd;
                struct stat seen;
                steps[i].known = fstat(fd, &seen) == 0;
                if (steps[i].known) { steps[i].dev = seen.st_dev; steps[i].ino = seen.st_ino; }
            }
            if (code) break;
            continue;
        }
        name = malloc(n + 1);
        if (!name) abort();
        memcpy(name, rest + at, n);
        name[n] = 0;
        if (last && !follow) break;
        if (!last) {
            /* Most parts on the way are folders: one call finds it out and opens it. */
            int fd = sg_root_openat(cur, name, SG_ROOT_LOOK | O_NOFOLLOW);
            if (fd >= 0) {
                sg_root_done(root, cur);
                cur = fd;
                if (names_len + n + 1 > names_cap) {
                    names_cap = (names_len + n + 1) * 2;
                    names = realloc(names, names_cap);
                    if (!names) abort();
                }
                if (depth == steps_cap) {
                    steps_cap = steps_cap ? steps_cap * 2 : 16;
                    steps = realloc(steps, steps_cap * sizeof *steps);
                    if (!steps) abort();
                }
                steps[depth] = (sg_root_step){ .name = names_len };
                if (told) {
                    struct stat seen;
                    steps[depth].known = fstat(fd, &seen) == 0;
                    if (steps[depth].known) { steps[depth].dev = seen.st_dev; steps[depth].ino = seen.st_ino; }
                }
                depth++;
                memcpy(names + names_len, name, n + 1);
                names_len += n + 1;
                free(name);
                name = NULL;
                at = after;
                continue;
            }
            if (errno != ENOTDIR && errno != ELOOP && errno != EMLINK) { code = sg_os_error(); break; }
        }
        char target[4097];
        ssize_t held = readlinkat(cur, name, target, sizeof target);
        if (held >= 0) {
            free(name);
            name = NULL;
            if (++links > SG_ROOT_LINKS) { code = ELOOP; break; }
            if (held == 0) { code = ENOENT; break; }
            if (held == (ssize_t)sizeof target) { code = ENAMETOOLONG; break; }
            if (target[0] == '/') { code = SG_OUTSIDE_ROOT; break; }
            size_t tail = strlen(rest + after);
            char* next = malloc((size_t)held + 1 + tail + 1);
            if (!next) abort();
            memcpy(next, target, (size_t)held);
            next[held] = '/';
            memcpy(next + held + 1, rest + after, tail + 1);
            free(rest);
            rest = next;
            at = 0;
            continue;
        }
        /* There, and no link: the last part, or a file where a folder was to be. A last part
           that is not there: the call says so, or makes it. */
        if (errno == EINVAL && last) break;
        if (errno == EINVAL) { code = ENOTDIR; break; }
        if (errno == ENOENT && last) break;
        code = sg_os_error();
        break;
    }
    free(rest);
    free(names);
    free(steps);
    if (code) {
        free(name);
        sg_root_done(root, cur);
        return code;
    }
    *dir = cur;
    *leaf = name;
    return 0;
}
/* The path opened by the system itself where it can keep it under the root: 0 and the descriptor,
   the code of the system, SG_OUTSIDE_ROOT, or SG_ROOT_WALK. A program built with
   `-DSG_ROOT_WALK_ONLY` always walks, which is how the tests run the walk on every system. */
#if defined(SG_ROOT_WALK_ONLY)
static int sg_root_quick(int root, const char* path, int flags, int* fd) {
    (void)root; (void)path; (void)flags; (void)fd;
    return SG_ROOT_WALK;
}
#elif defined(__linux__) && defined(SYS_openat2)
#ifndef RESOLVE_BENEATH
#define RESOLVE_BENEATH 0x08
#endif
static int sg_root_no_openat2 = 0;
static int sg_root_quick(int root, const char* path, int flags, int* fd) {
    if (__atomic_load_n(&sg_root_no_openat2, __ATOMIC_RELAXED)) return SG_ROOT_WALK;
    struct { uint64_t flags, mode, resolve; } how = { (uint64_t)(flags | O_CLOEXEC), (flags & O_CREAT) ? 0666 : 0, RESOLVE_BENEATH | (sg_nowait ? RESOLVE_CACHED : 0) };
    for (int tries = 0; tries < 4;) {
        int got = (int)syscall(SYS_openat2, root, path, &how, sizeof how);
        if (got >= 0) { *fd = got; return 0; }
        if (errno == EINTR) continue;
        /* A folder renamed on the way while it was walked: asked again, then walked. */
        if (errno == EAGAIN) {
            if (sg_nowait) { sg_would_wait = true; return EAGAIN; }
            tries++;
            continue;
        }
        if (errno == EXDEV) return SG_OUTSIDE_ROOT;
        if (errno == ENOSYS) { __atomic_store_n(&sg_root_no_openat2, 1, __ATOMIC_RELAXED); return SG_ROOT_WALK; }
        /* A filter of system calls that refuses it: the walk gives the answer. */
        if (errno == EPERM || errno == EINVAL || errno == E2BIG || errno == EOPNOTSUPP) return SG_ROOT_WALK;
        /* A path longer than the system takes in one piece is walked, part by part. */
        if (errno == ENAMETOOLONG) return SG_ROOT_WALK;
        return sg_os_error();
    }
    return SG_ROOT_WALK;
}
#elif defined(O_NOFOLLOW_ANY)
static int sg_root_quick(int root, const char* path, int flags, int* fd) {
    if (!sg_root_plain(path)) return SG_ROOT_WALK;
    int got = sg_root_openat(root, path, flags | O_NOFOLLOW_ANY);
    if (got >= 0) { *fd = got; return 0; }
    /* A link on the way, a system that does not know the flag, or a path longer than the system
       takes in one piece. */
    if (errno == ELOOP || errno == EINVAL || errno == ENAMETOOLONG) return SG_ROOT_WALK;
    return sg_os_error();
}
#else
static int sg_root_quick(int root, const char* path, int flags, int* fd) {
    (void)root; (void)path; (void)flags; (void)fd;
    return SG_ROOT_WALK;
}
#endif
/* The walk waits for the disk: in a call tried on the task's own thread (1872) it is not made. */
static inline bool sg_root_would_wait(void) {
#if defined(__linux__)
    if (sg_nowait) { sg_would_wait = true; return true; }
#endif
    return false;
}
/* The path under the root opened with `flags`, a link at its end followed inside the root. A path
   that is the folder of the walk itself opens it when `folder` is set, and is EISDIR otherwise. */
static int sg_root_fd(int root, const char* path, int flags, bool folder, int* fd) {
    int code = sg_root_quick(root, path, flags, fd);
    if (code != SG_ROOT_WALK) return code;
    if (sg_root_would_wait()) return EAGAIN;
    for (int tries = 0;; tries++) {
        int dir = -1;
        char* leaf = NULL;
        code = sg_root_reach(root, path, true, &dir, &leaf);
        if (code) return code;
        if (!leaf[0] && !folder) code = EISDIR;
        else {
            int got = sg_root_openat(dir, leaf[0] ? leaf : ".", flags | O_NOFOLLOW);
            if (got < 0) code = sg_os_error();
            else *fd = got;
        }
        free(leaf);
        sg_root_done(root, dir);
        /* The name was changed to a link in between: walked again, a few times. */
        if ((code == ELOOP || code == EMLINK) && tries < 3) continue;
        return code;
    }
}
/* What the system says of the path under the root, a link at its end followed or not. */
static int sg_root_look(int root, const char* path, bool follow, struct stat* info) {
#if defined(__linux__) && !defined(SG_ROOT_WALK_ONLY)
    int fd = -1;
    int code = sg_root_quick(root, path, O_PATH | (follow ? 0 : O_NOFOLLOW), &fd);
    if (code == 0) {
        code = fstat(fd, info) == 0 ? 0 : sg_os_error();
        close(fd);
        return code;
    }
    if (code != SG_ROOT_WALK) return code;
    if (sg_root_would_wait()) return EAGAIN;
#elif defined(AT_SYMLINK_NOFOLLOW_ANY) && !defined(SG_ROOT_WALK_ONLY)
    if (follow && sg_root_plain(path)) {
        /* No link on the way was followed; a link at the end is told as itself, and is walked. */
        if (fstatat(root, path, info, AT_SYMLINK_NOFOLLOW_ANY) == 0) {
            if (!S_ISLNK(info->st_mode)) return 0;
        } else if (errno != ELOOP && errno != EINVAL && errno != ENAMETOOLONG) {
            return sg_os_error();
        }
    }
#endif
    for (int tries = 0;; tries++) {
        int dir = -1;
        char* leaf = NULL;
        int walked = sg_root_reach(root, path, follow, &dir, &leaf);
        if (walked) return walked;
        if (fstatat(dir, leaf[0] ? leaf : ".", info, AT_SYMLINK_NOFOLLOW) != 0) walked = sg_os_error();
        free(leaf);
        sg_root_done(root, dir);
        /* The name was changed to a link after the walk found it none: walked again, a few
           times, so that a link is never told as what it leads to. */
        if (!walked && follow && S_ISLNK(info->st_mode)) {
            if (tries < 3) continue;
            return ELOOP;
        }
        return walked;
    }
}
/* `System.rootOpen`: the folder as a root. With no root (-1) the path is found as any path is, a
   link followed. */
static int sg_root_open(int64_t root, sg_str path, int64_t* out) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int fd = -1;
    if (root < 0) {
        fd = sg_root_openat(AT_FDCWD, name, SG_ROOT_LOOK);
        if (fd < 0) code = sg_os_error();
    } else {
        code = sg_root_fd((int)root, name, SG_ROOT_LOOK, true, &fd);
    }
    free(name);
    if (code) return code;
    *out = fd;
    return 0;
}
/* `System.rootReader`: with `regular`, only a regular file is opened, asked before it is, so that
   a pipe is never opened and no writer that waits on it is let go; opened without waiting and
   looked at again, as `File.openRegular` does (1873). In a call tried on the task's own thread
   only a regular file is opened at all, as `File.openAsync` does. */
static int sg_root_reader(int64_t root, sg_str path, bool regular, sg_reader* out) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    struct stat info;
    bool asked = regular;
#if defined(__linux__)
    asked = asked || sg_nowait;
#endif
    if (asked) {
        code = sg_root_look((int)root, name, true, &info);
        if (!code && !S_ISREG(info.st_mode)) {
            if (regular) code = S_ISDIR(info.st_mode) ? EISDIR : SG_NOT_A_FILE;
            else if (S_ISDIR(info.st_mode)) code = EISDIR;
            else { (void)sg_root_would_wait(); code = EAGAIN; }
        }
    }
    int fd = -1;
    if (!code) code = sg_root_fd((int)root, name, O_RDONLY | (asked ? O_NONBLOCK | O_NOCTTY : 0), false, &fd);
    free(name);
    if (code) return code;
    if (fstat(fd, &info) != 0) { code = sg_os_error(); close(fd); return code; }
    if (S_ISDIR(info.st_mode)) { close(fd); return EISDIR; }
    if (asked && !S_ISREG(info.st_mode)) {
        close(fd);
        if (regular) return SG_NOT_A_FILE;
        (void)sg_root_would_wait();
        return EAGAIN;
    }
    uint8_t* block = malloc(65536);
    if (!block) abort();
    *out = (sg_reader){ .block = block, .cap = 65536, .fd = fd };
    return 0;
}
/* `System.rootWriter`: `how` as `sg_open_writer` takes it, 1 to 3. */
static int sg_root_writer(int64_t root, sg_str path, int how, sg_writer* out) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int fd = -1;
    code = sg_root_fd((int)root, name, O_WRONLY | O_CREAT | (how == 1 ? O_TRUNC : how == 2 ? O_APPEND : 0), false, &fd);
    free(name);
    if (code) return code;
    *out = (sg_writer){ fd, 0, 0, { (uint8_t*)"", 0, 0 }, 0, how == 2, 0 };
    return 0;
}
/* `System.rootStatus`: the fields of `sg_fs_status`, or of `sg_fs_link_status` without `follow`. */
static int sg_root_status(int64_t root, sg_str path, bool follow, int64_t* fields) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    struct stat info;
    code = sg_root_look((int)root, name, follow, &info);
    free(name);
    if (code) return code;
    sg_fs_fields(&info, fields);
    return 0;
}
/* `System.rootList`: the names in the folder under the root. */
static int sg_root_list(int64_t root, sg_str path, sg_fs_entry** out, int64_t* count) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int fd = -1;
    code = sg_root_fd((int)root, name, O_RDONLY | O_DIRECTORY, true, &fd);
    free(name);
    if (code) return code;
    DIR* folder = fdopendir(fd);
    if (!folder) { code = sg_os_error(); close(fd); return code; }
    return sg_fs_list_of(folder, out, count);
}
/* `System.rootMake` and `System.rootRemove`: made and removed by the name in the folder the walk
   reached; a link at the end of the path is not followed. */
static int sg_root_mkdir(int64_t root, sg_str path) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int dir = -1;
    char* leaf = NULL;
    code = sg_root_reach((int)root, name, false, &dir, &leaf);
    free(name);
    if (code) return code;
    if (!leaf[0]) code = EEXIST;
    else if (mkdirat(dir, leaf, 0777) != 0) code = sg_os_error();
    free(leaf);
    sg_root_done((int)root, dir);
    return code;
}
static int sg_root_remove(int64_t root, sg_str path, bool folder) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int dir = -1;
    char* leaf = NULL;
    code = sg_root_reach((int)root, name, false, &dir, &leaf);
    free(name);
    if (code) return code;
    if (!leaf[0]) code = folder ? SG_INVALID_INPUT : EISDIR;
    else if (unlinkat(dir, leaf, folder ? AT_REMOVEDIR : 0) != 0) {
        code = sg_os_error();
        /* A folder removed as a file is EISDIR on every system (macOS says EPERM). */
        struct stat info;
        if (!folder && (code == EPERM || code == EISDIR) && fstatat(dir, leaf, &info, AT_SYMLINK_NOFOLLOW) == 0 && S_ISDIR(info.st_mode)) code = EISDIR;
    }
    free(leaf);
    sg_root_done((int)root, dir);
    return code;
}
static void sg_root_close(int64_t root) { if (root >= 0) close((int)root); }
#else
/* On Windows every part is opened by its name in the folder before it (`NtCreateFile` with the
   handle of that folder), without following a point that stands for another name
   (`FILE_OPEN_REPARSE_POINT`). A symbolic link is read: one that says where it leads from its own
   folder is walked on, one that names a place from a drive or from the root of the system is
   SG_OUTSIDE_ROOT, and so is a junction, which always names such a place. A point that only marks
   a file kept by a service is opened as the system opens it, and taken only when it is the file the
   walk found (choice 2643). */
#include <winternl.h>
#pragma comment(lib, "ntdll")
#ifndef FILE_OPEN
#define FILE_OPEN 0x00000001
#define FILE_CREATE 0x00000002
#define FILE_OPEN_IF 0x00000003
#define FILE_OVERWRITE_IF 0x00000005
#define FILE_DIRECTORY_FILE 0x00000001
#define FILE_SYNCHRONOUS_IO_NONALERT 0x00000020
#define FILE_NON_DIRECTORY_FILE 0x00000040
#define FILE_OPEN_FOR_BACKUP_INTENT 0x00004000
#define FILE_OPEN_REPARSE_POINT 0x00200000
#endif
#ifndef OBJ_CASE_INSENSITIVE
#define OBJ_CASE_INSENSITIVE 0x00000040
#endif
#define SG_ROOT_SYNC (FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_FOR_BACKUP_INTENT)
#define SG_ROOT_FOLDER (FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE)
/* Links that never end, as Windows says it. */
#define SG_ROOT_LOOP ERROR_CANT_RESOLVE_FILENAME
static int sg_root_nt_code(NTSTATUS status) {
    /* STATUS_FILE_IS_A_DIRECTORY, which Windows would tell as a right not held. */
    if (status == (NTSTATUS)0xC00000BAL) return ERROR_DIRECTORY_NOT_SUPPORTED;
    ULONG code = RtlNtStatusToDosError(status);
    return code ? (int)code : ERROR_GEN_FAILURE;
}
/* The name of `chars` characters in the folder `dir` opened; an empty name opens the folder
   itself once more. */
static int sg_root_nt(HANDLE dir, const wchar_t* name, size_t chars, ACCESS_MASK access, ULONG disposition, ULONG options, HANDLE* out) {
    if (chars > 32000) return ERROR_FILENAME_EXCED_RANGE;
    UNICODE_STRING text;
    text.Buffer = (PWSTR)name;
    text.Length = (USHORT)(chars * sizeof(wchar_t));
    text.MaximumLength = text.Length;
    OBJECT_ATTRIBUTES at;
    memset(&at, 0, sizeof at);
    at.Length = sizeof at;
    at.RootDirectory = dir;
    at.ObjectName = &text;
    at.Attributes = OBJ_CASE_INSENSITIVE;
    IO_STATUS_BLOCK io;
    HANDLE h = NULL;
    NTSTATUS status = NtCreateFile(&h, access, &at, &io, NULL, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, disposition, options, NULL, 0);
    if (status < 0) return sg_root_nt_code(status);
    *out = h;
    return 0;
}
/* What a handle opened without following is: 0 no point, 1 a symbolic link, 2 a point that stands
   for another name some other way (a junction), 3 a point that marks a file. */
static int sg_root_point(HANDLE h) {
    FILE_ATTRIBUTE_TAG_INFO tag;
    if (!GetFileInformationByHandleEx(h, FileAttributeTagInfo, &tag, sizeof tag)) return 0;
    if (!(tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) return 0;
    if (tag.ReparseTag == IO_REPARSE_TAG_SYMLINK) return 1;
    if (tag.ReparseTag == IO_REPARSE_TAG_MOUNT_POINT || (tag.ReparseTag & 0x20000000)) return 2;
    return 3;
}
/* Which file the handle is of: the volume and the number of the file (`FileIdInfo`, of 128 bits),
   or, of a file system without it, the shorter number `GetFileInformationByHandle` tells. */
typedef struct { bool known; uint64_t id[3]; } sg_root_id;
static sg_root_id sg_root_identity(HANDLE h) {
    sg_root_id out = { false, { 0, 0, 0 } };
    FILE_ID_INFO info;
    if (GetFileInformationByHandleEx(h, FileIdInfo, &info, sizeof info)) {
        out.known = true;
        out.id[0] = info.VolumeSerialNumber;
        memcpy(&out.id[1], info.FileId.Identifier, 16);
        return out;
    }
    BY_HANDLE_FILE_INFORMATION by;
    if (GetFileInformationByHandle(h, &by)) {
        out.known = true;
        out.id[0] = by.dwVolumeSerialNumber;
        out.id[1] = by.nFileIndexHigh;
        out.id[2] = by.nFileIndexLow;
    }
    return out;
}
static bool sg_root_same(sg_root_id a, sg_root_id b) { return a.known && b.known && memcmp(a.id, b.id, sizeof a.id) == 0; }
/* What the symbolic link holds, ended by a zero, when it leads from its own folder. */
static int sg_root_target(HANDLE h, wchar_t** target) {
    uint8_t* buffer = malloc(MAXIMUM_REPARSE_DATA_BUFFER_SIZE);
    if (!buffer) abort();
    DWORD got = 0;
    if (!DeviceIoControl(h, FSCTL_GET_REPARSE_POINT, NULL, 0, buffer, MAXIMUM_REPARSE_DATA_BUFFER_SIZE, &got, NULL)) {
        int code = sg_win_error();
        free(buffer);
        return code;
    }
    uint16_t offset, length;
    uint32_t flags;
    memcpy(&offset, buffer + 8, 2);
    memcpy(&length, buffer + 10, 2);
    memcpy(&flags, buffer + 16, 4);
    if (got < 20 || 20 + (DWORD)offset + length > got) { free(buffer); return SG_ROOT_LOOP; }
    size_t n = length / 2;
    wchar_t* w = malloc((n + 1) * sizeof(wchar_t));
    if (!w) abort();
    memcpy(w, buffer + 20 + offset, n * sizeof(wchar_t));
    w[n] = 0;
    free(buffer);
    /* `SYMLINK_FLAG_RELATIVE` is not set for a place named from a drive; one named from the root
       of the drive (`\x`) leads out as well. */
    if (!(flags & 1) || n == 0 || w[0] == L'\\' || w[0] == L'/' || (n > 1 && w[1] == L':')) {
        int code = n == 0 ? ERROR_FILE_NOT_FOUND : SG_OUTSIDE_ROOT;
        free(w);
        return code;
    }
    *target = w;
    return 0;
}
static inline void sg_root_done(HANDLE root, HANDLE dir) { if (dir != root) CloseHandle(dir); }
static inline bool sg_root_sep(wchar_t c) { return c == L'/' || c == L'\\'; }
/* As on Linux and macOS: the folder that holds the last part of the path in `*dir`, and the name
   of that part in `*leaf`. `*marked`: when the last part is a point that marks a file, which is
   opened as the system opens it, which file it is (choice 2643); a point whose file cannot be told
   is opened as itself. */
static int sg_root_reach(HANDLE root, const wchar_t* path, bool follow, HANDLE* dir, wchar_t** leaf, sg_root_id* marked) {
    size_t len = wcslen(path);
    wchar_t* rest = malloc((len + 1) * sizeof(wchar_t));
    if (!rest) abort();
    memcpy(rest, path, (len + 1) * sizeof(wchar_t));
    size_t at = 0;
    /* The folders gone into stay open until the walk ends, each above the next: `..` goes back
       to the one before, and the system is never asked what is above a folder. */
    HANDLE* above = NULL;
    size_t depth = 0, above_cap = 0;
    HANDLE cur = root;
    int links = 0, code = 0;
    wchar_t* name = NULL;
    marked->known = false;
    for (;;) {
        while (sg_root_sep(rest[at])) at++;
        if (!rest[at]) { name = calloc(1, sizeof(wchar_t)); if (!name) abort(); break; }
        size_t end = at;
        while (rest[end] && !sg_root_sep(rest[end])) end++;
        size_t after = end;
        while (sg_root_sep(rest[after])) after++;
        bool last = rest[after] == 0;
        size_t n = end - at;
        if (n == 1 && rest[at] == L'.') { at = after; continue; }
        if (n == 2 && rest[at] == L'.' && rest[at + 1] == L'.') {
            if (depth == 0) { code = SG_OUTSIDE_ROOT; break; }
            CloseHandle(cur);
            depth--;
            cur = above[depth];
            at = after;
            continue;
        }
        name = malloc((n + 1) * sizeof(wchar_t));
        if (!name) abort();
        memcpy(name, rest + at, n * sizeof(wchar_t));
        name[n] = 0;
        if (last && !follow) break;
        HANDLE h = NULL;
        code = last ? sg_root_nt(cur, name, n, FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_OPEN, FILE_OPEN_REPARSE_POINT | SG_ROOT_SYNC, &h)
                    : sg_root_nt(cur, name, n, SG_ROOT_FOLDER, FILE_OPEN, FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | SG_ROOT_SYNC, &h);
        if (code) {
            /* A last part that is not there: the call says so, or makes it. */
            if (last && (code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND)) code = 0;
            break;
        }
        int point = sg_root_point(h);
        if (point == 2) { CloseHandle(h); code = SG_OUTSIDE_ROOT; break; }
        if (point == 1) {
            wchar_t* target = NULL;
            code = sg_root_target(h, &target);
            CloseHandle(h);
            if (code) break;
            free(name);
            name = NULL;
            if (++links > SG_ROOT_LINKS) { free(target); code = SG_ROOT_LOOP; break; }
            size_t held = wcslen(target), tail = wcslen(rest + after);
            wchar_t* next = malloc((held + 1 + tail + 1) * sizeof(wchar_t));
            if (!next) abort();
            memcpy(next, target, held * sizeof(wchar_t));
            next[held] = L'\\';
            memcpy(next + held + 1, rest + after, (tail + 1) * sizeof(wchar_t));
            free(target);
            free(rest);
            rest = next;
            at = 0;
            continue;
        }
        if (last) {
            if (point == 3) *marked = sg_root_identity(h);
            CloseHandle(h);
            break;
        }
        if (depth == above_cap) {
            above_cap = above_cap ? above_cap * 2 : 16;
            above = realloc(above, above_cap * sizeof *above);
            if (!above) abort();
        }
        above[depth++] = cur;
        cur = h;
        free(name);
        name = NULL;
        at = after;
    }
    free(rest);
    /* The folders above the one reached are given back; the first of them is the root's own. */
    for (size_t i = 1; i < depth; i++) CloseHandle(above[i]);
    free(above);
    if (code) {
        free(name);
        sg_root_done(root, cur);
        return code;
    }
    *dir = cur;
    *leaf = name;
    return 0;
}
/* The path under the root opened as the access, the disposition and the options say. A path that
   is the folder of the walk itself opens it when `folder` is set, and is `IsDirectory` otherwise.
   With `follow`, a name found changed to a link after the walk is walked again, and so is a point
   that marks a file found to be another file when it is opened: it was changed to a link between
   the two (choice 2643). */
static int sg_root_final(HANDLE root, const wchar_t* path, bool follow, ACCESS_MASK access, ULONG disposition, ULONG options, bool folder, HANDLE* out) {
    for (int tries = 0;; tries++) {
        HANDLE dir = NULL;
        wchar_t* leaf = NULL;
        sg_root_id marked;
        int code = sg_root_reach(root, path, follow, &dir, &leaf, &marked);
        if (code) return code;
        size_t n = wcslen(leaf);
        HANDLE h = NULL;
        if (n == 0 && !folder) code = ERROR_DIRECTORY_NOT_SUPPORTED;
        else code = sg_root_nt(dir, leaf, n, access, disposition, options | (marked.known ? 0 : FILE_OPEN_REPARSE_POINT), &h);
        free(leaf);
        sg_root_done(root, dir);
        if (code) return code;
        int point = marked.known || !follow ? 0 : sg_root_point(h);
        bool changed = marked.known ? !sg_root_same(marked, sg_root_identity(h)) : point == 1 || point == 2;
        if (changed) {
            CloseHandle(h);
            if (tries < 3) continue;
            return SG_ROOT_LOOP;
        }
        *out = h;
        return 0;
    }
}
/* The path as Windows writes it, ended by a zero; one with a zero byte in it is not found. */
static wchar_t* sg_root_wide(sg_str path, int* code) {
    if (path.len > 0 && memchr(path.ptr, 0, (size_t)path.len)) { *code = ERROR_FILE_NOT_FOUND; return NULL; }
    int64_t n;
    return sg_name_wide(path.ptr, path.len, &n);
}
static int sg_root_open(int64_t root, sg_str path, int64_t* out) {
    int code = 0;
    HANDLE h = NULL;
    if (root < 0) {
        wchar_t* name = sg_wide(path, &code);
        if (!name) return code;
        h = CreateFileW(name, SG_ROOT_FOLDER, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
        if (h == INVALID_HANDLE_VALUE) code = sg_win_refine(name, sg_win_error());
        free(name);
        if (code) return code;
        BY_HANDLE_FILE_INFORMATION info;
        if (!GetFileInformationByHandle(h, &info) || !(info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)) { CloseHandle(h); return ERROR_DIRECTORY; }
    } else {
        wchar_t* name = sg_root_wide(path, &code);
        if (!name) return code;
        code = sg_root_final((HANDLE)(intptr_t)root, name, true, SG_ROOT_FOLDER, FILE_OPEN, FILE_DIRECTORY_FILE | SG_ROOT_SYNC, true, &h);
        free(name);
        if (code) return code;
    }
    *out = (int64_t)(intptr_t)h;
    return 0;
}
static int sg_root_reader(int64_t root, sg_str path, bool regular, sg_reader* out) {
    int code = 0;
    wchar_t* name = sg_root_wide(path, &code);
    if (!name) return code;
    HANDLE h = NULL;
    code = sg_root_final((HANDLE)(intptr_t)root, name, true, FILE_GENERIC_READ, FILE_OPEN, FILE_NON_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT, false, &h);
    free(name);
    if (code) return code;
    if (regular && GetFileType(h) != FILE_TYPE_DISK) { CloseHandle(h); return SG_NOT_A_FILE; }
    uint8_t* block = malloc(65536);
    if (!block) abort();
    *out = (sg_reader){ .block = block, .cap = 65536, .fd = (int)(intptr_t)h };
    return 0;
}
static int sg_root_writer(int64_t root, sg_str path, int how, sg_writer* out) {
    int code = 0;
    wchar_t* name = sg_root_wide(path, &code);
    if (!name) return code;
    HANDLE h = NULL;
    code = sg_root_final((HANDLE)(intptr_t)root, name, true, how == 2 ? FILE_APPEND_DATA | SYNCHRONIZE : FILE_GENERIC_WRITE, how == 1 ? FILE_OVERWRITE_IF : FILE_OPEN_IF,
        FILE_NON_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT, false, &h);
    free(name);
    if (code) return code;
    *out = (sg_writer){ (int)(intptr_t)h, 0, 0, { (uint8_t*)"", 0, 0 }, 0, how == 2, 0 };
    return 0;
}
static int sg_root_status(int64_t root, sg_str path, bool follow, int64_t* fields) {
    int code = 0;
    wchar_t* name = sg_root_wide(path, &code);
    if (!name) return code;
    HANDLE h = NULL;
    code = sg_root_final((HANDLE)(intptr_t)root, name, follow, FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_OPEN, SG_ROOT_SYNC, true, &h);
    free(name);
    if (code) return code;
    code = sg_fs_status_of_handle(h, fields);
    /* The path itself, as `sg_fs_link_status` tells it. */
    if (!code && !follow) {
        int point = sg_root_point(h);
        if (point == 1) fields[0] = 2;
        else if (point == 2) fields[0] = 3;
    }
    CloseHandle(h);
    return code;
}
static int sg_root_list(int64_t root, sg_str path, sg_fs_entry** out, int64_t* count) {
    int code = 0;
    wchar_t* name = sg_root_wide(path, &code);
    if (!name) return code;
    HANDLE h = NULL;
    code = sg_root_final((HANDLE)(intptr_t)root, name, true, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_OPEN, FILE_DIRECTORY_FILE | SG_ROOT_SYNC, true, &h);
    free(name);
    if (code) return code;
    uint8_t* buffer = malloc(65536);
    if (!buffer) abort();
    sg_fs_entry* entries = NULL;
    int64_t k = 0, cap = 0;
    for (;;) {
        if (!GetFileInformationByHandleEx(h, FileIdBothDirectoryInfo, buffer, 65536)) {
            if (GetLastError() != ERROR_NO_MORE_FILES) code = sg_win_error();
            break;
        }
        const FILE_ID_BOTH_DIR_INFO* e = (const FILE_ID_BOTH_DIR_INFO*)buffer;
        for (;;) {
            const wchar_t* d = e->FileName;
            size_t chars = e->FileNameLength / sizeof(wchar_t);
            if (!(chars == 1 && d[0] == L'.') && !(chars == 2 && d[0] == L'.' && d[1] == L'.')) {
                DWORD a = e->FileAttributes;
                /* The tag of a point lies where the size of the extended attributes does. */
                bool link = (a & FILE_ATTRIBUTE_REPARSE_POINT) && (e->EaSize == IO_REPARSE_TAG_SYMLINK || e->EaSize == IO_REPARSE_TAG_MOUNT_POINT);
                int kind = link ? 2 : (a & FILE_ATTRIBUTE_DIRECTORY) ? 1 : (a & FILE_ATTRIBUTE_DEVICE) ? 3 : 0;
                if (k == cap) entries = sg_grow(entries, &cap, sizeof *entries, _Alignof(__typeof__(*entries)));
                int64_t len = 0;
                char* copy = sg_owned_from_wide(d, (int64_t)chars, &len);
                entries[k++] = (sg_fs_entry){ copy, len, (uint8_t)kind };
            }
            if (!e->NextEntryOffset) break;
            e = (const FILE_ID_BOTH_DIR_INFO*)((const uint8_t*)e + e->NextEntryOffset);
        }
    }
    CloseHandle(h);
    free(buffer);
    if (code) {
        for (int64_t i = 0; i < k; i++) free(entries[i].name);
        free(entries);
        return code;
    }
    if (k > 1) qsort(entries, (size_t)k, sizeof *entries, sg_fs_order);
    *out = entries;
    *count = k;
    return 0;
}
static int sg_root_mkdir(int64_t root, sg_str path) {
    int code = 0;
    wchar_t* name = sg_root_wide(path, &code);
    if (!name) return code;
    HANDLE dir = NULL;
    wchar_t* leaf = NULL;
    sg_root_id marked;
    code = sg_root_reach((HANDLE)(intptr_t)root, name, false, &dir, &leaf, &marked);
    free(name);
    if (code) return code;
    HANDLE h = NULL;
    if (!leaf[0]) code = ERROR_ALREADY_EXISTS;
    else code = sg_root_nt(dir, leaf, wcslen(leaf), FILE_LIST_DIRECTORY | SYNCHRONIZE, FILE_CREATE, FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | SG_ROOT_SYNC, &h);
    if (!code) CloseHandle(h);
    free(leaf);
    sg_root_done((HANDLE)(intptr_t)root, dir);
    return code;
}
/* The file removed, or the link itself; with `folder`, the empty folder, and a link to a folder
   is no folder, as on Linux and macOS. */
static int sg_root_remove(int64_t root, sg_str path, bool folder) {
    int code = 0;
    wchar_t* name = sg_root_wide(path, &code);
    if (!name) return code;
    HANDLE dir = NULL;
    wchar_t* leaf = NULL;
    sg_root_id marked;
    code = sg_root_reach((HANDLE)(intptr_t)root, name, false, &dir, &leaf, &marked);
    free(name);
    if (code) return code;
    HANDLE h = NULL;
    if (!leaf[0]) code = folder ? SG_INVALID_INPUT : ERROR_DIRECTORY_NOT_SUPPORTED;
    else code = sg_root_nt(dir, leaf, wcslen(leaf), DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_OPEN, FILE_OPEN_REPARSE_POINT | SG_ROOT_SYNC, &h);
    free(leaf);
    sg_root_done((HANDLE)(intptr_t)root, dir);
    if (code) return code;
    BY_HANDLE_FILE_INFORMATION info;
    if (!GetFileInformationByHandle(h, &info)) code = sg_win_error();
    else {
        bool plain_folder = (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) && !(info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT);
        if (folder && !plain_folder) code = ERROR_DIRECTORY;
        else if (!folder && plain_folder) code = ERROR_DIRECTORY_NOT_SUPPORTED;
        else code = sg_win_delete_handle(h);
    }
    CloseHandle(h);
    return code;
}
static void sg_root_close(int64_t root) { if (root >= 0) CloseHandle((HANDLE)(intptr_t)root); }
#endif
