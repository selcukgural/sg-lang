#if !defined(_WIN32)
#include <sched.h>
#endif
/* `done`: 0 while the work goes on, 2 while its thread wakes the task, 1 once it has let go of it. */
typedef struct sg_io {
    struct sg_io* next;
    sg_task* job;
    void (*work)(struct sg_io*);
    int done;
} sg_io;
#define SG_IO_MOST 512
#define SG_IO_KEEP_NS ((int64_t)10 * 1000000000)
static sg_mtx sg_io_lock = SG_MTX_INIT;
static sg_cnd sg_io_wait;
static bool sg_io_started = false;
static sg_io* sg_io_first = NULL;
static sg_io* sg_io_last = NULL;
static int64_t sg_io_queued = 0;
static int sg_io_threads = 0;
static int sg_io_idle = 0;
static SG_THREAD_MAIN(sg_io_main, unused) {
    (void)unused;
    sg_mtx_lock(&sg_io_lock);
    for (;;) {
        if (!sg_io_first) {
            sg_io_idle++;
            bool told = sg_cnd_wait_ns(&sg_io_wait, &sg_io_lock, SG_IO_KEEP_NS);
            sg_io_idle--;
            if (!sg_io_first && !told) break;
            continue;
        }
        sg_io* io = sg_io_first;
        sg_io_first = io->next;
        if (!sg_io_first) sg_io_last = NULL;
        sg_io_queued--;
        sg_mtx_unlock(&sg_io_lock);
        /* Once it is marked done, the task may go on and its frame be gone: the task to wake is
           read first. */
        sg_task* job = io->job;
        io->work(io);
        /* Work without a task (`sg_far`) has told whoever waits, and may be gone. A task that
           sees its work done may go on, end and be freed: while it is being woken, `done` is 2,
           and a task that sees 2 waits for the 1 that is this thread's last touch of it. */
        if (job) {
            __atomic_store_n(&io->done, 2, __ATOMIC_RELEASE);
            sg_wake(job);
            __atomic_store_n(&io->done, 1, __ATOMIC_RELEASE);
        }
        /* The work held one of the count of what could end a wait (`sg_awake`) since it was
           handed over; whoever waits for it is woken now. */
        sg_outside_end();
        sg_mtx_lock(&sg_io_lock);
    }
    sg_io_threads--;
    sg_mtx_unlock(&sg_io_lock);
    return SG_THREAD_END;
}
/* The async task running now hands the work over and then waits until it is done. A thread is
   started when the work queued is more than the threads that have nothing to do; a system that
   refuses one is a panic only when there is no thread at all, otherwise the work waits for one. */
static void sg_io_put(sg_io* io, void (*work)(sg_io*), sg_task* job, const char* loc) {
    io->job = job;
    io->work = work;
    io->next = NULL;
    io->done = 0;
    sg_outside_hold();
    sg_mtx_lock(&sg_io_lock);
    if (!sg_io_started) {
        sg_cnd_init_timed(&sg_io_wait);
        sg_io_started = true;
    }
    if (sg_io_last) sg_io_last->next = io;
    else sg_io_first = io;
    sg_io_last = io;
    sg_io_queued++;
    if (sg_io_queued > sg_io_idle && sg_io_threads < SG_IO_MOST) {
        sg_thread thread;
        int code = sg_thread_start(&thread, sg_io_main, NULL, true);
        if (code == 0) sg_io_threads++;
        else if (sg_io_threads == 0) sg_refused(code, "input and output", loc);
    }
    if (sg_io_idle > 0) sg_cnd_signal(&sg_io_wait);
    sg_mtx_unlock(&sg_io_lock);
}
static inline void sg_io_start(sg_io* io, void (*work)(sg_io*), const char* loc) { sg_io_put(io, work, sg_job_now, loc); }
static inline bool sg_io_done(sg_io* io) {
    int done;
    while ((done = __atomic_load_n(&io->done, __ATOMIC_ACQUIRE)) == 2) sg_yield();
    return done;
}

/* A wait of an async task, in its frame: for a socket (`fd`, on the loop of the network) or for
   work on a thread that the task may leave (`away`; not `far`, which Windows' headers take as a word of their own). The delay is what a cancel ends, on the list
   of its token, and what holds the task to wake. Whoever ends the wait sets `settled` to 2, wakes
   the task and sets it to 1 last, and only then does the task go on: until then the wait, and
   the task, may still be looked at. A task that sees 2 waits for the 1. */
