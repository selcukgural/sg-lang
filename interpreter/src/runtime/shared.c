typedef struct { int64_t strong; int64_t weak; } __attribute__((aligned(16))) sg_rc;
/* A borrow of a `shared checked` value in progress: it lives in the frame of the function that
   lent it, from where it is lent until the line, the call, the loop or the block that lent it
   ends (`sg_unlend`, also on every way out). The borrows that read are a list, the last first. */
typedef struct sg_guard { struct sg_guard* next; void* held; const char* at; const char* what; bool write; bool reserved; } sg_guard;
typedef struct { sg_guard* reads; sg_guard* write; } __attribute__((aligned(16))) sg_lock;
/* What the leak report says of a value: the name of its type and, for a struct, the first of
   its fields that owns a `shared` value (`through`), with that field's name and the hint. */
typedef struct { const char* name; int (*through)(const void* value); const char* const* fields; const char* const* hints; int singles; } sg_kind;
typedef struct sg_live { struct sg_live* prev; struct sg_live* next; const char* made; const sg_kind* kind; void* value; } __attribute__((aligned(16))) sg_live;
static sg_live sg_alive = { &sg_alive, &sg_alive, NULL, NULL, NULL };
#if SG_THREADS
/* The mutex of a `locked` value: taken by `lock`, in front of the counts. In a program with
   `lock ... when`, the list of those that wait for the value too (see `sg_when_on`). */
typedef struct {
    sg_mtx m;
#if SG_WHEN
    uintptr_t waiters;
#endif
} __attribute__((aligned(16))) sg_mutex;
static sg_mtx sg_alive_lock __attribute__((unused)) = SG_MTX_INIT;
#define SG_ALIVE_TAKE() sg_mtx_lock(&sg_alive_lock)
#define SG_ALIVE_GIVE() sg_mtx_unlock(&sg_alive_lock)
#else
typedef struct { char none; } __attribute__((aligned(16))) sg_mutex;
#define SG_ALIVE_TAKE() ((void)0)
#define SG_ALIVE_GIVE() ((void)0)
#endif

static inline sg_rc* sg_rc_of(void* p) { return (sg_rc*)p - 1; }
/* After a count went to 0 by a subtraction with release: from here on, what the others did before
   they let go has been done. A fence says it, at no cost where the count did not go to 0. The
   thread sanitizer does not follow a fence, and would take the last owner's drop, or the free
   after the last look, to race with what another thread did before letting go: under it the
   count is read with acquire, which it follows (as Rust's `Arc` does under it). */
#if defined(__SANITIZE_THREAD__)
#define SG_RC_UNDER_TSAN 1
#elif defined(__has_feature)
#if __has_feature(thread_sanitizer)
#define SG_RC_UNDER_TSAN 1
#endif
#endif
#ifdef SG_RC_UNDER_TSAN
#define SG_RC_SEEN(count) ((void)__atomic_load_n((count), __ATOMIC_ACQUIRE))
#else
#define SG_RC_SEEN(count) ((void)(count), __atomic_thread_fence(__ATOMIC_ACQUIRE))
#endif
static inline sg_lock* sg_lock_of(void* p) { return (sg_lock*)sg_rc_of(p) - 1; }
static inline sg_mutex* sg_mutex_of(void* p) { return (sg_mutex*)sg_rc_of(p) - 1; }
#if SG_WHEN
/* `lock ... when`: who waits for a value is in a list in front of it, with a link of its own for
   each value it waits for; a thread waits on its own condition (`sg_when`), an async task is woken
   to run again. The lowest bit of `waiters` is a lock of the list alone, held only inside these
   functions and never while code of the program runs, so that an owner that lets go can wake
   the waiters, also while its own task holds the value in a `lock` block. */
