#if !defined(_WIN32)
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#endif
#define SG_SIG_KINDS 14
/* The kinds, in the order of the variants of `Signal`, and last `SIGSTOP`, which is no variant:
   `Signals.stopSelf` raises it, and nothing listens for it. Windows has no numbers of its own:
   those of Linux stand for them, for `Process.signal`, where only those that leave a running
   program as it is are told apart (`sg_proc_inert`). On Windows only `Process.signal` reads them,
   and a program that never calls it has the table unread. */
#if defined(_WIN32)
__attribute__((unused)) static const int sg_sig_numbers[SG_SIG_KINDS] = { 2, 15, 1, 3, 10, 12, 28, 20, 18, 21, 22, 17, 14, 19 };
#else
static const int sg_sig_numbers[SG_SIG_KINDS] = { SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGUSR1, SIGUSR2, SIGWINCH,
                                                  SIGTSTP, SIGCONT, SIGTTIN, SIGTTOU, SIGCHLD, SIGALRM, SIGSTOP };
#endif
#if SG_SIGNALS_ASYNC
struct sg_sig_wait;
#endif
typedef struct sg_sig_listener {
    struct sg_sig_listener* prev;
    struct sg_sig_listener* next;
    int mask;
    int count;
    uint8_t pending[SG_SIG_KINDS];
    sg_cnd came;
#if SG_SIGNALS_ASYNC
    /* The task that awaits a signal: under the clock's lock. */
    struct sg_sig_wait* waiter;
#endif
} sg_sig_listener;
static sg_mtx sg_sig_lock = SG_MTX_INIT;
static sg_sig_listener* sg_sig_first = NULL;
static int sg_sig_counts[SG_SIG_KINDS];
#if !defined(_WIN32)
static struct sigaction sg_sig_before[SG_SIG_KINDS];
/* Neither end blocks. The read end is read only under `sg_sig_lock`, so a kind read from it has been
   handed on once the lock is free. */
static int sg_sig_read_end = -1;
static int sg_sig_write_end = -1;
/* The handler: the kind goes into the pipe, which does not block; a full pipe drops it, which
   loses nothing that counts, since a listener keeps each kind once. */
static void sg_sig_handler(int number) {
    int saved = errno;
    int end = __atomic_load_n(&sg_sig_write_end, __ATOMIC_ACQUIRE);
    for (uint8_t k = 0; k < SG_SIG_KINDS; k++) {
        if (sg_sig_numbers[k] == number) {
            ssize_t written = write(end, &k, 1);
            (void)written;
            break;
        }
    }
    errno = saved;
}
#endif
static int sg_sig_pop(sg_sig_listener* l) {
    int k = l->pending[0];
    l->count--;
    memmove(l->pending, l->pending + 1, (size_t)l->count);
    return k;
}
#if SG_SIGNALS_ASYNC
static void sg_sig_tell(sg_sig_listener* l);
#endif
/* `sg_sig_lock` is held: a signal of kind `k` goes to its listeners, each of which keeps a kind
   once. */
static void sg_sig_hand(int k) {
    for (sg_sig_listener* l = sg_sig_first; l; l = l->next) {
        if (!(l->mask & (1 << k))) continue;
        bool kept = false;
        for (int j = 0; j < l->count; j++) kept = kept || l->pending[j] == k;
        if (!kept) l->pending[l->count++] = (uint8_t)k;
        sg_cnd_broadcast(&l->came);
#if SG_SIGNALS_ASYNC
        sg_sig_tell(l);
#endif
    }
}
#if defined(_WIN32)
/* The handler of the console, which Windows runs on a thread of its own, so it hands the signal on
   itself: Ctrl-C and Ctrl-Break are `Interrupt`; the console closed, the user logging off and the
   system shutting down are `Terminate`. With no listener of the kind, Windows does what it does
   by default (the program ends). Windows ends the program once the handler returns from a
   `Terminate`, so then it does not return: the program ends in its own way, within the few
   seconds Windows gives it. */