typedef struct sg_wait {
    sg_delay d;
    union { int fd; struct sg_far* away; } on;
    bool write;
    /* The end of a program (`fd` its number on macOS, its pidfd on Linux), see `PROCESS_ASYNC_RUNTIME`. */
    bool proc;
    bool told;
    /* The token it was put on the list of, kept when it leaves the list: whose lock the loop and
       an end of the wait by its own task take to end it (1874). */
    struct sg_cancel* told_by;
    /* In the slot of its socket, where the loop and a cancel take it out (see `NET_ASYNC_RUNTIME`). */
    bool listed;
    struct sg_wait* after;
    int settled;
    /* Set last before the socket goes on the loop, and read first by the loop: what was written
       of the wait before is seen there (the sanitizer does not see it through the system). */
    int posted;
    struct sg_wait* cut;
    /* Holds one of the count of what could end a wait (`sg_awake`) while a socket, another
       program or a signal is waited for: taken where the wait goes on the loop or the list that
       ends it, let go by whoever ends it, after it woke the task (`sg_wait_end`). */
    bool held;
} sg_wait;
/* Whoever ended the wait lets the task go on: `settled` 1 is its last touch of the wait, and a
   count the wait held is let go after it, the task woken by then. */
static inline void sg_wait_end(sg_wait* w) {
    /* Atomic: the loop may see the wait through the system alone (see `posted`). */
    bool held = __atomic_load_n(&w->held, __ATOMIC_RELAXED);
    __atomic_store_n(&w->settled, 1, __ATOMIC_RELEASE);
    if (held) sg_outside_end();
}
static inline void sg_wait_hold(sg_wait* w) {
    __atomic_store_n(&w->held, true, __ATOMIC_RELAXED);
    sg_outside_hold();
}
static inline void sg_wait_unhold(sg_wait* w) {
    __atomic_store_n(&w->held, false, __ATOMIC_RELAXED);
    sg_outside_end();
}
/* The task running now was let go by an exit with an error, and its wait is not over: it ends
   as a cancel of a token would end it, under the clock's lock (1692). Its own task does it, so the
   wait is not touched by another thread while it may be used again. A wait the loop or a thread
   is waking already is left to them; the next wait of the task sees the mark. */
static void sg_wait_cut_now(sg_wait* w) {
    sg_mtx_lock(&sg_clock_lock);
    sg_cancel* token = w->told_by;
    if (token) sg_mtx_lock(&token->lock);
    if (w->d.state == SG_WAITING) {
        if (w->d.at >= 0) sg_heap_remove(&w->d);
        sg_delay_end_listed(&w->d, SG_CANCELLED);
    }
    if (token) sg_mtx_unlock(&token->lock);
    sg_mtx_unlock(&sg_clock_lock);
}
static inline bool sg_wait_settled(sg_wait* w) {
    int settled = __atomic_load_n(&w->settled, __ATOMIC_ACQUIRE);
    if (settled == 0) {
        SG_LINGER();
        settled = __atomic_load_n(&w->settled, __ATOMIC_ACQUIRE);
        if (settled == 0) {
            if (!sg_job_cut()) return false;
            sg_wait_cut_now(w);
            settled = __atomic_load_n(&w->settled, __ATOMIC_ACQUIRE);
            if (settled == 0) return false;
        }
    }
    /* Its waker is waking it: the task goes on at the 1 that is the waker's last touch. */
    while (settled == 2) {
        sg_yield();
        settled = __atomic_load_n(&w->settled, __ATOMIC_ACQUIRE);
    }
    return true;
}
static inline int sg_wait_state(sg_wait* w) { return __atomic_load_n(&w->d.state, __ATOMIC_ACQUIRE); }
static void sg_wait_init(sg_wait* w, void (*over)(sg_delay*)) {
    w->d.job = sg_job_now;
    w->d.over = over;
    w->d.token = NULL;
    w->d.at = -1;
    w->d.prev = w->d.next = NULL;
    w->d.state = SG_WAITING;
    w->settled = 0;
    w->cut = NULL;
    w->proc = false;
    w->listed = false;
    w->after = NULL;
    w->told_by = NULL;
    w->held = false;
}
/* The token's lock is held: the wait is put on the list of its token. */
static void sg_wait_link_listed(sg_wait* w, sg_cancel* token) {
    w->told_by = token;
    w->d.token = token;
    w->d.next = token->first;
    if (token->first) token->first->prev = &w->d;
    token->first = &w->d;
}
/* The token's lock is held: the wait leaves its token's list, if it is on it. */
static void sg_wait_unlink_listed(sg_wait* w) {
    sg_delay* d = &w->d;
    if (!d->token) return;
    if (d->prev) d->prev->next = d->next;
    else d->token->first = d->next;
    if (d->next) d->next->prev = d->prev;
    d->token = NULL;
}
/* The clock's lock is held, which a cancel takes first; the token's is taken here. */
static void sg_wait_link(sg_wait* w, sg_cancel* token) {
    sg_mtx_lock(&token->lock);
    sg_wait_link_listed(w, token);
    sg_mtx_unlock(&token->lock);
}
static void sg_wait_unlink(sg_wait* w) {
    sg_cancel* token = w->told_by;
    if (!token) return;
    sg_mtx_lock(&token->lock);
    sg_wait_unlink_listed(w);
    sg_mtx_unlock(&token->lock);
}