typedef struct { sg_mtx m; sg_cnd c; bool woken; bool counted; } sg_when;
typedef struct sg_when_link { struct sg_when_link* next; sg_when* thread; sg_task* job; } sg_when_link;
static inline sg_when_link* sg_when_hold(sg_mutex* mx) {
    for (;;) {
        uintptr_t list = __atomic_load_n(&mx->waiters, __ATOMIC_RELAXED);
        if (!(list & 1) && __atomic_compare_exchange_n(&mx->waiters, &list, list | 1, true, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) return (sg_when_link*)list;
        sg_yield();
    }
}
static inline void sg_when_let(sg_mutex* mx, sg_when_link* list) { __atomic_store_n(&mx->waiters, (uintptr_t)list, __ATOMIC_RELEASE); }
/* Each waiter of the list looks at its condition again. Done while the list is held: a waiter
   takes it off the other lists it is in only after this, and only then lets its link go. */
static void sg_when_wake(sg_when_link* l) {
    while (l) {
        sg_when_link* next = l->next;
        if (l->job) {
            sg_wake(l->job);
        } else {
            sg_mtx_lock(&l->thread->m);
            l->thread->woken = true;
            sg_live_tell(&l->thread->counted);
            sg_cnd_signal(&l->thread->c);
            sg_mtx_unlock(&l->thread->m);
        }
        l = next;
    }
}
/* A `lock` block on the value ends: those that wait for it look again. */
SG_COLD static void sg_when_ended(void* p) {
    sg_mutex* mx = sg_mutex_of(p);
    sg_when_wake(sg_when_hold(mx));
    sg_when_let(mx, NULL);
}
/* An owner lets go, or one that looks at the value: those that wait for it look again, since
   one of them may now be the only owner. True if it was the last of its kind. */
static bool sg_when_let_go(void* p, int64_t* count) {
    sg_mutex* mx = sg_mutex_of(p);
    sg_when_link* list = sg_when_hold(mx);
    bool last = __atomic_fetch_sub(count, 1, __ATOMIC_ACQ_REL) == 1;
    if (!last && list) {
        sg_when_wake(list);
        list = NULL;
    }
    sg_when_let(mx, list);
    return last;
}
#endif
/* `how` says what lies in front of the value (bits 0 and 1), and from bit 2 the alignment of a
   value aligned beyond 16 bytes, which the front is made a multiple of. */
static inline size_t sg_front(int how) {
    size_t front = sizeof(sg_rc) + ((how & 3) == 1 ? sizeof(sg_lock) : (how & 3) == 2 ? sizeof(sg_mutex) : 0) + (SG_TRACK ? sizeof(sg_live) : 0);
    size_t align = (size_t)how >> 2;
    return align ? (front + align - 1) & ~(align - 1) : front;
}
static void* sg_rc_new(size_t size, int how, const sg_kind* kind, const char* made) {
    size_t front = sg_front(how);
    char* block = sg_alloc(front + size, (size_t)how >> 2);
    if (!block) abort();
    void* p = block + front;
    *sg_rc_of(p) = (sg_rc){ 1, 1 };
    if ((how & 3) == 1) *sg_lock_of(p) = (sg_lock){ NULL, NULL };
#if SG_THREADS
    if ((how & 3) == 2) {
        sg_mtx_init(&sg_mutex_of(p)->m);
#if SG_WHEN
        sg_mutex_of(p)->waiters = 0;
#endif
    }
#endif
#if SG_TRACK
    sg_live* live = (sg_live*)block;
    SG_ALIVE_TAKE();
    *live = (sg_live){ sg_alive.prev, &sg_alive, made, kind, p };
    sg_alive.prev->next = live;
    sg_alive.prev = live;
    SG_ALIVE_GIVE();
#else
    (void)kind; (void)made;
#endif
    return p;
}
/* `x.makeUnique()`: whether `p` is the only owner and nothing looks at the value, so it may be
   changed in place. Two loads, one of each count, would not say it: between them one that looks
   could become an owner and let its look go, and both counts would read 1 with two owners. So
   the count of those that look is held at -1 while the owners are counted (as `Arc::is_unique`
   of Rust does): it was 1, which is the owners' own, so no one looks and no one can become an
   owner from a look, and a new look (`sg_rc_weaken`, by another owner) waits until the count is
   back. The acquire loads see every change the other owners made before letting go. */
static inline bool sg_rc_alone(void* p) {
    sg_rc* rc = sg_rc_of(p);
#if SG_THREADS
    int64_t one = 1;
    if (!__atomic_compare_exchange_n(&rc->weak, &one, -1, false, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) return false;
#ifdef SG_ALONE_WAIT
    /* A test holds the count for a while, so that what waits for it is seen to wait. */
    for (volatile int64_t i = 0; i < (SG_ALONE_WAIT); i++) sg_yield();
#endif
    bool alone = __atomic_load_n(&rc->strong, __ATOMIC_ACQUIRE) == 1;
    __atomic_store_n(&rc->weak, 1, __ATOMIC_RELEASE);
    return alone;
#else
    return rc->strong == 1 && rc->weak == 1;
#endif
}
/* `share x`: one more owner. */
static inline void* sg_rc_share(void* p) { if (p) __atomic_fetch_add(&sg_rc_of(p)->strong, 1, __ATOMIC_RELAXED); return p; }
/* `weak x`: one more looker. While `sg_rc_alone` holds the count (-1) it waits, which is a few
   instructions of another thread. */
static inline void* sg_rc_weaken(void* p) {
    if (!p) return p;
#if SG_THREADS
    int64_t* weak = &sg_rc_of(p)->weak;
    int64_t n = __atomic_load_n(weak, __ATOMIC_RELAXED);
    for (;;) {
        if (n < 0) {
            sg_yield();
            n = __atomic_load_n(weak, __ATOMIC_RELAXED);
        } else if (__atomic_compare_exchange_n(weak, &n, n + 1, true, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) {
            return p;
        }
    }
#else
    sg_rc_of(p)->weak += 1;
    return p;
#endif
}
/* An owner lets go: true if it was the last, and the value is to be dropped. */
static inline bool sg_rc_last(void* p, int how) {
#if SG_WHEN
    if ((how & 3) == 2) {
        if (!sg_when_let_go(p, &sg_rc_of(p)->strong)) return false;
    } else
#endif
    if (__atomic_fetch_sub(&sg_rc_of(p)->strong, 1, __ATOMIC_RELEASE) != 1) return false;
    SG_RC_SEEN(&sg_rc_of(p)->strong);
#if SG_TRACK
    sg_live* live = (sg_live*)((char*)p - sg_front(how));
    SG_ALIVE_TAKE();
    live->prev->next = live->next;
    live->next->prev = live->prev;
    SG_ALIVE_GIVE();
#else
    (void)how;
#endif
    return true;
}
/* A looker lets go (or the owners, together, once the value is dropped): the last frees the block. */
static inline void sg_rc_unweak(void* p, int how) {
#if SG_WHEN
    if ((how & 3) == 2) {
        if (!sg_when_let_go(p, &sg_rc_of(p)->weak)) return;
    } else
#endif
    if (__atomic_fetch_sub(&sg_rc_of(p)->weak, 1, __ATOMIC_RELEASE) != 1) return;
    SG_RC_SEEN(&sg_rc_of(p)->weak);
#if SG_THREADS
    if ((how & 3) == 2) sg_mtx_destroy(&sg_mutex_of(p)->m);
#endif
    if (how >> 2) sg_aligned_free((char*)p - sg_front(how));
    else free((char*)p - sg_front(how));
}
/* `share w`: an owner while one is left, otherwise `null`. */
static inline void* sg_rc_upgrade(void* p) {
    if (!p) return NULL;
    int64_t n = __atomic_load_n(&sg_rc_of(p)->strong, __ATOMIC_RELAXED);
    while (n != 0) {
        if (__atomic_compare_exchange_n(&sg_rc_of(p)->strong, &n, n + 1, true, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) return p;
    }
    return NULL;
}

/* An access to a `shared checked` value that a borrow in progress does not allow. */
SG_COLD static _Noreturn void sg_conflict(const char* what, bool changing, const sg_guard* other, const char* loc) {
    SG_PANIC_START();
    const char* doing = other->write ? "changed" : "read";
    fprintf(stderr, "panic: this `%s` is being %s, so it cannot be %s here\n", what, doing, changing ? "changed" : "read");
    fputs("  a `shared checked` value is lent to one that changes it or to any number that read it, not both at once\n", stderr);
    fputs(loc, stderr);
    fprintf(stderr, "  it is being %s from here:\n", doing);
    /* This message already shows a second place, which it keeps over the task's. */
    fputs(other->at, stderr);
    SG_PANIC_END();
}
static inline void sg_look(void* p, const char* what, const char* loc) {
    sg_lock* lock = sg_lock_of(p);
    if (__builtin_expect(lock->write != NULL, 0)) sg_conflict(what, false, lock->write, loc);
}
static inline void sg_change(void* p, const char* what, const char* loc) {
    sg_lock* lock = sg_lock_of(p);
    if (__builtin_expect(lock->write != NULL, 0)) sg_conflict(what, true, lock->write, loc);
    if (__builtin_expect(lock->reads != NULL, 0)) sg_conflict(what, true, lock->reads, loc);
}
/* Lent for longer than the access: to read, to change, or, for the receiver of a method that
   changes it, to read while the arguments are computed (`reserved`, see `sg_change_reserved`). */
static inline void sg_lend(sg_guard* g, void* p, bool write, bool reserved, const char* what, const char* loc) {
    if (g->held == p) return;
    if (write) sg_change(p, what, loc);
    else sg_look(p, what, loc);
    sg_lock* lock = sg_lock_of(p);
    *g = (sg_guard){ NULL, p, loc, what, write, reserved };
    if (write) lock->write = g;
    else { g->next = lock->reads; lock->reads = g; }
}
static inline void sg_drop_read(sg_lock* lock, sg_guard* g) {
    sg_guard** at = &lock->reads;
    while (*at != g) at = &(*at)->next;
    *at = g->next;
}
/* The borrow ends; a borrow that was never made, or has ended, is left as it is. */
static inline void sg_unlend(sg_guard* g) {
    if (!g->held) return;
    sg_lock* lock = sg_lock_of(g->held);
    if (g->write) lock->write = NULL;
    else sg_drop_read(lock, g);
    g->held = NULL;
}
/* The arguments are computed: the receiver is lent to change now, if nothing else looks at it. */
static void sg_change_reserved(sg_guard* g) {
    if (!g->held || !g->reserved) return;
    sg_lock* lock = sg_lock_of(g->held);
    sg_drop_read(lock, g);
    const sg_guard* other = lock->write ? lock->write : lock->reads;
    if (other) sg_conflict(g->what, true, other, g->at);
    lock->write = g;
    g->write = true;
    g->reserved = false;
}

#if SG_THREADS
/* `lock`: a value is taken by its mutex. Two or more are taken in the order of their addresses,
   so two tasks that lock the same values never wait for each other in a circle. */
/* A thread that holds a lock does not end its task alone on a panic (`sg_hold_now`, choice 2622):
   what is locked may be half changed. */
static inline void sg_take(void* p) {
    sg_mtx_lock(&sg_mutex_of(p)->m);
    SG_HELD(1);
}
/* A `lock` block ends. The list is changed only under the mutex, which this thread holds, or by
   an owner that lets go, which only takes from it. */
static inline void sg_give(void* p) {
#if SG_WHEN
    if (__builtin_expect(__atomic_load_n(&sg_mutex_of(p)->waiters, __ATOMIC_RELAXED) != 0, 0)) sg_when_ended(p);
#endif
    SG_HELD(-1);
    sg_mtx_unlock(&sg_mutex_of(p)->m);
}
static inline void sg_take_two(void* a, void* b) {
    if ((uintptr_t)a < (uintptr_t)b) { sg_take(a); sg_take(b); }
    else { sg_take(b); sg_take(a); }
}
static void sg_take_all(void** values, int count) {
    for (int i = 1; i < count; i++) {
        for (int j = i; j > 0 && (uintptr_t)values[j] < (uintptr_t)values[j - 1]; j--) {
            void* v = values[j]; values[j] = values[j - 1]; values[j - 1] = v;
        }
    }
    for (int i = 0; i < count; i++) sg_take(values[i]);
}
SG_COLD static _Noreturn void sg_lock_twice(const char* first, const char* second, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: `%s` and `%s` are one value, which a `lock` takes once\n", first, second);
    sg_die(loc);
}
#if SG_WHEN
/* The values of `lock ... when` taken again after a wait, in the order of their addresses, with
   the order of `values` kept: link `i` is in the list of value `i`. They are not one value twice. */
static void sg_when_take(void** values, int count) {
    uintptr_t last = 0;
    for (int k = 0; k < count; k++) {
        void* next = NULL;
        for (int i = 0; i < count; i++) {
            if ((uintptr_t)values[i] > last && (!next || (uintptr_t)values[i] < (uintptr_t)next)) next = values[i];
        }
        sg_take(next);
        last = (uintptr_t)next;
    }
}
SG_COLD static _Noreturn void sg_when_alone(const char* what, const char* hint, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: %s\n", what);
    sg_die_hint(loc, hint);
}
/* The condition of `lock ... when` fails, with the values locked: the waiter (a thread or the async
   task running now) goes in the list of each value. One that is the only owner of every value
   (`counted`: none is a static), with nothing that looks at them, waits for what no other task
   could change: a panic. Seen under the list, as an owner that lets go changes the count, so
   either this sees it gone or it sees this waiter and wakes it. */
static void sg_when_on(sg_when_link* links, void** values, int count, sg_when* thread, bool counted, const char* what, const char* hint, const char* loc) {
    bool alone = counted;
    for (int i = 0; i < count; i++) {
        sg_mutex* mx = sg_mutex_of(values[i]);
        sg_when_link* list = sg_when_hold(mx);
        sg_rc* rc = sg_rc_of(values[i]);
        alone = alone && __atomic_load_n(&rc->strong, __ATOMIC_ACQUIRE) == 1 && __atomic_load_n(&rc->weak, __ATOMIC_ACQUIRE) == 1;
        links[i] = (sg_when_link){ list, thread, thread ? NULL : sg_job_now };
        sg_when_let(mx, &links[i]);
    }
    if (alone) sg_when_alone(what, hint, loc);
}
/* After a wait, with the values locked again: the links still in a list are taken out (a wake
   takes out the whole list it wakes). A link never put in one is not found. */
static void sg_when_off(sg_when_link* links, void** values, int count) {
    for (int i = 0; i < count; i++) {
        sg_mutex* mx = sg_mutex_of(values[i]);
        sg_when_link* list = sg_when_hold(mx);
        sg_when_link** at = &list;
        while (*at && *at != &links[i]) at = &(*at)->next;
        if (*at) *at = links[i].next;
        sg_when_let(mx, list);
    }
}
/* `lock ... when` on a thread: the locks are let go and the thread sleeps until a waker tells it,
   then takes them again. */
static void sg_when_sleep(sg_when_link* links, void** values, int count, bool counted, const char* what, const char* hint, const char* loc, const char* at) {
    sg_when w;
    sg_mtx_init(&w.m);
    sg_cnd_init(&w.c);
    w.woken = false;
    w.counted = false;
    sg_when_on(links, values, count, &w, counted, what, hint, loc);
    SG_HELD(-count);
    for (int i = 0; i < count; i++) sg_mtx_unlock(&sg_mutex_of(values[i])->m);
    sg_mtx_lock(&w.m);
    if (!w.woken) {
        w.counted = sg_live_sleep(at);
        while (!w.woken) sg_cnd_wait(&w.c, &w.m);
    }
    sg_mtx_unlock(&w.m);
    sg_when_take(values, count);
    sg_when_off(links, values, count);
    sg_mtx_destroy(&w.m);
    sg_cnd_destroy(&w.c);
}
/* `await lock ... when` in an async task: the locks are let go and the machine returns to wait;
   woken, it takes them again where it stopped (`sg_when_off` after). */
static void sg_when_wait(sg_when_link* links, void** values, int count, bool counted, const char* what, const char* hint, const char* loc, const char* at) {
    sg_when_on(links, values, count, NULL, counted, what, hint, loc);
    SG_HELD(-count);
    for (int i = 0; i < count; i++) sg_mtx_unlock(&sg_mutex_of(values[i])->m);
    sg_job_at(links[0].job, at);
}
#endif
#endif

#if SG_TRACK
#define SG_LEAKS 1
/* The `shared` values still alive when the program or a test ends hold each other up: they are
   counted by the type and the place they were made at, the most first, and the first field
   found that owns one of them is named. True if there were any. */
static bool sg_leaks(const char* ended) {
    if (sg_alive.next == &sg_alive) return false;
    sg_out_flush();
    int64_t count = 0;
    for (sg_live* live = sg_alive.next; live != &sg_alive; live = live->next) count++;
    sg_live** first = malloc(sizeof(sg_live*) * (size_t)count);
    int64_t* many = malloc(sizeof(int64_t) * (size_t)count);
    if (!first || !many) abort();
    int64_t groups = 0;
    const char* field = NULL;
    const char* hint = NULL;
    int rank = 2;
    for (sg_live* live = sg_alive.next; live != &sg_alive; live = live->next) {
        int64_t at = 0;
        while (at < groups && !(first[at]->kind->name == live->kind->name && strcmp(first[at]->made, live->made) == 0)) at++;
        if (at == groups) { first[at] = live; many[at] = 0; groups++; }
        many[at]++;
        /* A field that holds one value (a child's `parent`) before one that holds many (the
           parent's `children`): the one that holds one is the side that usually does not own. */
        if (rank > 0 && live->kind->through) {
            int found = live->kind->through(live->value);
            int at_rank = found < live->kind->singles ? 0 : 1;
            if (found >= 0 && at_rank < rank) { field = live->kind->fields[found]; hint = live->kind->hints[found]; rank = at_rank; }
        }
    }
    /* The most first; of two as many, the one made first. */
    for (int64_t i = 1; i < groups; i++) {
        for (int64_t j = i; j > 0 && many[j] > many[j - 1]; j--) {
            sg_live* f = first[j]; first[j] = first[j - 1]; first[j - 1] = f;
            int64_t m = many[j]; many[j] = many[j - 1]; many[j - 1] = m;
        }
    }
    const char* plural = count == 1 ? "value" : "values";
    if (field && count == 1) fprintf(stderr, "leak: %s ended with 1 `shared` value still alive, which holds itself through `%s`\n", ended, field);
    else if (field) fprintf(stderr, "leak: %s ended with %lld `shared` %s still alive, which hold each other through `%s`\n", ended, (long long)count, plural, field);
    else fprintf(stderr, "leak: %s ended with %lld `shared` %s still alive\n", ended, (long long)count, plural);
    fprintf(stderr, "  %lld x `%s`, made here:\n", (long long)many[0], first[0]->kind->name);
    if (groups > 2) {
        int64_t rest = 0;
        for (int64_t i = 2; i < groups; i++) rest += many[i];
        fprintf(stderr, "  and %lld more, made elsewhere\n", (long long)rest);
    }
    fputs(first[0]->made, stderr);
    if (groups > 1) {
        fprintf(stderr, "  %lld x `%s`, made here:\n", (long long)many[1], first[1]->kind->name);
        fputs(first[1]->made, stderr);
    }
    fprintf(stderr, "  hint: %s\n", field ? hint : "one of the values that hold each other should look at the other with `weak`");
    free(first);
    free(many);
    return true;
}
#endif
