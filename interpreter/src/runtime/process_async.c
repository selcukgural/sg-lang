#if defined(_WIN32)
/* On Windows the end of the program is waited for by the pool of threads of the system
   (`RegisterWaitForSingleObject`, as Tokio and libuv wait for it), on a handle of its own, so
   that no thread is held for each program; its call back wakes the task. A cancel leaves the
   wait to come to its end, as the program is stopped then, and the wait lets itself go. */
typedef struct sg_proc_away { HANDLE process; HANDLE wait; sg_wait* waiter; } sg_proc_away;
/* `state`: SG_WAITING, SG_OVER or SG_CANCELLED. */
typedef struct { sg_wait w; int state; } sg_io_proc;
static VOID CALLBACK sg_proc_ended(PVOID p, BOOLEAN timed_out) {
    (void)timed_out;
    sg_proc_away* a = p;
    sg_mtx_lock(&sg_clock_lock);
    sg_wait* w = a->waiter;
    a->waiter = NULL;
    sg_task* job = NULL;
    if (w) {
        sg_wait_unlink(w);
        __atomic_store_n(&w->d.state, SG_OVER, __ATOMIC_RELEASE);
        job = w->d.job;
        __atomic_store_n(&w->settled, 2, __ATOMIC_RELEASE);
    }
    HANDLE wait = a->wait;
    sg_mtx_unlock(&sg_clock_lock);
    if (job) {
        SG_WAKE_PAUSE();
        sg_wake(job);
        sg_wait_end(w);
    }
    UnregisterWait(wait);
    CloseHandle(a->process);
    /* Outside the count of blocks: one may be out when the program ends. */
    (free)(a);
}
/* A cancel, under the clock's lock: the task goes on. */
static void sg_proc_cut(sg_delay* d) {
    sg_wait* w = (sg_wait*)d;
    ((sg_proc_away*)(void*)w->on.away)->waiter = NULL;
    sg_task* job = d->job;
    __atomic_store_n(&w->settled, 2, __ATOMIC_RELEASE);
    SG_WAKE_PAUSE();
    sg_wake(job);
    sg_wait_end(w);
}
/* The task running now waits for the end of the program with handle `child`. A wait the system
   refuses is over at once: the program is then waited for where it is taken away. */
static void sg_proc_wait_start(sg_io_proc* x, int64_t child, sg_cancel* token, const char* loc) {
    (void)loc;
    sg_wait_init(&x->w, sg_proc_cut);
    if (sg_cancelled(token) || sg_job_cut()) { x->state = SG_CANCELLED; return; }
    sg_proc_away* a = (calloc)(1, sizeof *a);
    if (!a) abort();
    if (!DuplicateHandle(GetCurrentProcess(), (HANDLE)(intptr_t)child, GetCurrentProcess(), &a->process, SYNCHRONIZE, FALSE, 0)) {
        (free)(a);
        x->state = SG_OVER;
        return;
    }
    x->w.on.away = (struct sg_far*)(void*)a;
    sg_mtx_lock(&sg_clock_lock);
    if (token && token->cancelled) {
        sg_mtx_unlock(&sg_clock_lock);
        CloseHandle(a->process);
        (free)(a);
        x->state = SG_CANCELLED;
        return;
    }
    if (token) sg_wait_link(&x->w, token);
    a->waiter = &x->w;
    sg_wait_hold(&x->w);
    /* Under the clock's lock, which the call back takes first: it sees the wait it lets go of. */
    if (!RegisterWaitForSingleObject(&a->wait, a->process, sg_proc_ended, a, INFINITE, WT_EXECUTEONLYONCE)) {
        a->waiter = NULL;
        sg_wait_unlink(&x->w);
        sg_wait_unhold(&x->w);
        sg_mtx_unlock(&sg_clock_lock);
        CloseHandle(a->process);
        (free)(a);
        x->state = SG_OVER;
        return;
    }
    sg_mtx_unlock(&sg_clock_lock);
    x->state = SG_WAITING;
}
static bool sg_proc_wait_ready(sg_io_proc* x) {
    if (x->state != SG_WAITING) return true;
    if (!sg_wait_settled(&x->w)) return false;
    x->state = sg_wait_state(&x->w);
    return true;
}
#else
#if defined(__linux__)
#include <sys/syscall.h>
#endif
typedef struct { sg_far away; pid_t pid; } sg_proc_far;
static void sg_proc_far_run(sg_far* f) {
    siginfo_t info;
    memset(&info, 0, sizeof info);
    while (waitid(P_PID, (id_t)((sg_proc_far*)f)->pid, &info, WEXITED | WNOWAIT) < 0 && errno == EINTR) {}
}
/* The wait in the frame of the task: on the loop (`pidfd` on Linux, -1 on macOS), or on a thread
   (`away`). `state`: SG_WAITING, SG_OVER or SG_CANCELLED. */