/* Work on a thread of input and output that the async task waiting for it may leave: a cancel
   wakes the task at once, and the work goes on to its end and is then let go of (`lost`). One
   that is waited for to its end is the task's if `keep`, which frees it; otherwise the thread
   frees it once it has woken the task. */
typedef struct sg_far {
    sg_io io;
    sg_wait* waiter;
    void (*run)(struct sg_far*);
    void (*lost)(struct sg_far*);
    bool keep;
} sg_far;
static void sg_far_main(sg_io* io) {
    sg_far* f = (sg_far*)io;
    /* A task woken below may free the work at once: nothing of it is read after. */
    bool keep = f->keep;
    f->run(f);
    sg_mtx_lock(&sg_clock_lock);
    sg_wait* w = f->waiter;
    f->waiter = NULL;
    sg_task* job = NULL;
    if (w) {
        sg_wait_unlink(w);
        __atomic_store_n(&w->d.state, SG_OVER, __ATOMIC_RELEASE);
        job = w->d.job;
        __atomic_store_n(&w->settled, 2, __ATOMIC_RELEASE);
    }
    sg_mtx_unlock(&sg_clock_lock);
    if (w && keep) {
        SG_WAKE_PAUSE();
        sg_wake(job);
        sg_wait_end(w);
        return;
    }
    if (!w && f->lost) f->lost(f);
    free(f);
    if (w) {
        SG_WAKE_PAUSE();
        sg_wake(job);
        sg_wait_end(w);
    }
}
/* A cancel, under the clock's lock: the work is left to its thread, and the task goes on. */
static void sg_far_cut(sg_delay* d) {
    sg_wait* w = (sg_wait*)d;
    w->on.away->waiter = NULL;
    sg_task* job = d->job;
    __atomic_store_n(&w->settled, 2, __ATOMIC_RELEASE);
    SG_WAKE_PAUSE();
    sg_wake(job);
    sg_wait_end(w);
}
/* The task running now waits for `f`, which then starts: SG_WAITING, or SG_CANCELLED when the
   token is cancelled (the work does not start, and is freed). */
static int sg_far_start(sg_far* f, sg_wait* w, sg_cancel* token, const char* loc) {
    sg_wait_init(w, sg_far_cut);
    w->on.away = f;
    sg_mtx_lock(&sg_clock_lock);
    if ((token && token->cancelled) || sg_job_cut()) {
        sg_mtx_unlock(&sg_clock_lock);
        free(f);
        return SG_CANCELLED;
    }
    if (token) sg_wait_link(w, token);
    f->waiter = w;
    sg_mtx_unlock(&sg_clock_lock);
    sg_io_put(&f->io, sg_far_main, NULL, loc);
    return SG_WAITING;
}

/* The input, when it can make the program wait (a pipe, a terminal): an async read that its
   block cannot answer has a thread read once into the free end of the block, and waits for it.
   A cancel ends the wait; what the thread reads stays in the block for the next read. One
   thread is out at a time, and one task waits for it; another task reads on a thread of its own,
   as a read of a file does. */