static BOOL WINAPI sg_sig_console(DWORD event) {
    int k = event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT ? 0
          : event == CTRL_CLOSE_EVENT || event == CTRL_LOGOFF_EVENT || event == CTRL_SHUTDOWN_EVENT ? 1 : -1;
    if (k < 0) return FALSE;
    sg_mtx_lock(&sg_sig_lock);
    bool heard = sg_sig_counts[k] > 0;
    if (heard) sg_sig_hand(k);
    sg_mtx_unlock(&sg_sig_lock);
    if (!heard) return FALSE;
    if (k == 1) for (;;) Sleep(INFINITE);
    return TRUE;
}
static bool sg_sig_installed = false;
#else
/* `sg_sig_lock` is held: what the pipe holds goes to the listeners of each kind. */
static void sg_sig_hand_on(void) {
    uint8_t got[64];
    for (;;) {
        ssize_t n = read(sg_sig_read_end, got, sizeof got);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return;
        for (ssize_t i = 0; i < n; i++) sg_sig_hand(got[i]);
        /* Fewer than asked for: the pipe was empty after them. */
        if (n < (ssize_t)sizeof got) return;
    }
}
/* The relay: it waits for the pipe, then hands on what it holds, which `raise` may have done first. */
static SG_THREAD_MAIN(sg_sig_relay, unused) {
    (void)unused;
    struct pollfd p = { sg_sig_read_end, POLLIN, 0 };
    for (;;) {
        if (poll(&p, 1, -1) < 0 && errno != EINTR) return SG_THREAD_END;
        sg_mtx_lock(&sg_sig_lock);
        sg_sig_hand_on();
        sg_mtx_unlock(&sg_sig_lock);
    }
}
#endif
/* `System.signalListen(mask)`: the first listener makes the pipe and starts the thread (on
   Windows, sets the handler of the console). */
static int64_t sg_sig_listen(int32_t mask) {
    sg_sig_listener* l = calloc(1, sizeof *l);
    if (!l) abort();
    sg_cnd_init(&l->came);
    l->mask = mask;
    sg_mtx_lock(&sg_sig_lock);
    /* What the system refuses here ends the process, under a group too: the lock is held. */
    SG_HELD(1);
#if defined(_WIN32)
    if (!sg_sig_installed) {
        if (!SetConsoleCtrlHandler(sg_sig_console, TRUE)) sg_panicf("", "the system refused to tell the program of Ctrl-C (os error %lu)\n", (unsigned long)GetLastError());
        sg_sig_installed = true;
    }
    /* A program started with Ctrl-C ignored (Windows hands that on to the programs a program
       starts) is told of it again while it listens, as a listener on Linux and macOS takes the
       place of an ignored signal. */
    if ((mask & 1) && sg_sig_counts[0] == 0) SetConsoleCtrlHandler(NULL, FALSE);
    for (int k = 0; k < SG_SIG_KINDS; k++) if (mask & (1 << k)) sg_sig_counts[k]++;
#else
    if (sg_sig_read_end < 0) {
        int ends[2];
        /* Not handed to the programs this one starts: on Linux marked so as it is made. */
#if defined(__linux__)
        if (pipe2(ends, O_CLOEXEC | O_NONBLOCK) != 0) sg_panicf("", "the system refused a pipe for the signals: %s (os error %d)\n", strerror(errno), errno);
#else
        if (pipe(ends) != 0) sg_panicf("", "the system refused a pipe for the signals: %s (os error %d)\n", strerror(errno), errno);
        fcntl(ends[0], F_SETFD, FD_CLOEXEC);
        fcntl(ends[1], F_SETFD, FD_CLOEXEC);
        fcntl(ends[0], F_SETFL, O_NONBLOCK);
        fcntl(ends[1], F_SETFL, O_NONBLOCK);
#endif
        sg_sig_read_end = ends[0];
        __atomic_store_n(&sg_sig_write_end, ends[1], __ATOMIC_RELEASE);
        sg_thread thread;
        int code = sg_thread_start(&thread, sg_sig_relay, NULL, true);
        if (code) sg_panicf("", "the system refused a thread for the signals: %s (os error %d)\n", strerror(code), code);
    }
    for (int k = 0; k < SG_SIG_KINDS; k++) {
        if ((mask & (1 << k)) && sg_sig_counts[k]++ == 0) {
            struct sigaction a;
            memset(&a, 0, sizeof a);
            a.sa_handler = sg_sig_handler;
            sigemptyset(&a.sa_mask);
            a.sa_flags = SA_RESTART;
            sigaction(sg_sig_numbers[k], &a, &sg_sig_before[k]);
        }
    }
#endif
    l->next = sg_sig_first;
    if (sg_sig_first) sg_sig_first->prev = l;
    sg_sig_first = l;
    SG_HELD(-1);
    sg_mtx_unlock(&sg_sig_lock);
    return (int64_t)(intptr_t)l;
}
/* `System.signalStop(listener)`. */
static void sg_sig_stop(int64_t id) {
    sg_sig_listener* l = (sg_sig_listener*)(intptr_t)id;
    sg_mtx_lock(&sg_sig_lock);
    if (l->prev) l->prev->next = l->next;
    else sg_sig_first = l->next;
    if (l->next) l->next->prev = l->prev;
    for (int k = 0; k < SG_SIG_KINDS; k++) {
#if defined(_WIN32)
        if (l->mask & (1 << k)) sg_sig_counts[k]--;
#else
        if ((l->mask & (1 << k)) && --sg_sig_counts[k] == 0) sigaction(sg_sig_numbers[k], &sg_sig_before[k], NULL);
#endif
    }
    sg_mtx_unlock(&sg_sig_lock);
    sg_cnd_destroy(&l->came);
    free(l);
}
/* `System.signalRaise(kind)`: C's `raise`, to this thread, so the handler has written the kind when
   it returns; then the pipe is handed on here, so the listeners have it. What was printed goes out
   first. */
