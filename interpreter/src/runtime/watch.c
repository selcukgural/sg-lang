#if defined(__linux__)
#include <dirent.h>
#include <poll.h>
#include <sys/inotify.h>
#include <sys/stat.h>
#elif defined(__APPLE__)
#include <dirent.h>
#include <sys/stat.h>
#endif
/* The most changes a watcher keeps for the program (2061). */
#define SG_FW_MOST 16384
typedef struct { char* name; int64_t len; uint8_t kind; } sg_fw_item;
#if SG_FW_ASYNC
struct sg_fw_wait;
#endif
typedef struct sg_fw {
    sg_mtx lock;
    sg_cnd came;
    /* The changes not taken yet; `ended` once the folder itself is gone. */
    sg_fw_item* items;
    int64_t count, cap;
    bool ended;
    bool all;
#if SG_FW_ASYNC
    /* The task that awaits a change: under the clock's lock. */
    struct sg_fw_wait* waiter;
#endif
#if defined(_WIN32)
    /* The folder as a whole path with `\\?\` in front, so a long name under it opens too. */
    wchar_t* root;
    /* `armed` is set once the first call waits for changes: the watch starts there. */
    HANDLE dir, stop, done, armed;
    sg_thread thread;
    wchar_t* first;
    void* block;
    void* read;
#else
    /* The folder as it was given, as the system takes it; its device and node, which tell that
       what its path opens is still the folder the watch began with. */
    char* root;
    int64_t root_len;
    dev_t dev;
    ino_t ino;
#endif
#if defined(__linux__)
    int fd, stop[2], root_wd;
    sg_thread thread;
    /* The watches: an open table from each to the folder under the watched one it is of. A key
       of 0 is a free slot, of -1 a slot let go. */
    int* wds;
    char** rels;
    int64_t* rel_lens;
    int64_t slots, used;
#elif defined(__APPLE__)
    void* stream;
    void* queue;
    /* The folder as FSEvents names it, its real path. */
    char* real;
    int64_t real_len;
    bool stopped;
    /* The names under the folder as the watcher last knew them, each with its node: FSEvents
       gathers the flags of a file over several seconds, before the watch too, so what changed is
       told by these and the disk, and the flags only tell a file written. Used on the queue of
       the stream alone. */
    struct sg_fse_known** known;
    int64_t known_slots, known_count;
#endif
} sg_fw;
#if SG_FW_ASYNC
static void sg_fw_tell(sg_fw* w);
#endif
/* The lock of the watcher is held: whoever waits for a change goes on. */
static void sg_fw_wake(sg_fw* w) {
    sg_cnd_broadcast(&w->came);
#if SG_FW_ASYNC
    sg_fw_tell(w);
#endif
}
/* A change, kept unless it is the last one again; beyond `SG_FW_MOST`, dropped, and a lost
   change of the folder says so once. */
static void sg_fw_push(sg_fw* w, uint8_t kind, const char* name, int64_t len) {
    sg_mtx_lock(&w->lock);
    sg_fw_item* last = w->count > 0 ? &w->items[w->count - 1] : NULL;
    if (w->ended || (last && last->kind == kind && last->len == len && memcmp(last->name, name, (size_t)len) == 0)) {
        sg_mtx_unlock(&w->lock);
        return;
    }
    if (w->count >= SG_FW_MOST) {
        if (last->kind == 3 && last->len == 0) {
            sg_mtx_unlock(&w->lock);
            return;
        }
        kind = 3;
        len = 0;
    }
    char* copy = malloc((size_t)len + 1);
    if (!copy) abort();
    memcpy(copy, name, (size_t)len);
    copy[len] = 0;
    if (w->count == w->cap) w->items = sg_grow(w->items, &w->cap, sizeof *w->items, _Alignof(sg_fw_item));
    w->items[w->count++] = (sg_fw_item){ copy, len, kind };
    sg_fw_wake(w);
    sg_mtx_unlock(&w->lock);
}
/* The folder itself is gone. */
static void sg_fw_end(sg_fw* w) {
    sg_mtx_lock(&w->lock);
    w->ended = true;
    sg_fw_wake(w);
    sg_mtx_unlock(&w->lock);
}
/* `System.watchNext(watcher, block, ...)`: every change kept, taken (`*out` is then the
   program's to free), waited for first with `block`; once none is left of a folder that is gone,
   not found. */
static int sg_fw_next(int64_t id, bool block, sg_fw_item** out, int64_t* n) {
    sg_fw* w = (sg_fw*)(intptr_t)id;
    sg_mtx_lock(&w->lock);
    while (block && w->count == 0 && !w->ended) sg_cnd_wait(&w->came, &w->lock);
    if (w->count == 0 && w->ended) {
        sg_mtx_unlock(&w->lock);
        *out = NULL;
        *n = 0;
#if defined(_WIN32)
        return ERROR_FILE_NOT_FOUND;
#else
        return ENOENT;
#endif
    }
    *out = w->items;
    *n = w->count;
    w->items = NULL;
    w->count = w->cap = 0;
    sg_mtx_unlock(&w->lock);
    return 0;
}
#if !defined(_WIN32)
/* A name under the folder, `dir` and `name` joined, in a block of its own; its length in `*len`. */
static char* sg_fw_join(const char* dir, int64_t dir_len, const char* name, int64_t name_len, int64_t* len) {
    char* out = malloc((size_t)(dir_len + 1 + name_len + 1));
    if (!out) abort();
    int64_t n = 0;
    if (dir_len > 0) {
        memcpy(out, dir, (size_t)dir_len);
        out[dir_len] = '/';
        n = dir_len + 1;
    }
    memcpy(out + n, name, (size_t)name_len);
    n += name_len;
    out[n] = 0;
    *len = n;
    return out;
}
/* The bytes of a name, in a block of their own ended by a zero. */
static char* sg_fw_copy(const char* name, int64_t len) {
    char* out = malloc((size_t)len + 1);
    if (!out) abort();
    memcpy(out, name, (size_t)len);
    out[len] = 0;
    return out;
}
/* The most folders a scan keeps open at once: those it came through last. */
#define SG_FW_OPEN 32
/* What the system says of a folder that is not there, or of a name that is no folder (a link is
   none): nothing under it is lost. */