typedef struct { sg_far away; uint8_t* into; int64_t room; } sg_in_fill;
static int sg_in_waits_now = -1;
static bool sg_in_failed = false;
static inline bool sg_in_waits(void) {
    if (sg_in_waits_now < 0) {
#if defined(_WIN32)
        sg_in_waits_now = GetFileType(sg_handle(0)) != FILE_TYPE_DISK;
#else
        struct stat info;
        sg_in_waits_now = !(fstat(0, &info) == 0 && S_ISREG(info.st_mode));
#endif
    }
    return sg_in_waits_now;
}
static void sg_in_fill_run(sg_far* f) {
    sg_in_fill* x = (sg_in_fill*)f;
    if (sg_in_terminal < 0) sg_in_terminal = sg_sys_terminal(0);
    int64_t got = 0;
    int code = sg_sys_read(0, x->into, x->room, &got);
    sg_mtx_lock(&sg_in_lock);
    if (code) sg_in_failed = true;
    else if (got > 0) sg_stdin.len += got;
    else sg_stdin.ended = true;
    sg_in_filling = NULL;
    sg_cnd_broadcast(&sg_in_filled);
    sg_mtx_unlock(&sg_in_lock);
}
/* `sg_in_lock` is held, and the block cannot answer the read: SG_WAITING when the task waits for
   the thread that fills it, SG_CANCELLED, SG_OVER when it can be looked at again, or -1 when the
   read is to be done on a thread (the block is full, another task waits, or an error came). */
static int sg_in_wait(sg_wait* w, sg_cancel* token, const char* loc) {
    if (sg_cancelled(token) || sg_job_cut()) return SG_CANCELLED;
    sg_in_fill* f = sg_in_filling;
    bool start = false;
    if (!f) {
        if (sg_in_failed) { sg_in_failed = false; return -1; }
        if (sg_stdin.ended) return SG_OVER;
        if (sg_stdin.at > 0) {
            memmove(sg_stdin.block, sg_stdin.block + sg_stdin.at, (size_t)(sg_stdin.len - sg_stdin.at));
            sg_stdin.len -= sg_stdin.at;
            sg_stdin.at = 0;
        }
        if (sg_stdin.len == 65536) return -1;
        f = calloc(1, sizeof *f);
        if (!f) abort();
        f->away.run = sg_in_fill_run;
        f->into = sg_stdin.block + sg_stdin.len;
        f->room = 65536 - sg_stdin.len;
        sg_in_filling = f;
        start = true;
        if (sg_in_terminal < 0) sg_in_terminal = sg_sys_terminal(0);
        if (sg_in_terminal) sg_out_flush();
    }
    sg_wait_init(w, sg_far_cut);
    w->on.away = &f->away;
    sg_mtx_lock(&sg_clock_lock);
    bool join = !f->away.waiter && !(token && token->cancelled);
    if (join) {
        if (token) sg_wait_link(w, token);
        f->away.waiter = w;
    }
    sg_mtx_unlock(&sg_clock_lock);
    if (start) sg_io_put(&f->away.io, sg_far_main, NULL, loc);
    if (join) return SG_WAITING;
    return sg_cancelled(token) ? SG_CANCELLED : -1;
}
#if defined(_WIN32)
/* The pipe of another program on Windows, whose end here is overlapped (`SG_LAPPED`): an async
   read that its block cannot answer has a thread read once into the free end of the block, as
   the input does, and waits for it. A cancel ends the wait at once and cancels the call of the
   thread (`CancelIoEx`); what came before the cancel stays in the block for the next read, and
   a call cancelled before anything came took nothing. `stop` is set before the cancel, and looked
   at by the thread after it made its call, so a cancel that comes before the call is not lost. */