static void sg_sig_raise(int32_t kind) {
    sg_out_flush();
#if defined(_WIN32)
    /* Handed on here when someone listens; otherwise the default of the signal: the program ends
       as Ctrl-C ends it (STATUS_CONTROL_C_EXIT), and one whose default on Linux and macOS leaves a
       running program as it is or pauses it does nothing, since Windows pauses no program. */
    sg_mtx_lock(&sg_sig_lock);
    bool heard = sg_sig_counts[kind] > 0;
    if (heard) sg_sig_hand(kind);
    sg_mtx_unlock(&sg_sig_lock);
    if (!heard && !(kind == 6 || (kind >= 7 && kind <= 11) || kind == 13)) {
        fflush(stderr);
        ExitProcess(0xC000013A);
    }
#else
    (void)raise(sg_sig_numbers[kind]);
    sg_mtx_lock(&sg_sig_lock);
    if (sg_sig_read_end >= 0) sg_sig_hand_on();
    sg_mtx_unlock(&sg_sig_lock);
#endif
}
/* `System.signalNext(listener)`. */
static int64_t sg_sig_next(int64_t id) {
    sg_sig_listener* l = (sg_sig_listener*)(intptr_t)id;
    sg_mtx_lock(&sg_sig_lock);
    while (l->count == 0) sg_cnd_wait(&l->came, &sg_sig_lock);
    int k = sg_sig_pop(l);
    sg_mtx_unlock(&sg_sig_lock);
    return k;
}
#if SG_SIGNALS_ASYNC
/* `await System.signalNextAsync(listener, read token, ref kind)`, in the frame of the task:
   `state` is SG_WAITING, SG_OVER (`kind` then the kind) or SG_CANCELLED. */
typedef struct sg_sig_wait { sg_wait w; sg_sig_listener* l; int state; int kind; } sg_sig_wait;
/* `sg_sig_lock` is held, and a signal came: the task that awaits one goes on. */
static void sg_sig_tell(sg_sig_listener* l) {
    sg_mtx_lock(&sg_clock_lock);
    sg_sig_wait* x = l->waiter;
    sg_task* job = NULL;
    if (x) {
        l->waiter = NULL;
        sg_wait_unlink(&x->w);
        __atomic_store_n(&x->w.d.state, SG_OVER, __ATOMIC_RELEASE);
        job = x->w.d.job;
        __atomic_store_n(&x->w.settled, 2, __ATOMIC_RELEASE);
    }
    sg_mtx_unlock(&sg_clock_lock);
    if (job) {
        SG_WAKE_PAUSE();
        sg_wake(job);
        sg_wait_end(&x->w);
    }
}
/* A cancel, under the clock's lock: the task goes on, and the signal that comes later stays. */
static void sg_sig_cut(sg_delay* d) {
    sg_sig_wait* x = (sg_sig_wait*)d;
    x->l->waiter = NULL;
    sg_task* job = d->job;
    __atomic_store_n(&x->w.settled, 2, __ATOMIC_RELEASE);
    SG_WAKE_PAUSE();
    sg_wake(job);
    sg_wait_end(&x->w);
}
static void sg_sig_wait_start(sg_sig_wait* x, int64_t id, sg_cancel* token) {
    x->l = (sg_sig_listener*)(intptr_t)id;
    x->kind = -1;
    sg_wait_init(&x->w, sg_sig_cut);
    if (sg_cancelled(token) || sg_job_cut()) { x->state = SG_CANCELLED; return; }
    sg_mtx_lock(&sg_sig_lock);
    if (x->l->count > 0) {
        x->kind = sg_sig_pop(x->l);
        x->state = SG_OVER;
    } else {
        sg_mtx_lock(&sg_clock_lock);
        if (token && token->cancelled) {
            x->state = SG_CANCELLED;
        } else {
            if (token) sg_wait_link(&x->w, token);
            x->l->waiter = x;
            x->state = SG_WAITING;
            sg_wait_hold(&x->w);
        }
        sg_mtx_unlock(&sg_clock_lock);
    }
    sg_mtx_unlock(&sg_sig_lock);
}
static bool sg_sig_wait_ready(sg_sig_wait* x) {
    if (x->state == SG_WAITING) {
        if (!sg_wait_settled(&x->w)) return false;
        x->state = sg_wait_state(&x->w);
    }
    if (x->state == SG_OVER && x->kind < 0) {
        sg_mtx_lock(&sg_sig_lock);
        x->kind = sg_sig_pop(x->l);
        sg_mtx_unlock(&sg_sig_lock);
    }
    return true;
}
#endif