static bool sg_fw_gone(int code) { return code == ENOENT || code == ENOTDIR || code == ELOOP; }
/* The folder of that name in the folder open at `dir`, to be read; a link is not followed. */
static int sg_fw_open_in(int dir, const char* name) {
    for (;;) {
        int fd = openat(dir, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
        if (fd >= 0 || errno != EINTR) return fd;
    }
}
/* Whether the folder open at `fd` is the one of that device and node. */
static bool sg_fw_is(int fd, dev_t dev, ino_t ino) {
    struct stat info;
    return fstat(fd, &info) == 0 && info.st_dev == dev && info.st_ino == ino;
}
/* The first `len` bytes of `rel`, a folder under the watched one, open: the watched folder is
   opened by its path, and is the folder the watch began with, and each part after it is opened
   by its name in the folder before it, so no link on the way is followed, whenever it became one.
   -1, and `errno` says why. */
static int sg_fw_reach(sg_fw* w, const char* rel, int64_t len) {
    int at;
    do at = open(w->root, O_RDONLY | O_DIRECTORY | O_CLOEXEC); while (at < 0 && errno == EINTR);
    if (at < 0) return -1;
    if (!sg_fw_is(at, w->dev, w->ino)) { close(at); errno = ENOENT; return -1; }
    for (int64_t i = 0; i < len;) {
        int64_t end = i;
        while (end < len && rel[end] != '/') end++;
        char* part = sg_fw_copy(rel + i, end - i);
        int next = sg_fw_open_in(at, part);
        int code = errno;
        free(part);
        close(at);
        if (next < 0) { errno = code; return -1; }
        at = next;
        i = end + 1;
    }
    return at;
}
/* Where the folder that holds the name ends in it: 0 for a name of the watched folder itself. */
static int64_t sg_fw_above(const char* rel, int64_t len) {
    while (len > 0 && rel[len - 1] != '/') len--;
    return len > 0 ? len - 1 : 0;
}
/* A name a scan found: in the folder at `up` of the folders it came through (-1 for the folder
   the scan starts at). */
typedef struct { char* name; int64_t len; uint64_t node; bool folder; int64_t up; } sg_fw_found;
/* A folder a scan came through: open while it is one of the last `SG_FW_OPEN`, `fd` its
   descriptor (the listing's own while `dir` is set). One closed with folders in it still to be
   read keeps which folder of the system it was. */
typedef struct { DIR* dir; int fd; dev_t dev; ino_t ino; } sg_fw_level;
static void sg_fw_shut(sg_fw_level* level) {
    if (level->dir) closedir(level->dir);
    else if (level->fd >= 0) close(level->fd);
    level->dir = NULL;
    level->fd = -1;
}
static int sg_fw_order(const void* x, const void* y) {
    const sg_fw_found* a = x;
    const sg_fw_found* b = y;
    int64_t n = a->len < b->len ? a->len : b->len;
    int c = memcmp(a->name, b->name, (size_t)n);
    return c ? c : (a->len > b->len) - (a->len < b->len);
}
/* What is in the folder `rel` and, with `deep`, in every folder in it, each name with its node
   handed to `on_item` when there is one, in the order of the bytes of the names in each folder.

   No folder is opened by its path: each is opened by its name in the folder that holds it, which
   the scan has open, and a link is not followed, so what is read lies under the watched folder
   whatever is made of the names meanwhile. The scan keeps open the last `SG_FW_OPEN` folders it
   came through; back in one it closed, it takes what the system says is above the folder under
   it, when that is the very folder it came through (the same device and node), and otherwise
   walks to it from the watched folder again.

   `on_open` is called for each folder once it is open and before what is in it is read (Linux
   adds its watch there, on the descriptor), and gives 0 to read it, -1 to pass it over, or a
   code that ends the scan with it. A folder that cannot be opened, for another reason than being
   gone or being no folder, is a lost change of it. */
static int sg_fw_scan(sg_fw* w, const char* rel, int64_t rel_len, void (*on_item)(sg_fw*, const char*, int64_t, uint64_t, bool), bool deep, int (*on_open)(sg_fw*, int, const char*, int64_t)) {
    sg_fw_found* stack = NULL;
    int64_t depth = 0, room = 0;
    stack = sg_grow(stack, &room, sizeof *stack, _Alignof(sg_fw_found));
    stack[depth++] = (sg_fw_found){ sg_fw_copy(rel, rel_len), rel_len, 0, true, -1 };
    sg_fw_level* levels = NULL;
    int64_t open = 0, levels_room = 0;
    int code = 0;
    while (depth > 0 && !code) {
        sg_fw_found dir = stack[--depth];
        int64_t up = dir.up;
        int fd = -1, why = 0;
        if (up < 0) {
            fd = sg_fw_reach(w, dir.name, dir.len);
            why = errno;
        } else {
            sg_fw_level* holds = &levels[up];
            if (holds->fd < 0) {
                /* Closed since: back up from the nearest folder under it that is open still,
                   through those the scan came down by, each the very folder it was. */
                int64_t at = up + 1;
                while (at < open && levels[at].fd < 0) at++;
                while (open > at + 1) sg_fw_shut(&levels[--open]);
                while (at < open && at > up) {
                    int back = sg_fw_open_in(levels[at].fd, "..");
                    if (back >= 0 && !sg_fw_is(back, levels[at - 1].dev, levels[at - 1].ino)) { close(back); back = -1; }
                    if (back < 0) break;
                    sg_fw_shut(&levels[at--]);
                    levels[at].fd = back;
                }
                /* It was moved meanwhile, or the folder under it was: found from the watched
                   folder, if it is where it was. */
                if (holds->fd < 0) {
                    int back = sg_fw_reach(w, dir.name, sg_fw_above(dir.name, dir.len));
                    why = errno;
                    if (back >= 0 && !sg_fw_is(back, holds->dev, holds->ino)) { close(back); back = -1; why = ENOENT; }
                    holds->fd = back;
                }
            }
            /* The folders under it are done with. */
            while (open > up + 1) sg_fw_shut(&levels[--open]);
            if (holds->fd >= 0) {
                int64_t above = sg_fw_above(dir.name, dir.len);
                fd = sg_fw_open_in(holds->fd, dir.name + (above ? above + 1 : 0));
                why = errno;
            }
        }
        if (fd < 0) {
            if (!sg_fw_gone(why)) sg_fw_push(w, 3, dir.name, dir.len);
            free(dir.name);
            continue;
        }
        int go = on_open ? on_open(w, fd, dir.name, dir.len) : 0;
        DIR* folder = go == 0 ? fdopendir(fd) : NULL;
        if (!folder) {
            if (go == 0) sg_fw_push(w, 3, dir.name, dir.len);
            if (go > 0) code = go;
            close(fd);
            free(dir.name);
            continue;
        }
        if (open == levels_room) levels = sg_grow(levels, &levels_room, sizeof *levels, _Alignof(sg_fw_level));
        int64_t here = open++;
        levels[here] = (sg_fw_level){ folder, fd, 0, 0 };
        if (here >= SG_FW_OPEN && levels[here - SG_FW_OPEN].fd >= 0) {
            sg_fw_level* far = &levels[here - SG_FW_OPEN];
            struct stat info;
            bool known = fstat(far->fd, &info) == 0;
            far->dev = known ? info.st_dev : 0;
            far->ino = known ? info.st_ino : 0;
            sg_fw_shut(far);
        }
        sg_fw_found* found = NULL;
        int64_t n = 0, cap = 0;
        for (struct dirent* e; (e = readdir(folder));) {
            const char* d = e->d_name;
            if (d[0] == '.' && (d[1] == 0 || (d[1] == '.' && d[2] == 0))) continue;
            bool is_folder = e->d_type == DT_DIR;
            if (e->d_type == DT_UNKNOWN) {
                struct stat info;
                is_folder = fstatat(fd, d, &info, AT_SYMLINK_NOFOLLOW) == 0 && S_ISDIR(info.st_mode);
            }
            if (n == cap) found = sg_grow(found, &cap, sizeof *found, _Alignof(sg_fw_found));
            int64_t len;
            found[n].name = sg_fw_join(dir.name, dir.len, d, (int64_t)strlen(d), &len);
            found[n].len = len;
            found[n].node = (uint64_t)e->d_ino;
            found[n].up = here;
            found[n++].folder = is_folder;
        }
        free(dir.name);
        if (n > 1) qsort(found, (size_t)n, sizeof *found, sg_fw_order);
        for (int64_t i = 0; i < n; i++) {
            if (on_item) on_item(w, found[i].name, found[i].len, found[i].node, found[i].folder);
            if (found[i].folder && deep) {
                if (depth == room) stack = sg_grow(stack, &room, sizeof *stack, _Alignof(sg_fw_found));
                stack[depth++] = found[i];
            } else {
                free(found[i].name);
            }
        }
        free(found);
    }
    while (depth > 0) free(stack[--depth].name);
    free(stack);
    while (open > 0) sg_fw_shut(&levels[--open]);
    free(levels);
    return code;
}
static void sg_fw_made(sg_fw* w, const char* rel, int64_t len, uint64_t node, bool folder) { (void)node; (void)folder; sg_fw_push(w, 0, rel, len); }
#endif
#if defined(__linux__)
#define SG_FW_MASK (IN_MODIFY | IN_ATTRIB | IN_MOVED_FROM | IN_MOVED_TO | IN_CREATE | IN_DELETE | IN_DELETE_SELF | IN_MOVE_SELF | IN_ONLYDIR | IN_EXCL_UNLINK)
static int64_t sg_fw_slot(sg_fw* w, int wd) {
    if (w->slots == 0) return -1;
    for (int64_t at = (int64_t)((uint32_t)wd * 2654435761u) & (w->slots - 1);; at = (at + 1) & (w->slots - 1)) {
        if (w->wds[at] == wd) return at;
        if (w->wds[at] == 0) return -1;
    }
}
static void sg_fw_put(sg_fw* w, int wd, char* rel, int64_t len);
static void sg_fw_rehash(sg_fw* w) {
    int* wds = w->wds;
    char** rels = w->rels;
    int64_t* lens = w->rel_lens;
    int64_t slots = w->slots;
    w->slots = slots ? slots * 2 : 64;
    int64_t live = 0;
    for (int64_t i = 0; i < slots; i++) live += wds[i] > 0;
    while (live * 4 >= w->slots) w->slots *= 2;
    w->wds = calloc((size_t)w->slots, sizeof *w->wds);
    w->rels = calloc((size_t)w->slots, sizeof *w->rels);
    w->rel_lens = calloc((size_t)w->slots, sizeof *w->rel_lens);
    if (!w->wds || !w->rels || !w->rel_lens) abort();
    w->used = 0;
    for (int64_t i = 0; i < slots; i++) if (wds[i] > 0) sg_fw_put(w, wds[i], rels[i], lens[i]);
    free(wds);
    free(rels);
    free(lens);
}
/* The watch is of the folder `rel`, a block the table takes. */
static void sg_fw_put(sg_fw* w, int wd, char* rel, int64_t len) {
    int64_t found = sg_fw_slot(w, wd);
    if (found >= 0) {
        free(w->rels[found]);
        w->rels[found] = rel;
        w->rel_lens[found] = len;
        return;
    }
    if ((w->used + 1) * 2 > w->slots) sg_fw_rehash(w);
    int64_t at = (int64_t)((uint32_t)wd * 2654435761u) & (w->slots - 1);
    while (w->wds[at] > 0) at = (at + 1) & (w->slots - 1);
    if (w->wds[at] == 0) w->used++;
    w->wds[at] = wd;
    w->rels[at] = rel;
    w->rel_lens[at] = len;
}
static void sg_fw_drop(sg_fw* w, int64_t slot) {
    free(w->rels[slot]);
    w->rels[slot] = NULL;
    w->wds[slot] = -1;
}
/* A watch of the folder open at `fd`, which is `rel` under the watched one: of that very folder,
   whatever its name leads to by now, since the system is given the descriptor (its name in
   `/proc/self/fd`) and no path to walk. 0, or the code of the system. */
static int sg_fw_add(sg_fw* w, int fd, const char* rel, int64_t len) {
    char name[40];
    snprintf(name, sizeof name, "/proc/self/fd/%d", fd);
    int wd = inotify_add_watch(w->fd, name, SG_FW_MASK);
    if (wd < 0) return sg_os_error();
    sg_fw_put(w, wd, sg_fw_copy(rel, len), len);
    return 0;
}
/* While the watch starts: a folder the system has no room for is an error of the call, and one
   not watched for another reason a lost change of it. The watched folder itself is watched
   before. */
static int sg_fw_first(sg_fw* w, int fd, const char* rel, int64_t len) {
    if (len == 0) return 0;
    int code = sg_fw_add(w, fd, rel, len);
    if (code == ENOSPC) return code;
    if (code) sg_fw_push(w, 3, rel, len);
    return code == 0 ? 0 : -1;
}
/* After: a folder not watched is a lost change of it. */
static int sg_fw_later(sg_fw* w, int fd, const char* rel, int64_t len) {
    int code = sg_fw_add(w, fd, rel, len);
    if (code) sg_fw_push(w, 3, rel, len);
    return code == 0 ? 0 : -1;
}
/* A folder came in: watched, and what is in it told as made. */
static void sg_fw_came_in(sg_fw* w, const char* rel, int64_t len) {
    (void)sg_fw_scan(w, rel, len, sg_fw_made, true, sg_fw_later);
}
/* The watches of the folder and of those under it go: it was moved away. */
static void sg_fw_forget(sg_fw* w, const char* rel, int64_t len) {
    for (int64_t i = 0; i < w->slots; i++) {
        if (w->wds[i] <= 0) continue;
        int64_t n = w->rel_lens[i];
        if ((n == len || (n > len && w->rels[i][len] == '/')) && memcmp(w->rels[i], rel, (size_t)len) == 0) {
            inotify_rm_watch(w->fd, w->wds[i]);
            sg_fw_drop(w, i);
        }
    }
}
/* One event; true when the folder itself is gone. */
static bool sg_fw_event(sg_fw* w, const struct inotify_event* e) {
    if (e->mask & IN_Q_OVERFLOW) { sg_fw_push(w, 3, "", 0); return false; }
    int64_t slot = sg_fw_slot(w, e->wd);
    if (e->mask & IN_IGNORED) {
        if (slot >= 0) sg_fw_drop(w, slot);
        return e->wd == w->root_wd;
    }
    if (e->mask & (IN_DELETE_SELF | IN_MOVE_SELF | IN_UNMOUNT)) return e->wd == w->root_wd;
    if (slot < 0 || e->len == 0 || e->name[0] == 0) return false;
    int64_t len;
    char* rel = sg_fw_join(w->rels[slot], w->rel_lens[slot], e->name, (int64_t)strlen(e->name), &len);
    bool folder = e->mask & IN_ISDIR;
    if (e->mask & (IN_CREATE | IN_MOVED_TO)) {
        sg_fw_push(w, 0, rel, len);
        if (folder && w->all) sg_fw_came_in(w, rel, len);
    } else if (e->mask & (IN_DELETE | IN_MOVED_FROM)) {
        sg_fw_push(w, 1, rel, len);
        if (folder && w->all && (e->mask & IN_MOVED_FROM)) sg_fw_forget(w, rel, len);
    } else if ((e->mask & (IN_MODIFY | IN_ATTRIB)) && !folder) {
        sg_fw_push(w, 2, rel, len);
    }
    free(rel);
    return false;
}
/* The thread: it reads what inotify tells until the pipe says stop, or the folder is gone. */
static SG_THREAD_MAIN(sg_fw_run, arg) {
    sg_fw* w = arg;
    char* block = malloc(65536);
    if (!block) abort();
    struct pollfd p[2] = { { w->fd, POLLIN, 0 }, { w->stop[0], POLLIN, 0 } };
    for (;;) {
        if (poll(p, 2, -1) < 0) continue;
        if (p[1].revents) break;
        ssize_t got = read(w->fd, block, 65536);
        if (got <= 0) continue;
        bool gone = false;
        for (ssize_t at = 0; at + (ssize_t)sizeof(struct inotify_event) <= got;) {
            struct inotify_event e;
            memcpy(&e, block + at, sizeof e);
            /* The event with its name, copied where it may be read as one. */
            struct inotify_event* whole = malloc(sizeof e + e.len + 1);
            if (!whole) abort();
            memcpy(whole, block + at, sizeof e + e.len);
            ((char*)whole)[sizeof e + e.len] = 0;
            gone = sg_fw_event(w, whole) || gone;
            free(whole);
            at += (ssize_t)sizeof e + e.len;
        }
        if (gone) { sg_fw_end(w); break; }
    }
    free(block);
    return SG_THREAD_END;
}
static int sg_fw_system(sg_fw* w) {
    w->fd = inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
    if (w->fd < 0) return sg_os_error();
    int wd = inotify_add_watch(w->fd, w->root, SG_FW_MASK);
    int code = wd < 0 ? sg_os_error() : 0;
    if (!code) {
        w->root_wd = wd;
        sg_fw_put(w, wd, sg_fw_copy("", 0), 0);
    }
    if (!code && w->all) {
        /* The folders under it are watched by their descriptors, which the system takes by their
           names in `/proc`: without it they cannot be, and the call says so. */
        int root = sg_fw_reach(w, "", 0);
        if (root < 0) code = sg_os_error();
        else {
            code = sg_fw_add(w, root, "", 0);
            if (code == ENOENT || code == ENOTDIR) code = ENOTSUP;
            close(root);
        }
        if (!code) code = sg_fw_scan(w, "", 0, NULL, true, sg_fw_first);
    }
    if (!code && pipe2(w->stop, O_NONBLOCK | O_CLOEXEC) != 0) code = sg_os_error();
    if (!code) {
        code = sg_thread_start(&w->thread, sg_fw_run, w, false);
        if (code) { close(w->stop[0]); close(w->stop[1]); }
    }
    if (code) close(w->fd);
    return code;
}
static void sg_fw_system_stop(sg_fw* w) {
    char one = 1;
    ssize_t written = write(w->stop[1], &one, 1);
    (void)written;
    sg_thread_join(w->thread);
    close(w->stop[0]);
    close(w->stop[1]);
    close(w->fd);
    for (int64_t i = 0; i < w->slots; i++) if (w->wds[i] > 0) free(w->rels[i]);
    free(w->wds);
    free(w->rels);
    free(w->rel_lens);
}
#elif defined(__APPLE__)
typedef void (*sg_fse_callback)(const void*, void*, size_t, void*, const uint32_t*, const uint64_t*);
typedef struct { long version; void* info; const void* retain; const void* release; const void* describe; } sg_fse_context;
/* FSEvents and the CoreFoundation values it takes, taken by name from CoreServices when the first
   watch starts, as the interpreter takes them (choice 2286): a program that could watch but does
   not loads nothing more, where linking the framework cost every start about a millisecond. */
#include <dlfcn.h>
static struct {
    void* (*create)(const void* allocator, sg_fse_callback callback, const sg_fse_context* context, const void* paths, uint64_t since, double latency, uint32_t flags);
    void (*set_queue)(void* stream, void* queue);
    unsigned char (*start)(void* stream);
    void (*stop)(void* stream);
    void (*invalidate)(void* stream);
    void (*release)(void* stream);
    const void* (*string)(const void* allocator, const char* path);
    const void* (*array)(const void* allocator, const void** values, long count, const void* callbacks);
    void (*cf_release)(const void* value);
    const void* callbacks;
    bool loaded;
} sg_fse;
static pthread_once_t sg_fse_once = PTHREAD_ONCE_INIT;
static void sg_fse_load(void) {
    void* services = dlopen("/System/Library/Frameworks/CoreServices.framework/CoreServices", RTLD_NOW);
    void* foundation = dlopen("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation", RTLD_NOW);
    if (!services || !foundation) return;
#define SG_FSE_FIND(field, handle, name) if (!(*(void**)&sg_fse.field = dlsym(handle, name))) return
    SG_FSE_FIND(create, services, "FSEventStreamCreate");
    SG_FSE_FIND(set_queue, services, "FSEventStreamSetDispatchQueue");
    SG_FSE_FIND(start, services, "FSEventStreamStart");
    SG_FSE_FIND(stop, services, "FSEventStreamStop");
    SG_FSE_FIND(invalidate, services, "FSEventStreamInvalidate");
    SG_FSE_FIND(release, services, "FSEventStreamRelease");
    SG_FSE_FIND(string, foundation, "CFStringCreateWithFileSystemRepresentation");
    SG_FSE_FIND(array, foundation, "CFArrayCreate");
    SG_FSE_FIND(cf_release, foundation, "CFRelease");
    SG_FSE_FIND(callbacks, foundation, "kCFTypeArrayCallBacks");
#undef SG_FSE_FIND
    sg_fse.loaded = true;
}
extern void* dispatch_queue_create(const char* label, void* attr);
extern void dispatch_sync_f(void* queue, void* context, void (*work)(void*));
extern void dispatch_release(void* object);
#define SG_FSE_MUST_SCAN 0x01u
#define SG_FSE_DROPPED 0x06u
#define SG_FSE_ROOT_CHANGED 0x20u
#define SG_FSE_CREATED 0x100u
#define SG_FSE_REMOVED 0x200u
#define SG_FSE_RENAMED 0x800u
/* Written: the data, the node, the information of the Finder, the owner, the extended attributes. */
#define SG_FSE_WRITTEN 0xF400u
/* A name the watcher knows, in a list of its slot. */
typedef struct sg_fse_known { struct sg_fse_known* next; uint64_t node; int64_t len; bool folder; char name[]; } sg_fse_known;
static uint64_t sg_fse_hash(const char* name, int64_t len) {
    uint64_t h = UINT64_C(1469598103934665603);
    for (int64_t i = 0; i < len; i++) h = (h ^ (uint8_t)name[i]) * UINT64_C(1099511628211);
    return h;
}
/* The link that holds the name, or the empty one at the end of its slot. */
static sg_fse_known** sg_fse_link(sg_fw* w, const char* name, int64_t len) {
    if (w->known_slots == 0) return NULL;
    sg_fse_known** at = &w->known[sg_fse_hash(name, len) & (uint64_t)(w->known_slots - 1)];
    while (*at && !((*at)->len == len && memcmp((*at)->name, name, (size_t)len) == 0)) at = &(*at)->next;
    return at;
}
static void sg_fse_know(sg_fw* w, const char* name, int64_t len, uint64_t node, bool folder) {
    if (w->known_count >= w->known_slots) {
        int64_t old = w->known_slots;
        sg_fse_known** table = w->known;
        w->known_slots = old ? old * 2 : 256;
        w->known = calloc((size_t)w->known_slots, sizeof *w->known);
        if (!w->known) abort();
        for (int64_t i = 0; i < old; i++) {
            for (sg_fse_known* k = table[i]; k;) {
                sg_fse_known* next = k->next;
                uint64_t slot = sg_fse_hash(k->name, k->len) & (uint64_t)(w->known_slots - 1);
                k->next = w->known[slot];
                w->known[slot] = k;
                k = next;
            }
        }
        free(table);
    }
    sg_fse_known** at = sg_fse_link(w, name, len);
    if (*at) {
        (*at)->node = node;
        (*at)->folder = folder;
        return;
    }
    sg_fse_known* k = malloc(sizeof *k + (size_t)len + 1);
    if (!k) abort();
    k->next = NULL;
    k->node = node;
    k->len = len;
    k->folder = folder;
    memcpy(k->name, name, (size_t)len);
    k->name[len] = 0;
    *at = k;
    w->known_count++;
}
/* The name is no longer known; with `under`, nor any under it (`""`: every name). */
static void sg_fse_forget(sg_fw* w, const char* name, int64_t len, bool under) {
    sg_fse_known** at = sg_fse_link(w, name, len);
    if (at && *at) {
        sg_fse_known* k = *at;
        *at = k->next;
        free(k);
        w->known_count--;
    }
    if (!under) return;
    for (int64_t i = 0; i < w->known_slots; i++) {
        for (sg_fse_known** link = &w->known[i]; *link;) {
            sg_fse_known* k = *link;
            if (len == 0 || (k->len > len && k->name[len] == '/' && memcmp(k->name, name, (size_t)len) == 0)) {
                *link = k->next;
                free(k);
                w->known_count--;
            } else {
                link = &k->next;
            }
        }
    }
}
static void sg_fse_learn(sg_fw* w, const char* rel, int64_t len, uint64_t node, bool folder) { sg_fse_know(w, rel, len, node, folder); }
/* A name that came in with a folder: told as made unless it is known already. */
static void sg_fse_made(sg_fw* w, const char* rel, int64_t len, uint64_t node, bool folder) {
    sg_fse_known** at = sg_fse_link(w, rel, len);
    if (at && *at && (*at)->node == node) return;
    sg_fw_push(w, 0, rel, len);
    sg_fse_know(w, rel, len, node, folder);
}
/* What the system says of the name of an event, `rel` under the watched folder, at the path
   FSEvents gave: a link at its end is told as itself, and none on the way is followed, so a name
   whose folder became a link is not there. A system that does not know the flag, and a path
   longer than it takes in one piece, have the folder that holds the name walked to. */
static int sg_fse_look(sg_fw* w, const char* path, const char* rel, int64_t len, struct stat* info) {
#if defined(AT_SYMLINK_NOFOLLOW_ANY)
    if (fstatat(AT_FDCWD, path, info, AT_SYMLINK_NOFOLLOW_ANY) == 0) return 0;
    if (errno != EINVAL && errno != ENAMETOOLONG) return -1;
#else
    (void)path;
#endif
    int64_t above = sg_fw_above(rel, len);
    int dir = sg_fw_reach(w, rel, above);
    if (dir < 0) return -1;
    char* name = sg_fw_copy(rel + (above ? above + 1 : 0), len - (above ? above + 1 : 0));
    int got = fstatat(dir, name, info, AT_SYMLINK_NOFOLLOW);
    free(name);
    close(dir);
    return got;
}
static void sg_fse_event(sg_fw* w, const char* path, uint32_t flags) {
    if (flags & SG_FSE_ROOT_CHANGED) {
        struct stat info;
        if (stat(w->root, &info) != 0 || info.st_dev != w->dev || info.st_ino != w->ino) sg_fw_end(w);
        return;
    }
    int64_t n = (int64_t)strlen(path);
    while (n > 1 && path[n - 1] == '/') n--;
    const char* rel = NULL;
    int64_t len = 0;
    if (n >= w->real_len && memcmp(path, w->real, (size_t)w->real_len) == 0 && (n == w->real_len || path[w->real_len] == '/')) {
        rel = n == w->real_len ? "" : path + w->real_len + 1;
        len = n == w->real_len ? 0 : n - w->real_len - 1;
    }
    if (flags & (SG_FSE_MUST_SCAN | SG_FSE_DROPPED)) {
        if (!rel) { rel = ""; len = 0; }
        /* What is under it is learnt again, as the program will list it; then the lost change is
           told (choice 2428). Told first, a name the program made on it could be learnt here
           and its event then taken for no change: what is made after the program took it is told. */
        sg_fse_forget(w, rel, len, true);
        (void)sg_fw_scan(w, rel, len, sg_fse_learn, w->all, NULL);
        sg_fw_push(w, 3, rel, len);
        return;
    }
    if (!rel || len == 0 || (!w->all && memchr(rel, '/', (size_t)len))) return;
    sg_fse_known** at = sg_fse_link(w, rel, len);
    sg_fse_known* k = at ? *at : NULL;
    struct stat info;
    if (sg_fse_look(w, path, rel, len, &info) != 0) {
        if (k) {
            bool folder = k->folder;
            sg_fw_push(w, 1, rel, len);
            sg_fse_forget(w, rel, len, folder);
        }
        return;
    }
    bool folder = S_ISDIR(info.st_mode);
    if (k && k->node == (uint64_t)info.st_ino) {
        if (!folder && (flags & SG_FSE_WRITTEN)) sg_fw_push(w, 2, rel, len);
        return;
    }
    /* Another file at the name: the one before went. */
    if (k) {
        bool was = k->folder;
        sg_fw_push(w, 1, rel, len);
        sg_fse_forget(w, rel, len, was);
    }
    sg_fw_push(w, 0, rel, len);
    sg_fse_know(w, rel, len, (uint64_t)info.st_ino, folder);
    if (folder && w->all) (void)sg_fw_scan(w, rel, len, sg_fse_made, true, NULL);
}
static void sg_fse_told(const void* stream, void* info, size_t count, void* paths, const uint32_t* flags, const uint64_t* ids) {
    (void)stream;
    (void)ids;
    sg_fw* w = info;
    sg_mtx_lock(&w->lock);
    bool stopped = w->stopped;
    sg_mtx_unlock(&w->lock);
    if (stopped) return;
    for (size_t i = 0; i < count; i++) sg_fse_event(w, ((const char**)paths)[i], flags[i]);
}
static void sg_fse_nothing(void* unused) { (void)unused; }
static int sg_fw_system(sg_fw* w) {
    char* real = realpath(w->root, NULL);
    if (!real) return sg_os_error();
    w->real_len = (int64_t)strlen(real);
    w->real = malloc((size_t)w->real_len + 1);
    if (!w->real) abort();
    memcpy(w->real, real, (size_t)w->real_len + 1);
    (free)(real);
    /* What is there now is known before the stream starts: an event of it is no change. */
    pthread_once(&sg_fse_once, sg_fse_load);
    if (!sg_fse.loaded) { free(w->real); return ENOTSUP; }
    (void)sg_fw_scan(w, "", 0, sg_fse_learn, w->all, NULL);
    const void* name = sg_fse.string(NULL, w->real);
    const void* paths = sg_fse.array(NULL, &name, 1, sg_fse.callbacks);
    sg_fse_context context = { 0, w, NULL, NULL, NULL };
    /* 10 ms of gathering, the first event after a quiet time told at once (`NoDefer`); the folder
       itself watched (`WatchRoot`); an event of each file (`FileEvents`). */
    w->stream = sg_fse.create(NULL, sg_fse_told, &context, paths, UINT64_MAX, 0.01, 0x02 | 0x04 | 0x10);
    sg_fse.cf_release(paths);
    sg_fse.cf_release(name);
    if (!w->stream) { sg_fse_forget(w, "", 0, true); free(w->known); free(w->real); return ENOMEM; }
    w->queue = dispatch_queue_create("sg.watch", NULL);
    sg_fse.set_queue(w->stream, w->queue);
    if (!sg_fse.start(w->stream)) {
        sg_fse.invalidate(w->stream);
        sg_fse.release(w->stream);
        dispatch_release(w->queue);
        sg_fse_forget(w, "", 0, true);
        free(w->known);
        free(w->real);
        return EIO;
    }
    return 0;
}
static void sg_fw_system_stop(sg_fw* w) {
    sg_mtx_lock(&w->lock);
    w->stopped = true;
    sg_mtx_unlock(&w->lock);
    sg_fse.stop(w->stream);
    sg_fse.invalidate(w->stream);
    /* Once the queue has run what it had, the callback runs no more. */
    dispatch_sync_f(w->queue, NULL, sg_fse_nothing);
    sg_fse.release(w->stream);
    dispatch_release(w->queue);
    sg_fse_forget(w, "", 0, true);
    free(w->known);
    free(w->real);
}
#elif defined(_WIN32)
typedef BOOL (WINAPI* sg_read_changes)(HANDLE, void*, DWORD, BOOL, DWORD, DWORD*, OVERLAPPED*, void*, int);
/* A path under the folder, `dir` and `name` joined, in a block of its own. */
static wchar_t* sg_fw_wjoin(const wchar_t* dir, size_t dir_len, const wchar_t* name, size_t name_len) {
    wchar_t* out = malloc((dir_len + 1 + name_len + 1) * sizeof(wchar_t));
    if (!out) abort();
    size_t n = 0;
    if (dir_len > 0) {
        memcpy(out, dir, dir_len * sizeof(wchar_t));
        n = dir_len;
        if (dir[dir_len - 1] != L'\\') out[n++] = L'\\';
    }
    memcpy(out + n, name, name_len * sizeof(wchar_t));
    out[n + name_len] = 0;
    return out;
}
/* The bytes of a name of Windows, as the program's names are (WTF-8), told as `kind`. */
static void sg_fw_wpush(sg_fw* w, uint8_t kind, const wchar_t* name, size_t len) {
    int64_t n = 0;
    char* bytes = sg_owned_from_wide(name, (int64_t)len, &n);
    sg_fw_push(w, kind, bytes, n);
    free(bytes);
}
typedef struct { wchar_t* name; size_t len; } sg_fw_wfound;
static int sg_fw_worder(const void* x, const void* y) {
    const sg_fw_wfound* a = x;
    const sg_fw_wfound* b = y;
    return wcscmp(a->name, b->name);
}
/* What is in the folder `rel` and in every folder in it, told as made; a link is not followed.
   A link to a folder is made as a folder that becomes a link after, and its change may be told
   between the two: each folder is opened without following a link, looked at through that
   handle, and listed through the same handle, so a folder that became a link is not read
   through it, whenever it became one. */
static void sg_fw_wscan(sg_fw* w, const wchar_t* rel, size_t rel_len) {
    sg_fw_wfound* stack = NULL;
    int64_t depth = 0, room = 0;
    stack = sg_grow(stack, &room, sizeof *stack, _Alignof(sg_fw_wfound));
    stack[depth++] = (sg_fw_wfound){ sg_fw_wjoin(L"", 0, rel, rel_len), rel_len };
    uint8_t* buffer = malloc(65536);
    if (!buffer) abort();
    while (depth > 0) {
        sg_fw_wfound dir = stack[--depth];
        wchar_t* path = sg_fw_wjoin(w->root, wcslen(w->root), dir.name, dir.len);
        HANDLE h = CreateFileW(path, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL,
                               OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
        free(path);
        BY_HANDLE_FILE_INFORMATION info;
        if (h == INVALID_HANDLE_VALUE) { free(dir.name); continue; }
        if (!GetFileInformationByHandle(h, &info) || !(info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) {
            CloseHandle(h);
            free(dir.name);
            continue;
        }
        sg_fw_wfound* found = NULL;
        bool* folders = NULL;
        int64_t n = 0, cap = 0, fcap = 0;
        while (GetFileInformationByHandleEx(h, FileIdBothDirectoryInfo, buffer, 65536)) {
            const FILE_ID_BOTH_DIR_INFO* e = (const FILE_ID_BOTH_DIR_INFO*)buffer;
            for (;;) {
                const wchar_t* d = e->FileName;
                size_t len = e->FileNameLength / sizeof(wchar_t);
                if (!(len == 1 && d[0] == L'.') && !(len == 2 && d[0] == L'.' && d[1] == L'.')) {
                    if (n == cap) found = sg_grow(found, &cap, sizeof *found, _Alignof(sg_fw_wfound));
                    if (n == fcap) folders = sg_grow(folders, &fcap, sizeof *folders, _Alignof(bool));
                    found[n].name = sg_fw_wjoin(dir.name, dir.len, d, len);
                    found[n].len = dir.len ? dir.len + 1 + len : len;
                    folders[n++] = (e->FileAttributes & FILE_ATTRIBUTE_DIRECTORY) && !(e->FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT);
                }
                if (!e->NextEntryOffset) break;
                e = (const FILE_ID_BOTH_DIR_INFO*)((const uint8_t*)e + e->NextEntryOffset);
            }
        }
        CloseHandle(h);
        free(dir.name);
        for (int64_t i = 0; i < n; i++) {
            sg_fw_wpush(w, 0, found[i].name, found[i].len);
            if (folders[i]) {
                if (depth == room) stack = sg_grow(stack, &room, sizeof *stack, _Alignof(sg_fw_wfound));
                stack[depth++] = found[i];
            } else {
                free(found[i].name);
            }
        }
        free(found);
        free(folders);
    }
    free(buffer);
    free(stack);
}
/* The final path of the open folder, in a block of its own, to tell when it was moved away. */
static wchar_t* sg_fw_final(HANDLE h) {
    DWORD n = GetFinalPathNameByHandleW(h, NULL, 0, 0);
    wchar_t* out = malloc(((size_t)n + 1) * sizeof(wchar_t));
    if (!out) abort();
    if (n == 0 || GetFinalPathNameByHandleW(h, out, n + 1, 0) == 0) out[0] = 0;
    return out;
}
#define SG_FW_BLOCK 65536
/* The thread: it waits for the changes until the event says stop, or the folder is gone. */
static SG_THREAD_MAIN(sg_fw_run, arg) {
    sg_fw* w = arg;
    sg_read_changes read = (sg_read_changes)w->read;
    DWORD filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_ATTRIBUTES | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
    for (bool first = true;; first = false) {
        OVERLAPPED o;
        memset(&o, 0, sizeof o);
        o.hEvent = w->done;
        ResetEvent(w->done);
        /* 2: `ReadDirectoryNotifyExtendedInformation`, which says whether each is a folder. Windows
           keeps the changes from the first call on, so the watch starts once it is made. */
        BOOL asked = read(w->dir, w->block, SG_FW_BLOCK, w->all, filter, NULL, &o, NULL, 2);
        if (first) SetEvent(w->armed);
        if (!asked) { sg_fw_end(w); break; }
        HANDLE both[2] = { w->done, w->stop };
        DWORD got = 0;
        if (WaitForMultipleObjects(2, both, FALSE, INFINITE) == WAIT_OBJECT_0 + 1) {
            CancelIoEx(w->dir, &o);
            GetOverlappedResult(w->dir, &o, &got, TRUE);
            break;
        }
        if (!GetOverlappedResult(w->dir, &o, &got, TRUE)) {
            DWORD error = GetLastError();
            if (error == ERROR_NOTIFY_ENUM_DIR) { sg_fw_push(w, 3, "", 0); continue; }
            if (error != ERROR_OPERATION_ABORTED) sg_fw_end(w);
            break;
        }
        if (got == 0) { sg_fw_push(w, 3, "", 0); continue; }
        const uint8_t* bytes = w->block;
        for (size_t at = 0;;) {
            /* `FILE_NOTIFY_EXTENDED_INFORMATION`: the offset of the next, the action, the
               attributes at 56, the length of the name at 80 and the name at 84. */
            DWORD next, action, attributes, length;
            memcpy(&next, bytes + at, 4);
            memcpy(&action, bytes + at + 4, 4);
            memcpy(&attributes, bytes + at + 56, 4);
            memcpy(&length, bytes + at + 80, 4);
            size_t len = length / sizeof(wchar_t);
            wchar_t* name = malloc((len + 1) * sizeof(wchar_t));
            if (!name) abort();
            memcpy(name, bytes + at + 84, length);
            name[len] = 0;
            bool folder = (attributes & FILE_ATTRIBUTE_DIRECTORY) && !(attributes & FILE_ATTRIBUTE_REPARSE_POINT);
            switch (action) {
            case FILE_ACTION_ADDED:
            case FILE_ACTION_RENAMED_NEW_NAME:
                sg_fw_wpush(w, 0, name, len);
                if (folder && w->all) sg_fw_wscan(w, name, len);
                break;
            case FILE_ACTION_REMOVED:
            case FILE_ACTION_RENAMED_OLD_NAME:
                sg_fw_wpush(w, 1, name, len);
                break;
            case FILE_ACTION_MODIFIED:
                if (!(attributes & FILE_ATTRIBUTE_DIRECTORY)) sg_fw_wpush(w, 2, name, len);
                break;
            }
            free(name);
            if (next == 0) break;
            at += next;
        }
        /* A folder moved away keeps its handle, and its changes would come under the old name:
           it is gone for the watcher. */
        wchar_t* now = sg_fw_final(w->dir);
        DWORD attributes = GetFileAttributesW(w->root);
        bool moved = wcscmp(now, w->first) != 0 || attributes == INVALID_FILE_ATTRIBUTES || !(attributes & FILE_ATTRIBUTE_DIRECTORY);
        free(now);
        if (moved) { sg_fw_end(w); break; }
    }
    return SG_THREAD_END;
}
static int sg_fw_system(sg_fw* w) {
    HMODULE kernel = GetModuleHandleW(L"kernel32.dll");
    FARPROC found = kernel ? GetProcAddress(kernel, "ReadDirectoryChangesExW") : NULL;
    if (!found) return ERROR_CALL_NOT_IMPLEMENTED;
    memcpy(&w->read, &found, sizeof found);
    w->dir = CreateFileW(w->root, FILE_LIST_DIRECTORY, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, NULL);
    if (w->dir == INVALID_HANDLE_VALUE) return sg_win_error();
    BY_HANDLE_FILE_INFORMATION info;
    if (!GetFileInformationByHandle(w->dir, &info) || !(info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)) { CloseHandle(w->dir); return ERROR_DIRECTORY; }
    w->stop = CreateEventW(NULL, TRUE, FALSE, NULL);
    w->done = CreateEventW(NULL, TRUE, FALSE, NULL);
    w->armed = CreateEventW(NULL, TRUE, FALSE, NULL);
    w->block = malloc(SG_FW_BLOCK);
    if (!w->stop || !w->done || !w->armed || !w->block) abort();
    w->first = sg_fw_final(w->dir);
    int code = sg_thread_start(&w->thread, sg_fw_run, w, false);
    if (code) {
        CloseHandle(w->stop);
        CloseHandle(w->done);
        CloseHandle(w->armed);
        CloseHandle(w->dir);
        free(w->block);
        free(w->first);
        return code;
    }
    WaitForSingleObject(w->armed, INFINITE);
    return 0;
}
static void sg_fw_system_stop(sg_fw* w) {
    SetEvent(w->stop);
    sg_thread_join(w->thread);
    CloseHandle(w->stop);
    CloseHandle(w->done);
    CloseHandle(w->armed);
    CloseHandle(w->dir);
    free(w->block);
    free(w->first);
}
#endif
/* `System.watchStart(path, all)`: 0 and the watcher in `*id`, or the code of the system. A path
   that is not a folder is not a directory. */
static int sg_fw_start(sg_str path, bool all, int64_t* id) {
    int code = 0;
    sg_fw* w = calloc(1, sizeof *w);
    if (!w) abort();
    w->all = all;
#if defined(_WIN32)
    wchar_t* given = sg_wide(path, &code);
    if (!given) { free(w); return code; }
    DWORD attributes = GetFileAttributesW(given);
    if (attributes == INVALID_FILE_ATTRIBUTES) code = sg_win_refine(given, sg_win_error());
    else if (!(attributes & FILE_ATTRIBUTE_DIRECTORY)) code = ERROR_DIRECTORY;
    if (!code && wcsncmp(given, L"\\\\?\\", 4) != 0) {
        DWORD full = GetFullPathNameW(given, 0, NULL, NULL);
        wchar_t* plain = malloc(((size_t)full + 1) * sizeof(wchar_t));
        if (!plain) abort();
        if (full == 0 || GetFullPathNameW(given, full + 1, plain, NULL) == 0) code = sg_win_error();
        else {
            /* `\\server\share` is `\\?\UNC\server\share`. */
            bool unc = plain[0] == L'\\' && plain[1] == L'\\';
            wchar_t* whole = malloc((wcslen(plain) + 8) * sizeof(wchar_t));
            if (!whole) abort();
            wcscpy(whole, unc ? L"\\\\?\\UNC" : L"\\\\?\\");
            wcscat(whole, unc ? plain + 1 : plain);
            free(given);
            given = whole;
        }
        free(plain);
    }
    if (code) { free(given); free(w); return code; }
    /* No `\` at the end: a name under it is joined after one. */
    size_t n = wcslen(given);
    while (n > 7 && given[n - 1] == L'\\') given[--n] = 0;
    w->root = given;
#else
    char* given = sg_path(path, &code);
    if (!given) { free(w); return code; }
    struct stat info;
    if (stat(given, &info) != 0) code = sg_os_error();
    else if (!S_ISDIR(info.st_mode)) code = ENOTDIR;
    if (code) { free(given); free(w); return code; }
    w->root = given;
    w->dev = info.st_dev;
    w->ino = info.st_ino;
    w->root_len = (int64_t)strlen(given);
    /* No `/` at the end: a name under it is joined after one. */
    while (w->root_len > 1 && given[w->root_len - 1] == '/') given[--w->root_len] = 0;
#endif
    sg_mtx_init(&w->lock);
    sg_cnd_init(&w->came);
    code = sg_fw_system(w);
    if (code) {
        sg_cnd_destroy(&w->came);
        sg_mtx_destroy(&w->lock);
        free(w->root);
#if defined(__linux__)
        for (int64_t i = 0; i < w->slots; i++) if (w->wds[i] > 0) free(w->rels[i]);
        free(w->wds);
        free(w->rels);
        free(w->rel_lens);
#endif
        free(w);
        return code;
    }
    *id = (int64_t)(intptr_t)w;
    return 0;
}
/* `System.watchStop(watcher)`: the side of the system stops before this returns. */
static void sg_fw_stop(int64_t id) {
    sg_fw* w = (sg_fw*)(intptr_t)id;
    sg_fw_system_stop(w);
    for (int64_t i = 0; i < w->count; i++) free(w->items[i].name);
    free(w->items);
    free(w->root);
    sg_cnd_destroy(&w->came);
    sg_mtx_destroy(&w->lock);
    free(w);
}
#if SG_FW_ASYNC
/* `await System.watchWaitAsync(watcher, read token)`, in the frame of the task: `state` is
   SG_WAITING, SG_OVER (a change is kept, or the folder is gone) or SG_CANCELLED. */
typedef struct sg_fw_wait { sg_wait w; sg_fw* x; int state; } sg_fw_wait;
/* The lock of the watcher is held, and a change came: the task that awaits one goes on. */
static void sg_fw_tell(sg_fw* w) {
    sg_mtx_lock(&sg_clock_lock);
    sg_fw_wait* t = w->waiter;
    sg_task* job = NULL;
    if (t) {
        w->waiter = NULL;
        sg_wait_unlink(&t->w);
        __atomic_store_n(&t->w.d.state, SG_OVER, __ATOMIC_RELEASE);
        job = t->w.d.job;
        __atomic_store_n(&t->w.settled, 2, __ATOMIC_RELEASE);
    }
    sg_mtx_unlock(&sg_clock_lock);
    if (job) {
        SG_WAKE_PAUSE();
        sg_wake(job);
        sg_wait_end(&t->w);
    }
}
/* A cancel, under the clock's lock: the task goes on, and the change that comes later stays. */
static void sg_fw_cut(sg_delay* d) {
    sg_fw_wait* t = (sg_fw_wait*)d;
    t->x->waiter = NULL;
    sg_task* job = d->job;
    __atomic_store_n(&t->w.settled, 2, __ATOMIC_RELEASE);
    SG_WAKE_PAUSE();
    sg_wake(job);
    sg_wait_end(&t->w);
}
static void sg_fw_wait_start(sg_fw_wait* t, int64_t id, sg_cancel* token) {
    t->x = (sg_fw*)(intptr_t)id;
    sg_wait_init(&t->w, sg_fw_cut);
    if (sg_cancelled(token) || sg_job_cut()) { t->state = SG_CANCELLED; return; }
    sg_mtx_lock(&t->x->lock);
    if (t->x->count > 0 || t->x->ended) {
        t->state = SG_OVER;
    } else {
        sg_mtx_lock(&sg_clock_lock);
        if (token && token->cancelled) {
            t->state = SG_CANCELLED;
        } else {
            if (token) sg_wait_link(&t->w, token);
            t->x->waiter = t;
            t->state = SG_WAITING;
            sg_wait_hold(&t->w);
        }
        sg_mtx_unlock(&sg_clock_lock);
    }
    sg_mtx_unlock(&t->x->lock);
}
static bool sg_fw_wait_ready(sg_fw_wait* t) {
    if (t->state == SG_WAITING) {
        if (!sg_wait_settled(&t->w)) return false;
        t->state = sg_wait_state(&t->w);
    }
    return true;
}
#endif