typedef struct { sg_lap_got got; sg_far away; int fd; uint8_t* into; int64_t room; } sg_lap_fill;
static inline sg_lap_fill* sg_lap_of(sg_far* f) { return (sg_lap_fill*)((char*)f - offsetof(sg_lap_fill, away)); }
static void sg_lap_fill_main(sg_io* io) {
    sg_lap_fill* f = sg_lap_of((sg_far*)io);
    HANDLE h = sg_handle(f->fd);
    OVERLAPPED o;
    memset(&o, 0, sizeof o);
    DWORD got = 0;
    int code = 0;
    if (!ReadFile(h, f->into, f->room > 0x40000000 ? 0x40000000 : (DWORD)f->room, NULL, &o) && GetLastError() != ERROR_IO_PENDING) {
        code = sg_win_error();
    } else {
        if (__atomic_load_n(&f->got.stop, __ATOMIC_SEQ_CST)) CancelIoEx(h, &o);
        if (!GetOverlappedResult(h, &o, &got, TRUE)) code = sg_win_error();
    }
    if (code == ERROR_BROKEN_PIPE || code == ERROR_HANDLE_EOF) code = 0;
    f->got.code = code;
    f->got.got = code ? 0 : (int64_t)got;
    sg_mtx_lock(&sg_clock_lock);
    sg_wait* w = f->away.waiter;
    f->away.waiter = NULL;
    sg_task* job = NULL;
    if (w) {
        sg_wait_unlink(w);
        __atomic_store_n(&w->d.state, SG_OVER, __ATOMIC_RELEASE);
        job = w->d.job;
        __atomic_store_n(&w->settled, 2, __ATOMIC_RELEASE);
    }
    /* The reader may free the read from here on. */
    __atomic_store_n(&f->got.over, 1, __ATOMIC_RELEASE);
    sg_mtx_unlock(&sg_clock_lock);
    if (job) {
        SG_WAKE_PAUSE();
        sg_wake(job);
        sg_wait_end(w);
    }
}
/* A cancel, under the clock's lock: the task goes on, and the call of the thread is cancelled. */
static void sg_lap_cut(sg_delay* d) {
    sg_wait* w = (sg_wait*)d;
    sg_lap_fill* f = sg_lap_of(w->on.away);
    f->away.waiter = NULL;
    __atomic_store_n(&f->got.stop, 1, __ATOMIC_SEQ_CST);
    CancelIoEx(sg_handle(f->fd), NULL);
    sg_task* job = d->job;
    __atomic_store_n(&w->settled, 2, __ATOMIC_RELEASE);
    SG_WAKE_PAUSE();
    sg_wake(job);
    sg_wait_end(w);
}
/* The block of the reader cannot answer the read: SG_WAITING when the task waits for the thread
   that fills it, SG_CANCELLED, SG_OVER at the end, or -1 when the block is full and the read is
   to be done on a thread. A read out before was taken in by the caller (`sg_lap_settle`). */
static int sg_lap_wait(sg_reader* r, sg_wait* w, sg_cancel* token, const char* loc) {
    if (sg_cancelled(token) || sg_job_cut()) return SG_CANCELLED;
    if (r->ended) return SG_OVER;
    if (r->at > 0) {
        memmove(r->block, r->block + r->at, (size_t)(r->len - r->at));
        r->len -= r->at;
        r->at = 0;
    }
    if (r->len >= 65536) return -1;
    sg_lap_fill* f = calloc(1, sizeof *f);
    if (!f) abort();
    f->fd = r->fd;
    f->into = r->block + r->len;
    f->room = 65536 - r->len;
    sg_wait_init(w, sg_lap_cut);
    w->on.away = &f->away;
    sg_mtx_lock(&sg_clock_lock);
    if (token && token->cancelled) {
        sg_mtx_unlock(&sg_clock_lock);
        free(f);
        return SG_CANCELLED;
    }
    if (token) sg_wait_link(w, token);
    f->away.waiter = w;
    sg_mtx_unlock(&sg_clock_lock);
    r->fill = &f->got;
    sg_io_put(&f->away.io, sg_lap_fill_main, NULL, loc);
    return SG_WAITING;
}
#endif
/* What a writer's async methods cannot do in place: write the block out, then `bytes` straight
   (a `writeBytesAsync` of 64 KB or more); with `w` NULL, close the writer `held`, moved here
   (`closeAsync`); with `then`, after the block, 1 `syncDataAsync`, 2 `syncAsync`, 3
   `setLengthAsync` to `length`. `r`: the error code, or 0. */
typedef struct { sg_io io; sg_writer* w; const uint8_t* bytes; int64_t len; sg_writer held; int then; int64_t length; const sg_wpiece* pieces; int r; } sg_io_writer;
static void sg_io_run_writer(sg_io* io) {
    sg_io_writer* x = (sg_io_writer*)io;
    if (!x->w) { x->r = sg_writer_close(&x->held); return; }
    /* `writePiecesAsync` of more than the block has room for: `len` pieces. */
    if (x->pieces) { x->r = sg_writer_pieces(x->w, x->pieces, x->len); return; }
    /* `unlockAsync` (1985): the block, then the lock let go whatever the block gave. */
    if (x->then == 4) { x->r = sg_writer_lock(x->w, 4); return; }
    int code = x->w->failed ? x->w->failed : sg_writer_out(x->w);
    if (!code && x->len > 0) {
        code = sg_writer_put(x->w, x->bytes, x->len);
        if (code) x->w->failed = code;
    }
    if (!code && x->then) code = x->then == 3 ? sg_writer_set_length(x->w, x->length) : sg_writer_sync(x->w, x->then == 1);
    x->r = code;
}
static inline sg_io_writer sg_io_writer_then(sg_writer* w, int then, int64_t length) { return (sg_io_writer){ .w = w, .then = then, .length = length }; }
/* `syncDataAsync`, `syncAsync` and `setLengthAsync` in place where they need no thread: -1 when
   the file has to be asked on one. */
