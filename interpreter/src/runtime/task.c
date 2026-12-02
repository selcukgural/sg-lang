#include <stddef.h>
enum { SG_THREAD, SG_ASYNC, SG_DELAY };
/* What an async task is doing (`sg_task.state`): waiting for something, waiting for a thread of
   the pool, running, running and woken meanwhile (it runs once more), ended. */
enum { SG_IDLE, SG_QUEUED, SG_RUNNING, SG_WOKEN, SG_FINISHED };
#define SG_ENDED ((void*)(uintptr_t)2)
/* The task has ended, and the thread that saw it end is waking the task that awaits it: the
   one that awaits waits for `SG_ENDED`, which is that thread's last touch of either task. */
#define SG_ENDING ((void*)(uintptr_t)6)
/* Only in the tests (`-DSG_PAUSE_WAKES`): the thread that ends a wait pauses between telling it
   and waking the task, and a task that has just begun to wait looks once more after a pause,
   as threads taken off the processor there would. A task that went on before its waker had let
   it go would be freed under the waker, which the sanitizers then see. */
#ifdef SG_PAUSE_WAKES
static void sg_wake_pause(void) {
#if defined(_WIN32)
    /* `Sleep(2)` waits for the next tick of the system's timer, 15.6 ms, which made the tests of
       small pools take four minutes there: a timer of high resolution for each thread, as the
       clock's, waits 2 ms as Linux and macOS do. */
    static _Thread_local HANDLE timer = NULL;
    if (timer == NULL) {
        timer = CreateWaitableTimerExW(NULL, NULL, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    }
    LARGE_INTEGER due;
    due.QuadPart = -20000;
    if (timer != NULL && SetWaitableTimer(timer, &due, 0, NULL, NULL, FALSE)) {
        WaitForSingleObject(timer, INFINITE);
    } else {
        Sleep(2);
    }
#else
    struct timespec t = { 0, 2000000 };
    nanosleep(&t, NULL);
#endif
}
#define SG_WAKE_PAUSE() sg_wake_pause()
#define SG_LINGER() sg_wake_pause()
#else
#define SG_WAKE_PAUSE() ((void)0)
#define SG_LINGER() ((void)0)
#endif
/* Where a task is started: the name of its function (`NULL` for a function value, whose name is
   found by its address, see `sg_func_name`), the line, and whether it is started as it is given to
   a `TaskGroup` (`group.add(f(x))`), so that it is under the group from its first line. */
#if SG_UNWIND
typedef struct { const char* name; const char* at; bool grouped; } sg_site;
#define SG_GROUPED_PARAM , bool grouped
#else
typedef struct { const char* name; const char* at; } sg_site;
#define SG_GROUPED_PARAM
#endif
/* The async task whose machine this thread is running. */
static _Thread_local sg_task* sg_job_now = NULL;
#if SG_CLOSING
static void sg_closing_left(sg_task* job);
#endif
static void sg_wake(sg_task* job);
/* Whether the async task running now was let go by an exit with an error (1691, 1692). */
static inline bool sg_job_cut(void) { return sg_job_now && __atomic_load_n(&sg_job_now->cut, __ATOMIC_ACQUIRE); }
/* An exit with an error lets task `t` go: it is marked, and an async one is woken, so that the
   wait it is in looks at the mark and ends, and the tasks it waits for are let go in turn. The
   task stays with its owner, who waits for it next; waking one that is running, queued or ended
   does nothing more. */
static void sg_task_cut(sg_task* t) {
    if (!t || __atomic_exchange_n(&t->cut, 1, __ATOMIC_SEQ_CST)) return;
    if (t->kind == SG_ASYNC) sg_wake(t);
}
/* The same for each task of a list (`List<Task<R>>`, whose items begin with their task). */
static void sg_cut_tasks(void* const* tasks, int64_t n) {
    for (int64_t i = 0; i < n; i++) sg_task_cut((sg_task*)tasks[i]);
}
SG_COLD static _Noreturn void sg_refused(int code, const char* what, const char* at) {
    SG_PANIC_START();
    fprintf(stderr, "panic: the system refused a thread for %s: %s (os error %d)\n", what, strerror(code), code);
    sg_die(at);
}

/* A thread asleep until a task ends. */
typedef struct { sg_mtx m; sg_cnd c; bool ended; bool counted; } sg_parked;
/* The group of a list of tasks (`List<Task<R>>`): each task in the list tells it when it ends,
   and the group keeps them in the order they ended until `Task.whenAny` takes one out, or
   `Task.whenAll` all of them. Whoever waits there is woken: an async task (`job`), or threads
   asleep on `c`. A task tells its group last thing, under the lock, so a group is freed only
   after every task in it has told it. */
typedef struct sg_group {
    sg_mtx m;
    sg_cnd c;
    sg_task* first;
    sg_task* last;
    int64_t ended;
    sg_task* job;
    sg_sleepers sleepers;
} sg_group;
#define SG_GROUP 2
#define SG_TGROUP 3
static void sg_group_told(sg_group* g, sg_task* t) {
    sg_mtx_lock(&g->m);
    t->later = NULL;
    if (g->last) g->last->later = t;
    else g->first = t;
    g->last = t;
    g->ended++;
    if (g->job) sg_wake(g->job);
    sg_sleepers_tell(&g->sleepers, &g->c);
    sg_mtx_unlock(&g->m);
}
/* The task has ended: whoever waits for it goes on. The task may be freed once `SG_ENDED` is
   in it, so nothing of it is touched after that (a group takes it out only once it is told). An
   async task that awaits it is woken while `SG_ENDING` holds it back: until then it may not go
   on, end and be freed under this thread. */
struct sg_tgroup;
static void sg_tgroup_told(struct sg_tgroup* g, sg_task* t);
static void sg_task_ended(sg_task* t) {
    void* w = __atomic_exchange_n(&t->waiter, SG_ENDING, __ATOMIC_ACQ_REL);
    if (!w || ((uintptr_t)w & 3) == SG_GROUP || ((uintptr_t)w & 1)) {
        __atomic_store_n(&t->waiter, SG_ENDED, __ATOMIC_RELEASE);
    }
    if (!w) return;
    if (((uintptr_t)w & 3) == SG_TGROUP) {
        /* The group lets go of it: nothing of it is touched after this. */
        sg_tgroup_told((struct sg_tgroup*)((uintptr_t)w - SG_TGROUP), t);
    } else if (((uintptr_t)w & 3) == SG_GROUP) {
        sg_group_told((sg_group*)((uintptr_t)w - SG_GROUP), t);
    } else if ((uintptr_t)w & 1) {
        sg_parked* p = (sg_parked*)((uintptr_t)w - 1);
        sg_mtx_lock(&p->m);
        p->ended = true;
        sg_live_tell(&p->counted);
        sg_cnd_signal(&p->c);
        sg_mtx_unlock(&p->m);
    } else {
        SG_WAKE_PAUSE();
        sg_wake((sg_task*)w);
        __atomic_store_n(&t->waiter, SG_ENDED, __ATOMIC_RELEASE);
    }
}
/* What waits for a task when it is seen ending: the moment until `SG_ENDED`. */
static inline void* sg_ended_settle(sg_task* t, void* w) {
    while (w == SG_ENDING) {
        sg_yield();
        w = __atomic_load_n(&t->waiter, __ATOMIC_ACQUIRE);
    }
    return w;
}
/* Code that is not async waits for an async task or a delay: its thread sleeps until it ends. */
static void sg_park(sg_task* t, const char* loc) {
    if (sg_ended_settle(t, __atomic_load_n(&t->waiter, __ATOMIC_ACQUIRE)) == SG_ENDED) return;
    sg_parked p;
    sg_mtx_init(&p.m);
    sg_cnd_init(&p.c);
    p.ended = false;
    p.counted = false;
    void* none = NULL;
    if (__atomic_compare_exchange_n(&t->waiter, &none, (void*)((uintptr_t)&p + 1), false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
        sg_mtx_lock(&p.m);
        if (!p.ended) {
            p.counted = sg_live_sleep(loc);
            while (!p.ended) sg_cnd_wait(&p.c, &p.m);
        }
        sg_mtx_unlock(&p.m);
    } else {
        (void)sg_ended_settle(t, none);
    }
    sg_mtx_destroy(&p.m);
    sg_cnd_destroy(&p.c);
}
/* `await t`: whether the task has ended. If not, the async task running now is woken when it
   does; it is the only one that can wait for it, since a task is waited for once. */
static bool sg_ready(sg_task* t, const char* loc) {
    /* A task let go by an exit with an error lets go the task it waits for (1691). */
    if (sg_job_cut()) sg_task_cut(t);
    void* w = __atomic_load_n(&t->waiter, __ATOMIC_ACQUIRE);
    if (!w) {
        void* none = NULL;
        if (__atomic_compare_exchange_n(&t->waiter, &none, (void*)sg_job_now, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
            /* It may end at once: looked at again, as when this task runs again before it is woken. */
            SG_LINGER();
            w = __atomic_load_n(&t->waiter, __ATOMIC_ACQUIRE);
        } else {
            w = none;
        }
    }
    if (sg_ended_settle(t, w) == SG_ENDED) return true;
    sg_job_at(sg_job_now, loc);
    return false;
}

#if SG_UNWIND
/* The bound of a thread of `Task.run` (see `sg_bound`): a panic under a group ends it here. */
__attribute__((noinline)) static void sg_bounded_run(sg_task* task) {
    sg_bound b;
    b.outer = sg_bound_now;
    b.task = task;
#if defined(_WIN32)
    sg_bound_now = &b;
    __try {
        task->run(task);
    } __except (GetExceptionCode() == SG_PANIC_CODE ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        sg_panic_now = 0;
        task->panicked = true;
    }
    sg_bound_now = b.outer;
#else
    b.cfa = __builtin_frame_address(0);
    if (_setjmp(b.at)) {
        sg_bound_now = b.outer;
        sg_panic_now = 0;
        task->panicked = true;
        return;
    }
    sg_bound_now = &b;
    task->run(task);
    sg_bound_now = b.outer;
#endif
}
#endif
static SG_THREAD_MAIN(sg_task_main, p) {
    sg_task* task = p;
    sg_task_now = task;
    sg_me_join(task->order);
#if SG_UNWIND
    /* A thread starts at once, and may be given to a group after: whether its panic ends it alone
       is asked when it panics (`sg_isolates`). */
    sg_bounded_run(task);
#else
    task->run(task);
#endif
    if (sg_scratch.cap > 0) free(sg_scratch.ptr);
#if SG_COUNT
    if (sg_scratch_kept) SG_KEPT(-1);
#endif
    sg_me_leave();
    sg_task_ended(task);
    /* After whoever waits for it was told, and counted awake. */
    sg_live_down(NULL);
    return SG_THREAD_END;
}
/* Whether a task started now is under a group (choice 2632): given to one as it starts, or
   started by a task that is. */
#if SG_UNWIND
static inline bool sg_task_bounded(bool grouped) {
    return grouped || (sg_task_now && __atomic_load_n(&sg_task_now->bounded, __ATOMIC_RELAXED));
}
#endif
static void sg_task_start(sg_task* task, void (*run)(sg_task*), const char* name, const char* at SG_GROUPED_PARAM) {
    task->name = name;
    task->at = at;
    task->run = run;
    task->kind = SG_THREAD;
    task->cut = 0;
    task->holds_in = false;
#if SG_UNWIND
    task->bounded = sg_task_bounded(grouped);
    task->panicked = false;
    task->left = NULL;
#endif
    task->waiter = NULL;
    task->order = __atomic_add_fetch(&sg_mes_started, 1, __ATOMIC_RELAXED);
    sg_live_up();
    int code = sg_thread_start(&task->thread, sg_task_main, task, false);
    if (code != 0) sg_refused(code, "this task", at);
}
/* `wait`, and the drop of a task on a way out with an error: a thread is joined; for the
   others this thread sleeps until they end. After `await` it is quick: the task has ended. */
/* The block of a task given back, as it was taken: on Windows one aligned beyond 16 bytes goes
   back through `_aligned_free`. */
static inline void sg_task_free(void* t) {
    if (((sg_task*)t)->aligned) sg_aligned_free(t);
    else free(t);
}
/* A thread of a task is waited for as the others are, so that the count sees it (`sg_awake`),
   and then joined, which is quick. */
static inline void sg_task_join(sg_task* task, const char* loc) {
    sg_park(task, loc);
    if (task->kind == SG_THREAD) sg_thread_join(task->thread);
}

/* `tasks.add(task)`: the task tells the group of the list when it ends, or now, if it has. */
static void sg_group_add(sg_group** slot, sg_task* t) {
    sg_group* g = *slot;
    if (!g) {
        g = malloc(sizeof(sg_group));
        if (!g) abort();
        sg_mtx_init(&g->m);
        sg_cnd_init(&g->c);
        g->first = g->last = NULL;
        g->ended = 0;
        g->job = NULL;
        g->sleepers = (sg_sleepers){ 0, 0 };
        *slot = g;
    }
    void* none = NULL;
    if (!__atomic_compare_exchange_n(&t->waiter, &none, (void*)((uintptr_t)g + SG_GROUP), false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
        (void)sg_ended_settle(t, none);
        sg_group_told(g, t);
    }
}
static void sg_group_free(sg_group* g) {
    if (!g) return;
    sg_mtx_destroy(&g->m);
    sg_cnd_destroy(&g->c);
    free(g);
}
/* The first task of the group that ended, taken out of it; NULL if none has. */
static sg_task* sg_group_pop(sg_group* g) {
    sg_task* t = g->first;
    if (t) {
        g->first = t->later;
        if (!g->first) g->last = NULL;
        g->ended--;
    }
    return t;
}
/* `await Task.whenAll(tasks)`: whether all `n` tasks of the list have ended; if not, the async
   task running now is woken when one does. */
static bool sg_group_all(sg_group* g, int64_t n, const char* loc) {
    if (n == 0) return true;
    sg_mtx_lock(&g->m);
    bool all = g->ended == n;
    g->job = all ? NULL : sg_job_now;
    sg_mtx_unlock(&g->m);
    if (!all) sg_job_at(sg_job_now, loc);
    return all;
}
/* `await Task.whenAny(ref tasks)`: the first task to end, taken out of the group, or NULL; then
   the async task running now is woken when one ends. */
static sg_task* sg_group_any(sg_group* g, const char* loc) {
    sg_mtx_lock(&g->m);
    sg_task* t = sg_group_pop(g);
    g->job = t ? NULL : sg_job_now;
    sg_mtx_unlock(&g->m);
    if (!t) sg_job_at(sg_job_now, loc);
    return t;
}
/* The same for code that is not async, and for the drop of a list that still holds tasks (on a
   way out with an error): the thread sleeps. */
static void sg_group_park_all(sg_group* g, int64_t n, const char* loc) {
    if (n == 0) return;
    sg_mtx_lock(&g->m);
    while (g->ended < n) sg_sleepers_wait(&g->sleepers, &g->c, &g->m, loc);
    sg_mtx_unlock(&g->m);
}
static sg_task* sg_group_park_any(sg_group* g, const char* loc) {
    sg_mtx_lock(&g->m);
    sg_task* t;
    while (!(t = sg_group_pop(g))) sg_sleepers_wait(&g->sleepers, &g->c, &g->m, loc);
    sg_mtx_unlock(&g->m);
    return t;
}
SG_COLD static _Noreturn void sg_when_any_empty(const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: `Task.whenAny` is given an empty list, so no task could end\n");
    sg_die(loc);
}


/* The pool: the threads that run async tasks, as many as there are cores, started as they are
   needed. As in Tokio, each thread has a queue of its own, a ring of 256 tasks that it takes from
   first in first out and that the others take half of when they have nothing (they steal), and a
   slot for the task that the task it runs woke: that one runs next, while what the two share is
   still in the cache. Three in a row at most come from the slot, so that two tasks that wake each
   other leave the rest a turn; and a thread that looks for work takes it too, so that it need not
   wait for the end of a long task (in Tokio the slot is the thread's own). A task woken outside
   the pool (the main thread, a thread of `Task.run`, the clock, the threads of input and output)
   goes on the queue the threads share, under a lock, and so does half a ring that is full. Every
   61 tasks a thread looks there first, and at its loop of the network.
   A program on the network has a loop of the network for each thread of the pool (1708, see
   `NET_ASYNC_RUNTIME`), and every thread is started when the loops open. A socket goes on the loop
   of the thread that holds the fewest the first time a task waits for it, and stays there (1710),
   so the task of a connection runs where its socket is read, as C's thread on each core does it
   with a listener of its own. A thread with nothing to do waits on its own loop, not on a
   condition, and is woken there (1709: an `eventfd` on Linux, `EVFILT_USER` on macOS, a packet on
   Windows). The tasks a loop wakes go on the ring of the thread in its round, and another thread is
   woken to take some only when more than `SG_SHARE_AT` wait there. A thread busy with one long task
   does not look at its loop: the clock's thread looks at the loops (`sg_pool_watch`), and takes
   what is ready on one that nobody has looked at for a while; another thread then runs it (1711).
   Threads are woken by Tokio's rule: while there is work, one thread at most is woken to look for
   it (it searches), the one that finds it wakes the next, and half the threads at most search at
   once. With one queue under one lock for every thread, an echo over eight connections made a
   million calls of the system's lock (`futex`) on Linux; with one loop for every thread, 50
   connections got 0.64 times the answers of Zig's thread for each connection on four cores. */
#define SG_RING 256
#define SG_LIFO_MOST 3
#define SG_POOL_EVERY 61
#define SG_SHARE_AT 1
#define SG_LOOK_SKIP 4
typedef struct sg_worker {
    /* The ring: this thread alone puts at `tail`; it and the threads that steal take at `head`,
       by exchange; every entry is read and written atomically. */
    _Alignas(64) uint32_t head;
    _Alignas(64) uint32_t tail;
    sg_task* slot;
    sg_task* ring[SG_RING];
    /* Under `sg_pool_lock`: the thread is asleep (on `sg_pool_asleep`; read atomically by the
       watch), waiting on its loop of the network, and woken to search. */
    _Alignas(64) sg_cnd wake;
    struct sg_worker* next_asleep;
    bool asleep;
    bool driving;
    bool notified;
    uint32_t rand;
    /* Its loop of the network: whether a thread is in a round of it (one at a time), the rounds
       it has had, those the watch saw last (the clock's thread alone), and its sockets. */
    _Alignas(64) int polling;
    uint32_t rounds;
    uint32_t watched;
    int64_t sockets;
    /* Where the last task this thread ran began to wait (see `sg_me_t`); this thread's alone. */
    const char* wait_at;
} sg_worker;
static sg_mtx sg_pool_lock = SG_MTX_INIT;
/* The queue the threads share, and its length, read without the lock. */
static sg_task* sg_pool_first = NULL;
static sg_task* sg_pool_last = NULL;
static int64_t sg_pool_shared = 0;
static sg_worker* sg_workers = NULL;
static int sg_pool_threads = 0;
static int sg_pool_most = 0;
static sg_worker* sg_pool_asleep = NULL;
/* The threads that search (the high half) and the threads that are not asleep (the low half),
   in one word, so that both are seen at once. */
static uint64_t sg_pool_state = 0;
#define SG_SEARCHING ((uint64_t)1 << 32)
/* A thread of the pool asleep in a round of its loop of the network (`sg_pool_park`) is counted
   awake (`sg_awake`) once the loop answers, before it wakes the tasks that waited for a socket,
   since a wait lets go of what it holds as it wakes its task, which goes on this thread's ring. */
static _Thread_local bool sg_drive_up = false;
static inline void sg_drive_woke(bool wait, unsigned long n) {
    if (wait && n > 0 && !sg_drive_up) {
        sg_drive_up = true;
        sg_live_up();
    }
}
/* The loops of the network, once a program opens them: one round of the loop of thread `i`
   (waiting or not), and the call that wakes the thread waiting in it. */
static void (*sg_pool_poll)(int i, bool wait) = NULL;
static void (*sg_pool_kick)(int i) = NULL;
/* The thread of the pool this is, whether a task it wakes goes in its slot, and whether it is in
   a round of a loop (the tasks it wakes go on its ring, and nobody is woken meanwhile). */
static _Thread_local sg_worker* sg_worker_now = NULL;
static _Thread_local bool sg_lifo_on = true;
static _Thread_local bool sg_driving_now = false;
static const char* sg_job_run(sg_task* job);
static SG_THREAD_MAIN(sg_worker_main, self);
static void sg_watch_wake(void);
static inline void sg_pool_pause(void) {
#if defined(__x86_64__) || defined(__i386__)
    __builtin_ia32_pause();
#elif defined(__aarch64__) || defined(__arm__)
    __asm__ __volatile__("yield");
#endif
}
/* Under the lock: the threads the pool may have, the number of cores. */
static void sg_pool_size(void) {
    if (sg_workers) return;
#ifdef SG_POOL_MOST
    /* For the tests alone: a pool of one or two threads is soon busy everywhere. */
    int most = SG_POOL_MOST;
#else
    int most = sg_cores();
#endif
    sg_worker* all = sg_alloc((size_t)most * sizeof(sg_worker), 64);
    if (!all) abort();
    SG_KEPT(1);
    memset(all, 0, (size_t)most * sizeof(sg_worker));
    for (int i = 0; i < most; i++) {
        sg_cnd_init(&all[i].wake);
        all[i].rand = 0x9e3779b9u * (uint32_t)(i + 1);
    }
    sg_workers = all;
    __atomic_store_n(&sg_pool_most, most, __ATOMIC_RELEASE);
}
static uint32_t sg_ring_len(sg_worker* w) {
    uint32_t head = __atomic_load_n(&w->head, __ATOMIC_ACQUIRE);
    return __atomic_load_n(&w->tail, __ATOMIC_ACQUIRE) - head;
}
static bool sg_worker_has(sg_worker* w) {
    return sg_ring_len(w) > 0 || __atomic_load_n(&w->slot, __ATOMIC_ACQUIRE) != NULL;
}
/* This thread puts a task on the back of its ring, which has room. */
static void sg_ring_put(sg_worker* w, uint32_t tail, sg_task* job) {
    __atomic_store_n(&w->ring[tail % SG_RING], job, __ATOMIC_RELAXED);
    __atomic_store_n(&w->tail, tail + 1, __ATOMIC_RELEASE);
}
/* The same when the ring may be full: then its first half and the task go on the shared queue. */
static void sg_ring_push(sg_worker* w, sg_task* job) {
    for (;;) {
        uint32_t head = __atomic_load_n(&w->head, __ATOMIC_ACQUIRE);
        uint32_t tail = __atomic_load_n(&w->tail, __ATOMIC_RELAXED);
        if (tail - head < SG_RING) {
            sg_ring_put(w, tail, job);
            return;
        }
        if (!__atomic_compare_exchange_n(&w->head, &head, head + SG_RING / 2, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) continue;
        sg_task* first = NULL;
        sg_task* last = NULL;
        for (uint32_t i = 0; i <= SG_RING / 2; i++) {
            sg_task* t = i < SG_RING / 2 ? __atomic_load_n(&w->ring[(head + i) % SG_RING], __ATOMIC_RELAXED) : job;
            t->next = NULL;
            if (last) last->next = t;
            else first = t;
            last = t;
        }
        sg_mtx_lock(&sg_pool_lock);
        if (sg_pool_last) sg_pool_last->next = first;
        else sg_pool_first = first;
        sg_pool_last = last;
        __atomic_add_fetch(&sg_pool_shared, SG_RING / 2 + 1, __ATOMIC_RELEASE);
        sg_mtx_unlock(&sg_pool_lock);
        return;
    }
}
/* This thread takes the first task of its ring. */
static sg_task* sg_ring_pop(sg_worker* w) {
    uint32_t head = __atomic_load_n(&w->head, __ATOMIC_ACQUIRE);
    for (;;) {
        if (head == __atomic_load_n(&w->tail, __ATOMIC_RELAXED)) return NULL;
        sg_task* job = __atomic_load_n(&w->ring[head % SG_RING], __ATOMIC_RELAXED);
        if (__atomic_compare_exchange_n(&w->head, &head, head + 1, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) return job;
    }
}
/* This thread, whose ring is empty, takes half the ring of `from` (the odd one more): the last
   it runs now, the others go on its ring. The entries are copied before they are taken; if
   anyone took from `from` meanwhile, the exchange fails and they are copied again. */
static sg_task* sg_ring_steal(sg_worker* w, sg_worker* from) {
    uint32_t tail = __atomic_load_n(&w->tail, __ATOMIC_RELAXED);
    uint32_t head = __atomic_load_n(&from->head, __ATOMIC_ACQUIRE);
    for (;;) {
        uint32_t n = __atomic_load_n(&from->tail, __ATOMIC_ACQUIRE) - head;
        if (n == 0) return NULL;
        /* `head` was read before the others took more and put more: read again. */
        if (n > SG_RING) {
            head = __atomic_load_n(&from->head, __ATOMIC_ACQUIRE);
            continue;
        }
        n -= n / 2;
        for (uint32_t i = 0; i < n; i++) {
            sg_task* t = __atomic_load_n(&from->ring[(head + i) % SG_RING], __ATOMIC_RELAXED);
            __atomic_store_n(&w->ring[(tail + i) % SG_RING], t, __ATOMIC_RELAXED);
        }
        if (__atomic_compare_exchange_n(&from->head, &head, head + n, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
            sg_task* job = __atomic_load_n(&w->ring[(tail + n - 1) % SG_RING], __ATOMIC_RELAXED);
            if (n > 1) __atomic_store_n(&w->tail, tail + n - 1, __ATOMIC_RELEASE);
            return job;
        }
    }
}
/* The first task of the shared queue; with `more`, this thread's share of the rest goes on its
   ring as well (the queue over the threads, half a ring at most). */
static sg_task* sg_pool_take_shared(sg_worker* w, bool more) {
    if (__atomic_load_n(&sg_pool_shared, __ATOMIC_ACQUIRE) == 0) return NULL;
    sg_mtx_lock(&sg_pool_lock);
    sg_task* job = sg_pool_first;
    if (job) {
        int64_t n = 1;
        if (more) {
            int64_t room = SG_RING - (int64_t)sg_ring_len(w);
            n = __atomic_load_n(&sg_pool_shared, __ATOMIC_ACQUIRE) / __atomic_load_n(&sg_pool_threads, __ATOMIC_ACQUIRE) + 1;
            if (n > SG_RING / 2) n = SG_RING / 2;
            if (n > room + 1) n = room + 1;
        }
        sg_pool_first = job->next;
        uint32_t tail = __atomic_load_n(&w->tail, __ATOMIC_RELAXED);
        for (int64_t i = 1; i < n && sg_pool_first; i++) {
            sg_task* t = sg_pool_first;
            sg_pool_first = t->next;
            sg_ring_put(w, tail++, t);
            __atomic_sub_fetch(&sg_pool_shared, 1, __ATOMIC_RELEASE);
        }
        if (!sg_pool_first) sg_pool_last = NULL;
        __atomic_sub_fetch(&sg_pool_shared, 1, __ATOMIC_RELEASE);
    }
    sg_mtx_unlock(&sg_pool_lock);
    return job;
}
/* Under the lock: thread `i` of the pool starts, searching. */
static void sg_pool_start(int i, const char* at) {
    __atomic_store_n(&sg_pool_threads, i + 1, __ATOMIC_RELEASE);
    sg_thread thread;
    int code = sg_thread_start(&thread, sg_worker_main, &sg_workers[i], true);
    if (code != 0) sg_refused(code, "the pool of async tasks", at ? at : "");
}
/* Work is there: one more thread searches, unless one does or none is asleep. The thread asleep
   last is woken (in its loop of the network, or on its condition), or a new one started. */
static void sg_pool_notify(const char* at) {
    int most = __atomic_load_n(&sg_pool_most, __ATOMIC_ACQUIRE);
    uint64_t state = __atomic_fetch_add(&sg_pool_state, 0, __ATOMIC_SEQ_CST);
    if (state >= SG_SEARCHING || (uint32_t)state >= (uint32_t)most) return;
    sg_mtx_lock(&sg_pool_lock);
    state = __atomic_load_n(&sg_pool_state, __ATOMIC_SEQ_CST);
    if (state >= SG_SEARCHING || (uint32_t)state >= (uint32_t)most) {
        sg_mtx_unlock(&sg_pool_lock);
        return;
    }
    sg_worker* w = sg_pool_asleep;
    __atomic_add_fetch(&sg_pool_state, SG_SEARCHING + 1, __ATOMIC_SEQ_CST);
    sg_live_up();
    if (w) {
        sg_pool_asleep = w->next_asleep;
        __atomic_store_n(&w->asleep, false, __ATOMIC_SEQ_CST);
        __atomic_store_n(&w->notified, true, __ATOMIC_RELEASE);
        bool driving = w->driving;
        if (!driving) sg_cnd_signal(&w->wake);
        sg_mtx_unlock(&sg_pool_lock);
        if (driving) sg_pool_kick((int)(w - sg_workers));
        return;
    }
    int i = sg_pool_threads;
    if (i >= most) {
        __atomic_sub_fetch(&sg_pool_state, SG_SEARCHING + 1, __ATOMIC_SEQ_CST);
        sg_mtx_unlock(&sg_pool_lock);
        sg_live_down(NULL);
        return;
    }
    sg_pool_start(i, at);
    sg_mtx_unlock(&sg_pool_lock);
}
/* Whether any task waits for a thread: the last thread to stop searching looks once more before
   it sleeps, since a task put meanwhile woke nobody. */
static bool sg_pool_any_work(void) {
    if (__atomic_load_n(&sg_pool_shared, __ATOMIC_ACQUIRE) > 0) return true;
    int n = __atomic_load_n(&sg_pool_threads, __ATOMIC_ACQUIRE);
    for (int i = 0; i < n; i++) {
        if (sg_worker_has(&sg_workers[i])) return true;
    }
    return false;
}
/* A thread with nothing in its ring looks for work in the others (from one chosen at random, as
   it may: half the threads search at most), then on the shared queue. */
static sg_task* sg_pool_steal(sg_worker* w, bool* searching) {
    if (!*searching) {
        uint64_t state = __atomic_load_n(&sg_pool_state, __ATOMIC_SEQ_CST);
        if (2 * (state >> 32) >= (uint64_t)__atomic_load_n(&sg_pool_most, __ATOMIC_ACQUIRE)) return NULL;
        __atomic_add_fetch(&sg_pool_state, SG_SEARCHING, __ATOMIC_SEQ_CST);
        *searching = true;
    }
    int n = __atomic_load_n(&sg_pool_threads, __ATOMIC_ACQUIRE);
    w->rand ^= w->rand << 13;
    w->rand ^= w->rand >> 17;
    w->rand ^= w->rand << 5;
    uint32_t start = w->rand % (uint32_t)n;
    for (int i = 0; i < n; i++) {
        sg_worker* from = &sg_workers[(start + (uint32_t)i) % (uint32_t)n];
        if (from == w) continue;
        sg_task* job = sg_ring_steal(w, from);
        if (!job && __atomic_load_n(&from->slot, __ATOMIC_ACQUIRE)) job = __atomic_exchange_n(&from->slot, NULL, __ATOMIC_ACQ_REL);
        if (job) return job;
    }
    return sg_pool_take_shared(w, true);
}
/* A round of the loop of the network of thread `l` on this thread, unless another thread is in
   one: whether it was. The tasks it wakes go on this thread's ring, or from the clock's thread on
   the shared queue. */
static bool sg_pool_round(sg_worker* l, bool wait) {
    int none = 0;
    if (!__atomic_compare_exchange_n(&l->polling, &none, 1, false, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED)) return false;
    /* A thread that waits on its own loop looks, once it holds the loop, whether it was woken:
       the clock's short round, which held the loop a moment ago, may have taken the wake that
       `sg_pool_notify` sent after it set the flag, and nothing else would come. Once the loop is
       held, no other round can take a wake. */
    if (wait && __atomic_load_n(&l->notified, __ATOMIC_ACQUIRE)) wait = false;
    bool was = sg_driving_now;
    sg_driving_now = true;
    sg_pool_poll((int)(l - sg_workers), wait);
    sg_driving_now = was;
    __atomic_add_fetch(&l->rounds, 1, __ATOMIC_RELEASE);
    __atomic_store_n(&l->polling, 0, __ATOMIC_RELEASE);
    return true;
}
/* A thread with nothing to do waits on its loop of the network, or sleeps on its condition in a
   program without one, until it is woken to search or its loop wakes tasks for it. It says
   whether it searches. */
static bool sg_pool_park(sg_worker* w, bool searching) {
    sg_mtx_lock(&sg_pool_lock);
    uint64_t before = __atomic_fetch_sub(&sg_pool_state, (searching ? SG_SEARCHING : 0) + 1, __ATOMIC_SEQ_CST);
    __atomic_store_n(&w->asleep, true, __ATOMIC_RELAXED);
    __atomic_store_n(&w->notified, false, __ATOMIC_RELEASE);
    w->next_asleep = sg_pool_asleep;
    sg_pool_asleep = w;
    sg_mtx_unlock(&sg_pool_lock);
    if (searching && before >> 32 == 1 && sg_pool_any_work()) sg_pool_notify(NULL);
    /* Counted asleep only after that look: a task put while this thread searched woke nobody,
       and the thread that put it may be asleep by now. */
    sg_live_idle();
    sg_mtx_lock(&sg_pool_lock);
    for (;;) {
        if (w->notified) {
            sg_mtx_unlock(&sg_pool_lock);
            if (sg_pool_poll) sg_watch_wake();
            return true;
        }
        if (__atomic_load_n(&sg_pool_poll, __ATOMIC_ACQUIRE)) {
            w->driving = true;
            sg_mtx_unlock(&sg_pool_lock);
            /* In the tests a pause here gives the clock's watch time to be in a round of this
               loop when the thread is woken (see `sg_pool_round`). */
            SG_LINGER();
            /* The clock's thread may be in a short round of this loop (it read the thread awake
               before it slept): it is soon done. */
            while (!sg_pool_round(w, true)) sg_pool_pause();
            bool up = sg_drive_up;
            sg_drive_up = false;
            sg_mtx_lock(&sg_pool_lock);
            w->driving = false;
            if (w->notified || !sg_worker_has(w)) {
                /* Counted by whoever told it, or asleep again: the count the answer of the loop
                   gave is let go. */
                if (up) sg_live_idle();
                continue;
            }
            /* The loop woke tasks for this thread: it is awake again, not searching. */
            for (sg_worker** p = &sg_pool_asleep; *p; p = &(*p)->next_asleep) {
                if (*p == w) {
                    *p = w->next_asleep;
                    break;
                }
            }
            __atomic_store_n(&w->asleep, false, __ATOMIC_SEQ_CST);
            __atomic_add_fetch(&sg_pool_state, 1, __ATOMIC_SEQ_CST);
            if (!up) sg_live_up();
            sg_mtx_unlock(&sg_pool_lock);
            sg_watch_wake();
            if (sg_ring_len(w) > SG_SHARE_AT) sg_pool_notify(NULL);
            return false;
        }
        sg_cnd_wait(&w->wake, &sg_pool_lock);
    }
}
/* The next task of this thread: its slot, its ring, the shared queue; the shared queue first
   every 61 tasks. */
static sg_task* sg_pool_next(sg_worker* w, uint32_t tick) {
    sg_task* job = NULL;
    if (tick % SG_POOL_EVERY == 0) job = sg_pool_take_shared(w, false);
    if (!job && __atomic_load_n(&w->slot, __ATOMIC_ACQUIRE)) job = __atomic_exchange_n(&w->slot, NULL, __ATOMIC_ACQ_REL);
    if (!job) job = sg_ring_pop(w);
    if (!job) job = sg_pool_take_shared(w, true);
    return job;
}
/* Runs a task, and after it the tasks it woke into the slot, three in a row at most. */
static void sg_pool_run(sg_worker* w, sg_task* job) {
    for (int polls = 0;;) {
        __atomic_store_n(&job->state, SG_RUNNING, __ATOMIC_SEQ_CST);
        const char* waits = sg_job_run(job);
        if (waits) w->wait_at = waits;
        job = __atomic_load_n(&w->slot, __ATOMIC_ACQUIRE) ? __atomic_exchange_n(&w->slot, NULL, __ATOMIC_ACQ_REL) : NULL;
        if (!job) break;
        if (++polls == SG_LIFO_MOST) sg_lifo_on = false;
    }
    sg_lifo_on = true;
}
/* A thread of the pool, started to search. */
static SG_THREAD_MAIN(sg_worker_main, self) {
    sg_worker* w = self;
    sg_worker_now = w;
    sg_me_join(0);
    sg_me.also = &w->wait_at;
    bool searching = true;
    int skip = 0;
    for (uint32_t tick = 1;; tick++) {
        sg_task* job = sg_pool_next(w, tick);
        /* Its own sockets before another thread's tasks, which run better where they are; after a
           look that found nothing, the next SG_LOOK_SKIP are left out, the call wasted. */
        if (!job && __atomic_load_n(&sg_pool_poll, __ATOMIC_ACQUIRE)) {
            if (skip > 0) {
                skip--;
            } else if (sg_pool_round(w, false)) {
                job = sg_pool_next(w, 1);
                if (!job) skip = SG_LOOK_SKIP;
            }
        }
        if (!job) job = sg_pool_steal(w, &searching);
        if (!job) {
            searching = sg_pool_park(w, searching);
            continue;
        }
        /* The last thread to stop searching wakes the next if work is left anywhere. Tokio wakes
           it whatever is left: a task woken from a thread of input and output then woke a
           second thread for nothing each time, half as many calls of `futex` again. */
        bool wake = false;
        if (searching) {
            searching = false;
            wake = __atomic_fetch_sub(&sg_pool_state, SG_SEARCHING, __ATOMIC_SEQ_CST) >> 32 == 1 && sg_pool_any_work();
        }
        /* Nobody waits on this thread's loop while it runs the task, which may be long: it looks
           every 61 tasks, and the clock's thread looks when it does not (`sg_pool_watch`). */
        if (tick % SG_POOL_EVERY == 0 && __atomic_load_n(&sg_pool_poll, __ATOMIC_ACQUIRE) && sg_pool_round(w, false) && sg_ring_len(w) > SG_SHARE_AT) wake = true;
        if (wake) sg_pool_notify(job->at);
        sg_pool_run(w, job);
    }
    return SG_THREAD_END;
}
/* A task can run: on this thread's slot (the one there before goes on its ring) or ring, or on
   the shared queue from outside the pool. Nothing of a task is read once it is there: another
   thread may take it, run it to its end and free it. */
static void sg_pool_put(sg_task* job) {
    sg_worker* w = sg_worker_now;
    if (w) {
        if (!sg_driving_now) {
            if (sg_lifo_on) {
                job = __atomic_exchange_n(&w->slot, job, __ATOMIC_ACQ_REL);
                if (!job) return;
            }
            const char* at = job->at;
            sg_ring_push(w, job);
            sg_pool_notify(at);
        } else {
            sg_ring_push(w, job);
        }
        return;
    }
    const char* at = job->at;
    sg_mtx_lock(&sg_pool_lock);
    sg_pool_size();
    job->next = NULL;
    if (sg_pool_last) sg_pool_last->next = job;
    else sg_pool_first = job;
    sg_pool_last = job;
    __atomic_add_fetch(&sg_pool_shared, 1, __ATOMIC_RELEASE);
    sg_mtx_unlock(&sg_pool_lock);
    sg_pool_notify(at);
}
/* The threads the pool has, a loop of the network for each (see `NET_ASYNC_RUNTIME`). */
static int sg_pool_count(void) {
    sg_mtx_lock(&sg_pool_lock);
    sg_pool_size();
    int most = sg_pool_most;
    sg_mtx_unlock(&sg_pool_lock);
    return most;
}
/* The loops of the network are open (`poll` and `kick`): every thread of the pool starts, since a
   socket may go on the loop of any, and those asleep on their condition go to wait on their loop. */
static void sg_pool_drive(void (*poll)(int i, bool wait), void (*kick)(int i), const char* at) {
    sg_mtx_lock(&sg_pool_lock);
    sg_pool_size();
    __atomic_store_n(&sg_pool_kick, kick, __ATOMIC_RELEASE);
    __atomic_store_n(&sg_pool_poll, poll, __ATOMIC_RELEASE);
    for (sg_worker* w = sg_pool_asleep; w; w = w->next_asleep) sg_cnd_signal(&w->wake);
    while (sg_pool_threads < sg_pool_most) {
        __atomic_add_fetch(&sg_pool_state, SG_SEARCHING + 1, __ATOMIC_SEQ_CST);
        sg_live_up();
        sg_pool_start(sg_pool_threads, at);
    }
    sg_mtx_unlock(&sg_pool_lock);
}
/* The socket that goes on a loop now goes on that of the thread with the fewest, this thread's
   when it has no more than the others (1710); the count is its owner's until it is closed. */
static int sg_pool_place(void) {
    int n = __atomic_load_n(&sg_pool_most, __ATOMIC_ACQUIRE);
    int start = sg_worker_now ? (int)(sg_worker_now - sg_workers) : 0;
    int best = start;
    int64_t fewest = INT64_MAX;
    for (int k = 0; k < n; k++) {
        int i = (start + k) % n;
        int64_t c = __atomic_load_n(&sg_workers[i].sockets, __ATOMIC_RELAXED);
        if (c < fewest) {
            fewest = c;
            best = i;
        }
    }
    __atomic_add_fetch(&sg_workers[best].sockets, 1, __ATOMIC_RELAXED);
    return best;
}
static void sg_pool_unplace(int i) { __atomic_sub_fetch(&sg_workers[i].sockets, 1, __ATOMIC_RELAXED); }
/* The watch, on the clock's thread (1711): the loop of a thread that is awake and has had no
   round since the watch looked last, busy with one task for long, is looked at without waiting,
   and the tasks it wakes go on the shared queue, for another thread. Whether any thread was awake;
   the clock's thread looks again soon if one was, later and later if none was. */
static bool sg_pool_watch(void) {
    if (!__atomic_load_n(&sg_pool_poll, __ATOMIC_ACQUIRE)) return false;
    int n = __atomic_load_n(&sg_pool_threads, __ATOMIC_ACQUIRE);
    bool awake = false;
    for (int i = 0; i < n; i++) {
        sg_worker* w = &sg_workers[i];
        uint32_t rounds = __atomic_load_n(&w->rounds, __ATOMIC_ACQUIRE);
        if (!__atomic_load_n(&w->asleep, __ATOMIC_SEQ_CST)) {
            awake = true;
            if (rounds == w->watched) (void)sg_pool_round(w, false);
        }
        w->watched = __atomic_load_n(&w->rounds, __ATOMIC_ACQUIRE);
    }
    return awake;
}
/* Whatever an async task waited for is there: it runs again, now if it is waiting, or once
   more after the round it is in. */
static void sg_wake(sg_task* job) {
    int state = __atomic_load_n(&job->state, __ATOMIC_SEQ_CST);
    for (;;) {
        int next;
        if (state == SG_IDLE) next = SG_QUEUED;
        else if (state == SG_RUNNING) next = SG_WOKEN;
        else return;
        if (__atomic_compare_exchange_n(&job->state, &state, next, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST)) {
            if (next == SG_QUEUED) sg_pool_put(job);
            return;
        }
    }
}
#if SG_UNWIND
/* What an async task that panicked still held of other tasks, in its frame (choice 2633): each is
   let go, then waited for the async way, by `done`, which says whether it has ended and been
   dropped, and has the task woken when it ends if not. */
typedef struct sg_left {
    struct sg_left* next;
    void* place;
    bool (*done)(void* place);
} sg_left;
/* Put on the list of the async task running now as its frame is unwound; that is not the task
   of a thread, whose frames drop what they hold where they are. */
static void sg_left_put(void* place, void (*cut)(void* place), bool (*done)(void* place)) {
    cut(place);
    sg_left* l = (malloc)(sizeof *l);
    if (!l) abort();
    l->place = place;
    l->done = done;
    l->next = sg_job_now->left;
    sg_job_now->left = l;
}
/* The machine of an async task that panicked while it held tasks: it ends once they all have. */
static bool sg_left_poll(sg_task* job) {
    while (job->left) {
        sg_left* l = job->left;
        if (!l->done(l->place)) return false;
        job->left = l->next;
        (free)(l);
    }
    return true;
}
/* The bound of an async task (see `sg_bound`): a panic under a group ends the machine here. */
__attribute__((noinline)) static bool sg_bounded_poll(sg_task* job) {
    sg_bound b;
    b.outer = sg_bound_now;
    b.task = job;
#if defined(_WIN32)
    bool ended = false, caught = false;
    sg_bound_now = &b;
    __try {
        ended = job->poll(job);
    } __except (GetExceptionCode() == SG_PANIC_CODE ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        caught = true;
    }
    sg_bound_now = b.outer;
    if (!caught) return ended;
    sg_panic_now = 0;
    job->panicked = true;
#else
    b.cfa = __builtin_frame_address(0);
    if (!_setjmp(b.at)) {
        sg_bound_now = &b;
        bool ended = job->poll(job);
        sg_bound_now = b.outer;
        return ended;
    }
    sg_bound_now = b.outer;
    sg_panic_now = 0;
    job->panicked = true;
#endif
    job->poll = sg_left_poll;
    return sg_left_poll(job);
}
/* A task taken from whoever waited for it (`wait`, `await`) that panicked: freed, and the panic
   goes on where it was waited for. */
SG_COLD static _Noreturn void sg_took_panicked(sg_task* t) {
    sg_task_free(t);
    sg_repanic();
}
#define SG_TOOK(t) do { if (__builtin_expect((t)->panicked, 0)) sg_took_panicked(t); } while (0)
#else
#define SG_TOOK(t) ((void)0)
#endif
/* Runs the machine of an async task until it ends or has to wait: where it waits (NULL once it
   ended, or for a wait with no place), read while the task is still this thread's. */
static const char* sg_job_run(sg_task* job) {
    sg_task* outer_job = sg_job_now;
    sg_task* outer_task = sg_task_now;
    for (;;) {
        sg_job_now = job;
        sg_task_now = job;
#if SG_UNWIND
        bool ended = __atomic_load_n(&job->bounded, __ATOMIC_RELAXED) ? sg_bounded_poll(job) : job->poll(job);
#else
        bool ended = job->poll(job);
#endif
        sg_job_now = outer_job;
        sg_task_now = outer_task;
        if (ended) {
#if SG_CLOSING
            if (job->closing) sg_closing_left(job);
#endif
            __atomic_store_n(&job->state, SG_FINISHED, __ATOMIC_SEQ_CST);
            sg_task_ended(job);
            return NULL;
        }
        const char* at = job->wait_at;
        int running = SG_RUNNING;
        if (__atomic_compare_exchange_n(&job->state, &running, SG_IDLE, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST)) return at;
        __atomic_store_n(&job->state, SG_RUNNING, __ATOMIC_SEQ_CST);
    }
}
/* An async function called without `await`: its task starts on the caller's thread and runs
   until it first has to wait, as in C#. */
static void sg_job_start(sg_task* job, bool (*poll)(sg_task*), const char* name, const char* at SG_GROUPED_PARAM) {
    job->name = name;
    job->at = at;
    job->poll = poll;
    job->kind = SG_ASYNC;
    job->cut = 0;
    job->holds_in = false;
#if SG_UNWIND
    job->bounded = sg_task_bounded(grouped);
    job->panicked = false;
    job->left = NULL;
#endif
    job->waiter = NULL;
    job->closing = NULL;
    job->next = NULL;
    job->wait_at = NULL;
    job->state = SG_RUNNING;
    const char* waits = sg_job_run(job);
    if (waits) sg_me.at = waits;
}

/* A delay, in the frame of the async function that awaits it, in a task of its own
   (`Task.delay(ms)` kept in a variable), or in a source that cancels itself. `over` is what is
   done when it is over or cancelled; without it the async task that awaits it is woken. The
   delays that look at a token are on a list in its source. */
typedef struct sg_delay {
    int64_t due;
    int64_t order;
    int64_t at;
    int state;
    sg_task* job;
    void (*over)(struct sg_delay*);
    struct sg_cancel* token;
    struct sg_delay* prev;
    struct sg_delay* next;
} sg_delay;
enum { SG_WAITING, SG_OVER, SG_CANCELLED };
/* `armed`: when the source's own delay (`clock`) is due on the clock, 0 while it is not there;
   `want`: when it is to cancel itself, as `after` or the last `cancelAfter` said. A `want` later
   than `armed` is only written down, and the clock puts the delay back for it when `armed`
   comes (1720). */
typedef struct sg_cancel {
    int64_t refs;
    int cancelled;
    sg_delay* first;
    sg_delay clock;
    int64_t armed;
    int64_t want;
    /* A source made by `CancellationSource.linked` (1775): the source of the token it was
       given, which it holds, and `link`, its place on that source's list, which cancels it with
       that source. NULL for any other source, which pays nothing for it. */
    struct sg_cancel* parent;
    sg_delay link;
    /* Made linked: its `parent` is read and let go only under the clock's lock. */
    bool linked;
    /* The lock of `first`, the list of what looks at the source, and of `cancelled` becoming 1.
       A cancel holds the clock's lock and then this one; a wait for a socket, linked to the
       token before each read or send of a server, takes this one alone (1874), so that waits
       on different tokens do not take one lock of the whole program in turn. A linked source's
       lock is taken after its parent's, and the lock of a socket's slot after both. */
    sg_mtx lock;
} sg_cancel;

static sg_mtx sg_clock_lock = SG_MTX_INIT;
#if defined(_WIN32)
static HANDLE sg_clock_timer;
static HANDLE sg_clock_told;
SG_COLD static _Noreturn void sg_refused_timer(const char* at) {
    SG_PANIC_START();
    fprintf(stderr, "panic: the system refused a timer for the clock of delays (os error %lu)\n", (unsigned long)GetLastError());
    sg_die(at);
}
#else
static sg_cnd sg_clock_wait;
#endif
static bool sg_clock_started = false;
static sg_delay** sg_heap = NULL;
static int64_t sg_heap_len = 0;
static int64_t sg_heap_cap = 0;
static int64_t sg_clock_order = 0;
static int64_t sg_now(void) { return sg_clock(CLOCK_MONOTONIC); }
/* The time `cancelAfter` counts from (1786): on Linux the monotonic clock of the kernel's last
   tick and the length of a tick, read without the counter of the processor, which costs much in a
   virtual machine (a server that sets its source before each read and each send spent 3% of its
   time there). It is never before `sg_now()`, so a source never cancels early, and at most a tick
   (1 to 4 ms) late. Elsewhere `sg_now()`. */
#if defined(__linux__)
#ifndef CLOCK_MONOTONIC_COARSE
#define CLOCK_MONOTONIC_COARSE 6
#endif
static int64_t sg_tick_ns = 0;
static int64_t sg_now_late(void) {
    int64_t tick = __atomic_load_n(&sg_tick_ns, __ATOMIC_RELAXED);
    if (tick == 0) {
        struct timespec r;
        tick = clock_getres(CLOCK_MONOTONIC_COARSE, &r) == 0 && r.tv_sec == 0 ? r.tv_nsec : -1;
        __atomic_store_n(&sg_tick_ns, tick, __ATOMIC_RELAXED);
    }
    return tick < 0 ? sg_now() : sg_clock(CLOCK_MONOTONIC_COARSE) + tick;
}
#else
static inline int64_t sg_now_late(void) { return sg_now(); }
#endif
static inline bool sg_sooner(const sg_delay* a, const sg_delay* b) { return a->due < b->due || (a->due == b->due && a->order < b->order); }
static inline void sg_heap_set(int64_t i, sg_delay* d) { sg_heap[i] = d; d->at = i; }
static void sg_heap_up(int64_t i) {
    sg_delay* d = sg_heap[i];
    while (i > 0) {
        int64_t parent = (i - 1) / 2;
        if (!sg_sooner(d, sg_heap[parent])) break;
        sg_heap_set(i, sg_heap[parent]);
        i = parent;
    }
    sg_heap_set(i, d);
}
static void sg_heap_down(int64_t i) {
    sg_delay* d = sg_heap[i];
    for (;;) {
        int64_t child = 2 * i + 1;
        if (child >= sg_heap_len) break;
        if (child + 1 < sg_heap_len && sg_sooner(sg_heap[child + 1], sg_heap[child])) child++;
        if (!sg_sooner(sg_heap[child], d)) break;
        sg_heap_set(i, sg_heap[child]);
        i = child;
    }
    sg_heap_set(i, d);
}
/* A delay on the clock holds one of the count of what could end a wait (`sg_awake`). The clock
   takes the first off (`sg_heap_take`), ends it and only then lets go of its count; any other
   thread that takes one off is counted itself, or is the clock ending another delay. */
static void sg_heap_take(sg_delay* d) {
    int64_t i = d->at;
    d->at = -1;
    sg_heap_len--;
    if (i == sg_heap_len) return;
    sg_delay* moved = sg_heap[sg_heap_len];
    sg_heap_set(i, moved);
    sg_heap_up(i);
    sg_heap_down(moved->at);
}
static void sg_heap_remove(sg_delay* d) {
    sg_heap_take(d);
    sg_outside_end();
}
/* The clock's lock is held, and the lock of the delay's token when it has one (`sg_cancel`). The
   delay may be freed by `over`. A task that awaits the delay sees it over and then takes the
   clock's lock once (`sg_delay_over`), so it goes on only after this has woken it. */
static void sg_delay_end_listed(sg_delay* d, int how) {
    if (d->token) {
        if (d->prev) d->prev->next = d->next;
        else d->token->first = d->next;
        if (d->next) d->next->prev = d->prev;
    }
    void (*over)(sg_delay*) = d->over;
    sg_task* job = d->job;
    __atomic_store_n(&d->state, how, __ATOMIC_RELEASE);
    SG_WAKE_PAUSE();
    if (over) over(d);
    else sg_wake(job);
}
/* The clock's lock is held, not the token's: a delay on the clock, which no one else ends. */
static void sg_delay_end(sg_delay* d, int how) {
    sg_cancel* token = d->token;
    if (token) sg_mtx_lock(&token->lock);
    sg_delay_end_listed(d, how);
    if (token) sg_mtx_unlock(&token->lock);
}
/* The clock's lock is held, and let go while it sleeps: for `ns`, or until it is told of a
   sooner delay (`ns` below zero: only that). On Windows a timer of high resolution keeps the
   time, and an event tells it; the time of a condition variable is counted there in ticks of the
   system's timer, about 16 ms. */
static void sg_clock_sleep(int64_t ns) {
#if defined(_WIN32)
    HANDLE both[2] = { sg_clock_told, sg_clock_timer };
    DWORD count = 1;
    if (ns >= 0) {
        LARGE_INTEGER due;
        due.QuadPart = ns >= 100 ? -(ns / 100) : -1;
        if (SetWaitableTimer(sg_clock_timer, &due, 0, NULL, NULL, FALSE)) count = 2;
    }
    sg_mtx_unlock(&sg_clock_lock);
    WaitForMultipleObjects(count, both, FALSE, count == 2 ? INFINITE : (ns >= 0 ? (DWORD)(ns / 1000000 + 1) : INFINITE));
    sg_mtx_lock(&sg_clock_lock);
#else
    if (ns < 0) sg_cnd_wait(&sg_clock_wait, &sg_clock_lock);
    else (void)sg_cnd_wait_ns(&sg_clock_wait, &sg_clock_lock, ns);
#endif
}
/* The clock's lock is held: the clock is told of a delay sooner than the one it sleeps for. */
static inline void sg_clock_poke(void) {
#if defined(_WIN32)
    SetEvent(sg_clock_told);
#else
    sg_cnd_signal(&sg_clock_wait);
#endif
}
/* The watch of the loops of the network (see `sg_pool_watch`), under the clock's lock: when it
   looks next (-1: not until a thread of the pool wakes, `sg_watch_idle`), how often, and how long
   no thread has been awake. It looks every millisecond while a thread is awake, then every 2, 4,
   up to 10 ms, and stops after a second with no thread awake, as Go's `sysmon` slows down. */
#define SG_WATCH_FIRST 1000000
#define SG_WATCH_MOST 10000000
#define SG_WATCH_QUIET 1000000000
static int64_t sg_watch_at = -1;
static int64_t sg_watch_every = SG_WATCH_FIRST;
static int64_t sg_watch_quiet = 0;
static bool sg_watch_idle = false;
/* A look of the watch, the clock's lock held (and let go meanwhile). */
static void sg_watch_look(void) {
    sg_mtx_unlock(&sg_clock_lock);
    bool awake = sg_pool_watch();
    sg_mtx_lock(&sg_clock_lock);
    if (awake) {
        sg_watch_every = SG_WATCH_FIRST;
        sg_watch_quiet = 0;
    } else {
        sg_watch_quiet += sg_watch_every;
        sg_watch_every = sg_watch_every * 2 > SG_WATCH_MOST ? SG_WATCH_MOST : sg_watch_every * 2;
    }
    if (!awake && sg_watch_quiet >= SG_WATCH_QUIET) {
        /* A thread that wakes after this is seen by the look below, or sees the watch idle and
           sets the next look itself, once this thread lets go of the lock. */
        __atomic_store_n(&sg_watch_idle, true, __ATOMIC_SEQ_CST);
        sg_mtx_unlock(&sg_clock_lock);
        awake = sg_pool_watch();
        sg_mtx_lock(&sg_clock_lock);
        if (!awake) {
            sg_watch_at = -1;
            return;
        }
        (void)__atomic_exchange_n(&sg_watch_idle, false, __ATOMIC_SEQ_CST);
        sg_watch_every = SG_WATCH_FIRST;
        sg_watch_quiet = 0;
    }
    sg_watch_at = sg_now() + sg_watch_every;
}
/* A thread of the pool woke while the watch was idle: the watch looks again. */
static void sg_watch_wake(void) {
    if (!__atomic_load_n(&sg_watch_idle, __ATOMIC_SEQ_CST) || !__atomic_exchange_n(&sg_watch_idle, false, __ATOMIC_SEQ_CST)) return;
    sg_mtx_lock(&sg_clock_lock);
    sg_watch_every = SG_WATCH_FIRST;
    sg_watch_quiet = 0;
    sg_watch_at = sg_now() + sg_watch_every;
    sg_clock_poke();
    sg_mtx_unlock(&sg_clock_lock);
}
static SG_THREAD_MAIN(sg_clock_main, unused) {
    (void)unused;
    sg_mtx_lock(&sg_clock_lock);
    for (;;) {
        int64_t now = sg_now();
        if (sg_watch_at >= 0 && sg_watch_at <= now) {
            sg_watch_look();
            continue;
        }
        if (sg_heap_len == 0) {
            sg_clock_sleep(sg_watch_at < 0 ? -1 : sg_watch_at - now);
            continue;
        }
        sg_delay* first = sg_heap[0];
        if (first->due <= now) {
            sg_heap_take(first);
            sg_delay_end(first, SG_OVER);
            sg_outside_end();
        } else {
            int64_t until = first->due;
            if (sg_watch_at >= 0 && sg_watch_at < until) until = sg_watch_at;
            sg_clock_sleep(until - now);
        }
    }
    return SG_THREAD_END;
}
/* Puts a delay of `ms` on the clock; the clock's lock is held. */
/* The clock's thread starts, the clock's lock held. */
static void sg_clock_start(const char* loc) {
    if (sg_clock_started) return;
#if defined(_WIN32)
    sg_clock_timer = CreateWaitableTimerExW(NULL, NULL, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    sg_clock_told = CreateEventW(NULL, FALSE, FALSE, NULL);
    if (!sg_clock_timer || !sg_clock_told) sg_refused_timer(loc);
#else
    sg_cnd_init_timed(&sg_clock_wait);
#endif
    sg_thread thread;
    int code = sg_thread_start(&thread, sg_clock_main, NULL, true);
    if (code != 0) sg_refused(code, "the clock of delays", loc);
    sg_clock_started = true;
}
/* The loops of the network are open: the clock's thread starts, and watches them. */
static void sg_watch_start(const char* loc) {
    sg_mtx_lock(&sg_clock_lock);
    sg_clock_start(loc);
    sg_watch_at = sg_now() + SG_WATCH_FIRST;
    sg_clock_poke();
    sg_mtx_unlock(&sg_clock_lock);
}
/* Puts a delay on the clock for the moment `due` of `sg_now`; the clock's lock is held. */
static void sg_clock_put_at(sg_delay* d, int64_t due, const char* loc) {
    sg_clock_start(loc);
    d->due = due;
    d->order = sg_clock_order++;
    if (!sg_heap) SG_KEPT(1);
    if (sg_heap_len == sg_heap_cap) sg_heap = sg_grow(sg_heap, &sg_heap_cap, sizeof *sg_heap, _Alignof(__typeof__(*sg_heap)));
    sg_heap_set(sg_heap_len, d);
    sg_heap_len++;
    sg_outside_hold();
    sg_heap_up(sg_heap_len - 1);
    if (d->at == 0) sg_clock_poke();
}
static void sg_clock_put(sg_delay* d, int64_t ms, const char* loc) {
    sg_clock_put_at(d, sg_now() + ms * 1000000, loc);
}
/* `await Task.delay(ms)` and `await Task.delay(ms, read token)`, in the frame of the async
   function. A delay of 0, and one whose token is cancelled, is over at once and does not wait. */
static void sg_delay_start(sg_delay* d, int32_t ms, bool told, sg_cancel* token, const char* loc) {
    if (ms < 0) sg_panicf(loc, "`Task.delay(%d%s)`: a delay is not negative", (int)ms, told ? ", token" : "");
    d->job = sg_job_now;
    d->over = NULL;
    d->token = NULL;
    d->at = -1;
    d->prev = d->next = NULL;
    if ((token && __atomic_load_n(&token->cancelled, __ATOMIC_ACQUIRE)) || (told && sg_job_cut())) { d->state = SG_CANCELLED; return; }
    if (ms == 0) { d->state = SG_OVER; return; }
    d->state = SG_WAITING;
    sg_mtx_lock(&sg_clock_lock);
    if (token && token->cancelled) {
        d->state = SG_CANCELLED;
    } else {
        if (token) {
            sg_mtx_lock(&token->lock);
            d->token = token;
            d->next = token->first;
            if (token->first) token->first->prev = d;
            token->first = d;
            sg_mtx_unlock(&token->lock);
        }
        sg_clock_put(d, ms, loc);
    }
    sg_mtx_unlock(&sg_clock_lock);
}
static inline int sg_delay_state(sg_delay* d) { return __atomic_load_n(&d->state, __ATOMIC_ACQUIRE); }
/* `await Task.delay(ms)`: whether the delay is over. Whoever ended it held the clock's lock
   until the task was woken: taking the lock once waits for that, so the task does not go on,
   end and get freed while it is being woken. */
static inline bool sg_delay_over(sg_delay* d) {
    if (sg_delay_state(d) == SG_WAITING) {
        SG_LINGER();
        if (sg_delay_state(d) == SG_WAITING) return false;
    }
    sg_mtx_lock(&sg_clock_lock);
    sg_mtx_unlock(&sg_clock_lock);
    return true;
}
/* `await Task.delay(ms, read token)`, which can say it was cancelled: a task let go by an exit
   with an error ends it as a cancel of its token would (1692). One without a token runs on. */
static bool sg_delay_over_told(sg_delay* d) {
    if (sg_delay_state(d) == SG_WAITING && sg_job_cut()) {
        sg_mtx_lock(&sg_clock_lock);
        if (d->state == SG_WAITING) {
            if (d->at >= 0) sg_heap_remove(d);
            sg_delay_end(d, SG_CANCELLED);
        }
        sg_mtx_unlock(&sg_clock_lock);
    }
    return sg_delay_over(d);
}

/* `Task.delay(ms)` kept as a task: it ends when the delay is over. */
typedef struct { sg_task head; sg_delay delay; } sg_delay_task;
static void sg_delay_task_over(sg_delay* d) { sg_task_ended(&((sg_delay_task*)((char*)d - offsetof(sg_delay_task, delay)))->head); }
static sg_task* sg_delay_task_new(int32_t ms, const char* loc) {
    if (ms < 0) sg_panicf(loc, "`Task.delay(%d)`: a delay is not negative", (int)ms);
    sg_delay_task* t = malloc(sizeof *t);
    if (!t) abort();
    t->head.kind = SG_DELAY;
    t->head.cut = 0;
    t->head.aligned = false;
#if SG_UNWIND
    /* A delay runs no code of the program, so it never panics (choice 2619). */
    t->head.bounded = false;
    t->head.panicked = false;
    t->head.left = NULL;
#endif
    t->head.name = NULL;
    t->head.at = NULL;
    t->head.waiter = ms == 0 ? SG_ENDED : NULL;
    if (ms > 0) {
        t->delay.over = sg_delay_task_over;
        t->delay.token = NULL;
        t->delay.state = SG_WAITING;
        sg_mtx_lock(&sg_clock_lock);
        sg_clock_put(&t->delay, ms, loc);
        sg_mtx_unlock(&sg_clock_lock);
    }
    return &t->head;
}

/* A `CancellationSource` and its tokens point at one block; `CancellationToken.None` is `NULL`. */
static sg_cancel* sg_cancel_new(void) {
    sg_cancel* c = calloc(1, sizeof *c);
    if (!c) abort();
    c->refs = 1;
    c->clock.at = -1;
    sg_mtx_init(&c->lock);
    return c;
}
static inline sg_cancel* sg_cancel_more(sg_cancel* c) {
    if (c) __atomic_fetch_add(&c->refs, 1, __ATOMIC_RELAXED);
    return c;
}
static void sg_cancel_free(sg_cancel* c, bool held);
static void sg_cancel_last(sg_cancel* c);
/* A source the clock alone still holds, set to cancel itself later, can be seen by no one: no
   variable, token or linked source is left to look at it. It leaves the clock and is freed now,
   not when its time comes (a server that sets a source of each connection to 60 seconds would
   otherwise keep every connection's source, and its place on the clock, that long).
   A reference that may be the last but the clock's is let go under the clock's lock
   (`sg_cancel_last`), and nothing of the source is read after it is let go: once it is, the
   clock may cancel the source and free it at any moment. Any other reference goes in one
   atomic step, without a lock. */
static inline void sg_cancel_less(sg_cancel* c) {
    if (!c) return;
    int64_t refs = __atomic_load_n(&c->refs, __ATOMIC_RELAXED);
    while (refs > 1) {
        if (refs == 2 && __atomic_load_n(&c->armed, __ATOMIC_SEQ_CST) != 0) {
            sg_cancel_last(c);
            return;
        }
        if (__atomic_compare_exchange_n(&c->refs, &refs, refs - 1, true, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED)) return;
    }
    /* The only reference: no one else can take another. */
    if (__atomic_sub_fetch(&c->refs, 1, __ATOMIC_ACQ_REL) == 0) sg_cancel_free(c, false);
}
static inline void sg_drop_source(sg_cancel** p) { sg_cancel_less(*p); *p = NULL; }
static inline sg_cancel* sg_move_source(sg_cancel** p) { sg_cancel* c = *p; *p = NULL; return c; }
#define sg_drop_token sg_drop_source
#define sg_move_token sg_move_source
static inline bool sg_cancelled(const sg_cancel* c) { return c && __atomic_load_n(&c->cancelled, __ATOMIC_ACQUIRE); }
static void sg_cancel_link_over(sg_delay* d);
/* The clock's lock is held, and no source's: a linked source leaves its parent's list, if it is
   still there (under the parent's lock), and lets its parent go. A source cancelled with its
   parent was taken off the list by the parent's cancel, which holds that lock. */
static void sg_cancel_unlink(sg_cancel* c) {
    sg_cancel* parent = c->parent;
    if (!parent) return;
    sg_delay* d = &c->link;
    if (d->token) {
        sg_mtx_lock(&parent->lock);
        if (d->prev) d->prev->next = d->next;
        else d->token->first = d->next;
        if (d->next) d->next->prev = d->prev;
        sg_mtx_unlock(&parent->lock);
        d->token = NULL;
    }
    c->parent = NULL;
    if (__atomic_sub_fetch(&parent->refs, 1, __ATOMIC_ACQ_REL) == 0) sg_cancel_free(parent, true);
}
/* The clock's lock is held: a linked source leaves its parent (1775), which it needs no more;
   the sources linked to this one are cancelled first, then every delay that looks at it ends,
   each in the order they were started, as the interpreter does it. */
static void sg_cancel_held(sg_cancel* c) {
    if (c->cancelled) return;
    /* Before its own lock is taken: a parent's lock comes first. */
    sg_cancel_unlink(c);
    sg_mtx_lock(&c->lock);
    __atomic_store_n(&c->cancelled, 1, __ATOMIC_RELEASE);
    for (int linked = 1; linked >= 0; linked--) {
        sg_delay* last = c->first;
        while (last && last->next) last = last->next;
        while (last) {
            sg_delay* d = last;
            last = d->prev;
            if ((d->over == sg_cancel_link_over) != linked) continue;
            /* A wait for a socket or for a thread is not on the clock. */
            if (d->at >= 0) sg_heap_remove(d);
            sg_delay_end_listed(d, SG_CANCELLED);
        }
    }
    sg_mtx_unlock(&c->lock);
}
/* The clock's lock and the parent's are held: the source of `link` is cancelled with the source
   whose list it was on, and has left that list. */
static void sg_cancel_link_over(sg_delay* d) {
    sg_cancel* c = (sg_cancel*)((char*)d - offsetof(sg_cancel, link));
    d->token = NULL;
    sg_cancel_held(c);
}
/* `CancellationSource.linked(read token)` (1775): a source on the list of the token's source,
   cancelled with it, or at once when it is already; for `CancellationToken.None` a plain one. */
static sg_cancel* sg_cancel_linked(sg_cancel* parent) {
    sg_cancel* c = sg_cancel_new();
    if (!parent) return c;
    if (sg_cancelled(parent)) {
        c->cancelled = 1;
        return c;
    }
    sg_mtx_lock(&sg_clock_lock);
    if (parent->cancelled) {
        c->cancelled = 1;
    } else {
        c->linked = true;
        c->parent = sg_cancel_more(parent);
        c->link.at = -1;
        c->link.over = sg_cancel_link_over;
        c->link.token = parent;
        sg_mtx_lock(&parent->lock);
        c->link.next = parent->first;
        if (parent->first) parent->first->prev = &c->link;
        parent->first = &c->link;
        sg_mtx_unlock(&parent->lock);
    }
    sg_mtx_unlock(&sg_clock_lock);
    return c;
}
/* The last reference to a source is gone. A linked one leaves its parent first, under the
   clock's lock (`held`: the caller holds it); a source made any other way takes no lock. */
static void sg_cancel_free(sg_cancel* c, bool held) {
    if (c->linked) {
        if (!held) sg_mtx_lock(&sg_clock_lock);
        sg_cancel_unlink(c);
        if (!held) sg_mtx_unlock(&sg_clock_lock);
    }
    sg_mtx_destroy(&c->lock);
    free(c);
}
/* A reference to a source on the clock goes, which may leave the clock its only holder. Under
   the clock's lock the clock is not in the middle of cancelling the source (it does that under
   the lock): it holds the source on its heap, and so has not taken it off to cancel it, or has
   let it go already. The reference let go here kept the source alive until the lock was held. */
static void sg_cancel_last(sg_cancel* c) {
    sg_mtx_lock(&sg_clock_lock);
    int64_t left = __atomic_sub_fetch(&c->refs, 1, __ATOMIC_ACQ_REL);
    if (left == 0) {
        sg_cancel_free(c, true);
    } else if (left == 1 && c->clock.at >= 0) {
        /* On the heap, the clock holds a reference: the one left is the clock's. */
        sg_heap_remove(&c->clock);
        __atomic_store_n(&c->armed, 0, __ATOMIC_SEQ_CST);
        __atomic_store_n(&c->refs, 0, __ATOMIC_RELEASE);
        SG_KEPT(-1);
        sg_cancel_free(c, true);
    }
    sg_mtx_unlock(&sg_clock_lock);
}
static void sg_cancel_now(sg_cancel* c) {
    sg_mtx_lock(&sg_clock_lock);
    sg_cancel_held(c);
    sg_mtx_unlock(&sg_clock_lock);
}
/* The clock's lock is held, and the source's own delay is not on the clock: it goes there for
   the moment `want` says, and stays there until that moment holds still (see `sg_cancel`). */
static void sg_cancel_arm(sg_cancel* c, const char* loc) {
    for (;;) {
        int64_t want = __atomic_load_n(&c->want, __ATOMIC_SEQ_CST);
        c->clock.state = SG_WAITING;
        sg_clock_put_at(&c->clock, want, loc);
        __atomic_store_n(&c->armed, want, __ATOMIC_SEQ_CST);
        /* A `cancelAfter` that wrote a sooner time while `armed` was being changed saw the old
           `armed` and went on; it is seen here. */
        if (__atomic_load_n(&c->want, __ATOMIC_SEQ_CST) >= want) return;
        sg_heap_remove(&c->clock);
    }
}
static void sg_cancel_clock_over(sg_delay* d) {
    sg_cancel* c = (sg_cancel*)((char*)d - offsetof(sg_cancel, clock));
    /* In the tests with pauses: a reference to the source let go now finds the clock between
       taking the source off and cancelling it (`ok_cancel_let_go_as_it_fires`). */
    SG_WAKE_PAUSE();
    if (!c->cancelled && __atomic_load_n(&c->want, __ATOMIC_SEQ_CST) > d->due) {
        sg_cancel_arm(c, NULL);
        return;
    }
    __atomic_store_n(&c->armed, 0, __ATOMIC_SEQ_CST);
    sg_cancel_held(c);
    SG_KEPT(-1);
    /* The clock's lock is held: a linked source leaves its parent's list without taking it. */
    if (__atomic_sub_fetch(&c->refs, 1, __ATOMIC_ACQ_REL) == 0) sg_cancel_free(c, true);
}
/* `CancellationSource.after(ms)`: the clock holds the source until it cancels it. */
static sg_cancel* sg_cancel_after(int32_t ms, const char* loc) {
    if (ms < 0) sg_panicf(loc, "`CancellationSource.after(%d)`: a time is not negative", (int)ms);
    sg_cancel* c = sg_cancel_new();
    if (ms == 0) {
        c->cancelled = 1;
        return c;
    }
    c->refs = 2;
    SG_KEPT(1);
    c->clock.over = sg_cancel_clock_over;
    c->want = sg_now() + (int64_t)ms * 1000000;
    sg_mtx_lock(&sg_clock_lock);
    sg_cancel_arm(c, loc);
    sg_mtx_unlock(&sg_clock_lock);
    return c;
}
/* `source.cancelAfter(ms)` (1720): the source cancels itself `ms` from now, in place of the time
   it had, as C#'s `CancelAfter`; a cancelled source stays as it is. A time no sooner than the one
   on the clock is one atomic store, which a server can make before each request: the clock puts
   the source back for it when the earlier time comes. A sooner time, or a source not on the
   clock yet, takes the clock's lock. */
static void sg_cancel_after_again(sg_cancel* c, int32_t ms, const char* loc) {
    if (ms < 0) sg_panicf(loc, "`cancelAfter(%d)`: a time is not negative", (int)ms);
    if (sg_cancelled(c)) return;
    int64_t due = sg_now_late() + (int64_t)ms * 1000000;
    __atomic_store_n(&c->want, due, __ATOMIC_SEQ_CST);
    int64_t armed = __atomic_load_n(&c->armed, __ATOMIC_SEQ_CST);
    if (ms > 0 && armed != 0 && armed <= due) return;
    sg_mtx_lock(&sg_clock_lock);
    if (ms == 0) {
        sg_cancel_held(c);
    } else if (!c->cancelled) {
        if (c->clock.at >= 0) {
            if (c->clock.due > __atomic_load_n(&c->want, __ATOMIC_SEQ_CST)) {
                sg_heap_remove(&c->clock);
                sg_cancel_arm(c, loc);
            }
        } else if (__atomic_load_n(&c->armed, __ATOMIC_SEQ_CST) == 0) {
            (void)sg_cancel_more(c);
            SG_KEPT(1);
            c->clock.over = sg_cancel_clock_over;
            sg_cancel_arm(c, loc);
        }
    }
    sg_mtx_unlock(&sg_clock_lock);
}

/* A `TaskGroup` (1716 to 1719): the tasks given to it that run, linked through `later` and
   `before`. A task that ends tells the group last thing, under its lock, and the group frees it
   there, before the lock is let go; so the group is freed only after every task in it has told it, and a task is touched
   only under the lock. Whoever waits in `whenRoom` or `whenAll` goes on once no more than
   `until` run: an async task (`job`), or threads asleep on `c`. */
typedef struct sg_tgroup {
    sg_mtx m;
    sg_cnd c;
    sg_task* first;
    int64_t count;
    int64_t limit;
    int64_t until;
    sg_task* job;
    int sleepers;
    sg_sleepers asleep;
    /* Where it was made: the place of a wait in its drop. */
    const char* at;
} sg_tgroup;
SG_COLD static _Noreturn void sg_tgroup_limit_wrong(int32_t limit, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: `TaskGroup(%d)`: a group lets at least one task run\n", (int)limit);
    sg_die(loc);
}
/* `TaskGroup()`, `TaskGroup(limit)`. */
static sg_tgroup* sg_tgroup_new(bool limited, int32_t limit, const char* loc) {
    if (limited && limit < 1) sg_tgroup_limit_wrong(limit, loc);
    sg_tgroup* g = calloc(1, sizeof *g);
    if (!g) abort();
    sg_mtx_init(&g->m);
    sg_cnd_init(&g->c);
    g->limit = limited ? limit : 0;
    g->at = loc;
    return g;
}
static void sg_tgroup_told(sg_tgroup* g, sg_task* t) {
    sg_mtx_lock(&g->m);
    if (t->before) t->before->later = t->later;
    else g->first = t->later;
    if (t->later) t->later->before = t->before;
    g->count--;
    if (g->job && g->count <= g->until) {
        sg_task* job = g->job;
        g->job = NULL;
        sg_wake(job);
    }
    if (g->sleepers) sg_sleepers_tell(&g->asleep, &g->c);
    /* Freed under the lock: once the count is down, a `whenAll` may go on and the program end,
       and a task freed after the lock would still be taken when its blocks are counted. */
    sg_task_free(t);
    sg_mtx_unlock(&g->m);
}
/* `group.add(task)`: the group holds the task from now on, and frees it when it ends; one that
   has ended already is freed now. A thread of `Task.run` is not joined: it goes on by itself. */
static void sg_tgroup_add(sg_tgroup* g, sg_task* t) {
#if SG_UNWIND
    /* A task started before it was given is under the group from now on (choice 2632). */
    __atomic_store_n(&t->bounded, true, __ATOMIC_RELAXED);
#endif
    sg_mtx_lock(&g->m);
    void* none = NULL;
    if (__atomic_compare_exchange_n(&t->waiter, &none, (void*)((uintptr_t)g + SG_TGROUP), false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
        if (t->kind == SG_THREAD) sg_thread_detach(t->thread);
        t->before = NULL;
        t->later = g->first;
        if (g->first) g->first->before = t;
        g->first = t;
        g->count++;
        sg_mtx_unlock(&g->m);
        return;
    }
    sg_mtx_unlock(&g->m);
    (void)sg_ended_settle(t, none);
    if (t->kind == SG_THREAD) sg_thread_join(t->thread);
    sg_task_free(t);
}
/* `group.count()`. */
static int64_t sg_tgroup_count(sg_tgroup* g) {
    sg_mtx_lock(&g->m);
    int64_t n = g->count;
    sg_mtx_unlock(&g->m);
    return n;
}
/* Every task of the group is let go (1691): a wait in it that can say so ends. The lock is held. */
static void sg_tgroup_cut_held(sg_tgroup* g) {
    for (sg_task* t = g->first; t; t = t->later) sg_task_cut(t);
}
/* A wait in `whenRoom` or `whenAll`, in the frame of the async function or on the stack of a
   thread: on its token's list while `d.token` is set; `cut` once the token is cancelled. */
typedef struct sg_tgroup_wait {
    sg_delay d;
    sg_tgroup* g;
    sg_cancel* token;
    int64_t until;
    bool all;
    bool told;
    bool thread;
    bool linked;
    bool let_go;
    bool stopped;
    int cut;
    int state;
} sg_tgroup_wait;
/* A cancel, under the clock's lock: the token has taken the wait off its list already. */
static void sg_tgroup_cancel(sg_delay* d) {
    sg_tgroup_wait* w = (sg_tgroup_wait*)d;
    d->token = NULL;
    __atomic_store_n(&w->cut, 1, __ATOMIC_RELEASE);
    if (w->thread) {
        sg_mtx_lock(&w->g->m);
        sg_sleepers_tell(&w->g->asleep, &w->g->c);
        sg_mtx_unlock(&w->g->m);
    } else {
        SG_WAKE_PAUSE();
        sg_wake(d->job);
    }
}
static void sg_tgroup_wait_init(sg_tgroup_wait* w, sg_tgroup* g, bool all, bool told, sg_cancel* token, bool thread) {
    memset(w, 0, sizeof *w);
    w->d.job = thread ? NULL : sg_job_now;
    w->d.over = sg_tgroup_cancel;
    w->d.at = -1;
    w->g = g;
    w->token = told ? token : NULL;
    w->all = all;
    w->told = told;
    w->thread = thread;
    w->until = all ? 0 : (g->limit > 0 ? g->limit - 1 : INT64_MAX);
    w->state = SG_WAITING;
}
/* The wait goes on the token's list, once; true when the token is cancelled already. */
static bool sg_tgroup_link(sg_tgroup_wait* w) {
    if (!w->token || w->linked) return false;
    w->linked = true;
    sg_mtx_lock(&sg_clock_lock);
    bool cancelled = w->token->cancelled;
    if (!cancelled) {
        sg_mtx_lock(&w->token->lock);
        w->d.token = w->token;
        w->d.prev = NULL;
        w->d.next = w->token->first;
        if (w->token->first) w->token->first->prev = &w->d;
        w->token->first = &w->d;
        sg_mtx_unlock(&w->token->lock);
    }
    sg_mtx_unlock(&sg_clock_lock);
    return cancelled;
}
/* The wait is over: it leaves its token's list. A cancel that is waking it is done before. */
static void sg_tgroup_unlink(sg_tgroup_wait* w) {
    if (!w->linked) return;
    sg_mtx_lock(&sg_clock_lock);
    sg_delay* d = &w->d;
    if (d->token) {
        sg_mtx_lock(&d->token->lock);
        if (d->prev) d->prev->next = d->next;
        else d->token->first = d->next;
        if (d->next) d->next->prev = d->prev;
        sg_mtx_unlock(&d->token->lock);
        d->token = NULL;
    }
    sg_mtx_unlock(&sg_clock_lock);
}
/* Whether the wait is to stop: its token is cancelled, or the task waiting was let go. */
static inline bool sg_tgroup_stop(sg_tgroup_wait* w) {
    return w->told && (__atomic_load_n(&w->cut, __ATOMIC_ACQUIRE) || sg_cancelled(w->token) || sg_job_cut());
}
/* `await group.whenRoom()`, `await group.whenAll()`, looked at where the wait starts and each time
   the task is woken: SG_OVER once no more than `until` tasks run, SG_CANCELLED when `whenRoom`
   is told to stop first, or when `whenAll` was told to stop and has let its tasks go and seen
   them end (1718). A task let go lets the group's tasks go (1691). */
static bool sg_tgroup_ready(sg_tgroup_wait* w) {
    if (w->state != SG_WAITING) return true;
    sg_tgroup* g = w->g;
    for (;;) {
        bool stop = sg_tgroup_stop(w);
        sg_mtx_lock(&g->m);
        bool done = g->count <= w->until;
        if (!w->all && (done || stop)) {
            if (g->job == sg_job_now) g->job = NULL;
            sg_mtx_unlock(&g->m);
            sg_tgroup_unlink(w);
            w->state = done ? SG_OVER : SG_CANCELLED;
            return true;
        }
        if (!w->let_go && (stop || sg_job_cut())) {
            w->let_go = true;
            sg_tgroup_cut_held(g);
        }
        w->stopped |= stop;
        if (done) {
            if (g->job == sg_job_now) g->job = NULL;
            sg_mtx_unlock(&g->m);
            sg_tgroup_unlink(w);
            w->state = w->stopped ? SG_CANCELLED : SG_OVER;
            return true;
        }
        g->job = sg_job_now;
        g->until = w->until;
        sg_mtx_unlock(&g->m);
        if (!w->told || !sg_tgroup_link(w)) return false;
        __atomic_store_n(&w->cut, 1, __ATOMIC_RELEASE);
    }
}
static inline void sg_tgroup_start(sg_tgroup_wait* w, sg_tgroup* g, bool all, bool told, sg_cancel* token, const char* loc) {
    sg_tgroup_wait_init(w, g, all, told, token, false);
    if (!sg_tgroup_ready(w)) sg_job_at(w->d.job, loc);
}
/* The same for code that is not async (`group.whenAll().wait()`): the thread sleeps. Gives
   SG_OVER or SG_CANCELLED. */
static int sg_tgroup_block(sg_tgroup* g, bool all, bool told, sg_cancel* token, const char* loc) {
    sg_tgroup_wait w;
    sg_tgroup_wait_init(&w, g, all, told, token, true);
    if (told && sg_tgroup_link(&w)) w.cut = 1;
    sg_mtx_lock(&g->m);
    for (;;) {
        bool stop = told && __atomic_load_n(&w.cut, __ATOMIC_ACQUIRE);
        if (all && stop && !w.let_go) {
            w.let_go = true;
            sg_tgroup_cut_held(g);
        }
        if (g->count <= w.until) {
            w.state = all && stop ? SG_CANCELLED : SG_OVER;
            break;
        }
        if (stop && !all) {
            w.state = SG_CANCELLED;
            break;
        }
        g->sleepers++;
        sg_sleepers_wait(&g->asleep, &g->c, &g->m, loc);
        g->sleepers--;
    }
    sg_mtx_unlock(&g->m);
    sg_tgroup_unlink(&w);
    return w.state;
}
/* The group is let go of: an exit with an error lets its tasks go and waits for them (an async
   function has awaited them before, see `drops`), then it is freed. */
static void sg_tgroup_free(sg_tgroup* g) {
    sg_mtx_destroy(&g->m);
    sg_cnd_destroy(&g->c);
    free(g);
}
static void sg_drop_tgroup(sg_tgroup** p) {
    sg_tgroup* g = *p;
    if (!g) return;
    *p = NULL;
    sg_mtx_lock(&g->m);
    sg_tgroup_cut_held(g);
    while (g->count > 0) {
        g->sleepers++;
        sg_sleepers_wait(&g->asleep, &g->c, &g->m, g->at);
        g->sleepers--;
    }
    sg_mtx_unlock(&g->m);
    sg_tgroup_free(g);
}
static inline sg_tgroup* sg_move_tgroup(sg_tgroup** p) { sg_tgroup* g = *p; *p = NULL; return g; }
/* An async function's way out with an error: the group's tasks are let go, and the task waits
   until they have ended (see `drops`). */
static bool sg_tgroup_settled(sg_tgroup* g) {
    sg_mtx_lock(&g->m);
    bool done = g->count == 0;
    g->job = done ? NULL : sg_job_now;
    g->until = 0;
    sg_mtx_unlock(&g->m);
    return done;
}
static void sg_tgroup_cut(sg_tgroup* g) {
    sg_mtx_lock(&g->m);
    sg_tgroup_cut_held(g);
    sg_mtx_unlock(&g->m);
}