typedef struct { sg_wait w; int state; int pidfd; bool away; } sg_io_proc;
/* The end of the program goes on the loop, once: the event names the wait (see `sg_loop_round`). */
static int sg_proc_arm(sg_wait* w) {
#if defined(__linux__)
    struct epoll_event e = { .events = EPOLLIN | EPOLLONESHOT, .data.u64 = (uint64_t)(uintptr_t)w };
    return epoll_ctl(sg_loops[0].fd, EPOLL_CTL_ADD, w->on.fd, &e) == 0 ? 0 : sg_os_error();
#else
    struct kevent k;
    EV_SET(&k, w->on.fd, EVFILT_PROC, EV_ADD | EV_ONESHOT, NOTE_EXIT, 0, w);
    return kevent(sg_loops[0].fd, &k, 1, NULL, 0, NULL) == 0 ? 0 : sg_os_error();
#endif
}
/* A cancel, under the clock's lock: the program comes off the loop, and the loop wakes the task
   once it is done with the events that could name the wait. */
static void sg_proc_cut(sg_delay* d) {
    sg_wait* w = (sg_wait*)d;
#if defined(__linux__)
    epoll_ctl(sg_loops[0].fd, EPOLL_CTL_DEL, w->on.fd, NULL);
#else
    struct kevent k;
    EV_SET(&k, w->on.fd, EVFILT_PROC, EV_DELETE, 0, 0, NULL);
    kevent(sg_loops[0].fd, &k, 1, NULL, 0, NULL);
#endif
    sg_mtx_lock(&sg_loop_lock);
    w->cut = sg_loop_cut;
    sg_loop_cut = w;
    sg_mtx_unlock(&sg_loop_lock);
    sg_loop_kick(0);
}
/* The task running now waits for the end of program `pid`. */
static void sg_proc_wait_start(sg_io_proc* x, int64_t pid, sg_cancel* token, const char* loc) {
    x->pidfd = -1;
    x->away = false;
    sg_wait_init(&x->w, sg_proc_cut);
    if (sg_cancelled(token) || sg_job_cut()) { x->state = SG_CANCELLED; return; }
    int on = (int)pid;
#if defined(__linux__) && defined(SYS_pidfd_open)
    x->pidfd = (int)syscall(SYS_pidfd_open, (pid_t)pid, 0);
    on = x->pidfd;
#endif
#if defined(__linux__)
    if (x->pidfd < 0) {
        sg_proc_far* f = calloc(1, sizeof *f);
        if (!f) abort();
        f->away.run = sg_proc_far_run;
        f->pid = (pid_t)pid;
        x->away = true;
        x->state = sg_far_start(&f->away, &x->w, token, loc);
        return;
    }
#endif
    sg_loop_open(loc);
    x->w.proc = true;
    x->w.write = false;
    /* Always told: a task let go by an exit with an error may end the wait without a token (1692),
       and the loop and that end then take the clock's lock in turn. */
    x->w.told = true;
    x->w.on.fd = on;
    __atomic_store_n(&x->w.posted, 1, __ATOMIC_RELEASE);
    int code = 0;
    if (token) {
        sg_mtx_lock(&sg_clock_lock);
        if (token->cancelled) {
            code = -1;
        } else {
            sg_wait_link(&x->w, token);
            sg_wait_hold(&x->w);
            code = sg_proc_arm(&x->w);
            if (code) {
                sg_wait_unlink(&x->w);
                sg_wait_unhold(&x->w);
            }
        }
        sg_mtx_unlock(&sg_clock_lock);
    } else {
        sg_wait_hold(&x->w);
        code = sg_proc_arm(&x->w);
        if (code) sg_wait_unhold(&x->w);
    }
    /* macOS gives ESRCH for a program that has ended and was not waited for: its end has come. */
    x->state = code < 0 ? SG_CANCELLED : code ? SG_OVER : SG_WAITING;
    if (x->state != SG_WAITING && x->pidfd >= 0) { close(x->pidfd); x->pidfd = -1; }
}
/* Whether the wait is over: then `state` is SG_OVER, or SG_CANCELLED. */
static bool sg_proc_wait_ready(sg_io_proc* x) {
    if (x->state != SG_WAITING) return true;
    if (!sg_wait_settled(&x->w)) return false;
    x->state = sg_wait_state(&x->w);
    if (x->pidfd >= 0) { close(x->pidfd); x->pidfd = -1; }
    return true;
}
#endif