static inline int sg_writer_sync_n(sg_writer* w, bool data) {
    if (sg_failed(w)) return sg_failed(w);
    if (w->std || w->pipe) return sg_writer_sync(w, data);
    return -1;
}
/* `unlockAsync` in place where the block is empty: -1 when it is written on a thread first. */
static inline int sg_writer_unlock_n(sg_writer* w) {
    if (w->std || w->pipe || w->buf.len == 0) return sg_writer_lock(w, 4);
    return -1;
}
static inline int sg_writer_set_length_n(sg_writer* w, int64_t n) {
    if (w->std || w->pipe) return SG_NOT_SEEKABLE;
    if (w->failed) return w->failed;
    if (n < 0) return SG_INVALID_INPUT;
    return -1;
}
static inline sg_io_writer sg_io_writer_out(sg_writer* w, const uint8_t* bytes, int64_t len) { return (sg_io_writer){ .w = w, .bytes = bytes, .len = len }; }
static inline sg_io_writer sg_io_writer_close(sg_writer held) { return (sg_io_writer){ .w = NULL, .held = held }; }
static inline sg_io_writer sg_io_writer_pieces(sg_writer* w, const sg_wpiece* pieces, int64_t count) { return (sg_io_writer){ .w = w, .pieces = pieces, .len = count }; }
/* `writePiecesAsync` in place when the block has room for every piece: -1 when they go on a thread. */
static int sg_writer_pieces_n(sg_writer* w, const sg_wpiece* p, int64_t count) {
    if (sg_failed(w)) return sg_failed(w);
    if (w->std) return sg_writer_pieces(w, p, count);
    int64_t total = 0;
    for (int64_t i = 0; i < count; i++) total += p[i].len;
    if (w->buf.len + total >= 65536) return -1;
    for (int64_t i = 0; i < count; i++) sg_put(&w->buf, p[i].ptr, p[i].len);
    return 0;
}
/* The async methods of a writer done in place: -1 when the block has to go out on a thread.
   A standard stream is written at once, as `print` writes. */
static inline int sg_writer_wrote_n(sg_writer* w) {
    if (w->failed) { w->buf.len = 0; return w->failed; }
    if (w->std) return sg_writer_wrote(w);
    return w->buf.len >= 65536 ? -1 : 0;
}
static int sg_writer_bytes_n(sg_writer* w, const uint8_t* bytes, int64_t len, bool* big) {
    *big = false;
    if (sg_failed(w)) return sg_failed(w);
    if (len == 0) return 0;
    if (w->std) return sg_writer_bytes(w, bytes, len);
    if (len < 65536) {
        sg_put(&w->buf, bytes, len);
        return sg_writer_wrote_n(w);
    }
    *big = true;
    return -1;
}
static inline int sg_writer_flush_n(sg_writer* w) {
    if (sg_failed(w)) return sg_failed(w);
    if (w->std) return sg_writer_flush(w);
    return w->buf.len > 0 ? -1 : 0;
}
#if SG_CLOSING
/* The writers an async task dropped, written and closed in order on a thread. */
typedef struct { sg_io io; sg_closing* list; } sg_closing_io;
static void sg_closing_run(sg_io* io) {
    sg_closing* c = ((sg_closing_io*)io)->list;
    while (c) {
        sg_closing* next = c->next;
        sg_drop_writer_now(&c->w);
        free(c);
        c = next;
    }
}
#endif
/* The async read done in place: the input is taken for it if no other task has it; a task
   that has it may be waiting for the system, so then the read goes to a thread. `SG_IN_GIVE`
   lets it go. */
static inline bool sg_reader_try(sg_reader* r) { return r != &sg_stdin || sg_mtx_trylock(&sg_in_lock); }
