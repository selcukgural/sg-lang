typedef struct sg_once_who { struct sg_once* waits; } sg_once_who;
typedef struct sg_once { int state; sg_once_who* by; const char* name; } sg_once;
SG_COLD static _Noreturn void sg_static_circle(const char* name, const char* other, const char* loc) {
    SG_PANIC_START();
    if (other) fprintf(stderr, "panic: the value of `%s` is being found by another task, which waits for `%s`, which this task is finding\n", name, other);
    else fprintf(stderr, "panic: the value of `%s` needs itself: it is read while it is being found\n", name);
    fputs("  the compiler follows the calls, not a function value, so the circle was found when the program ran\n", stderr);
    sg_die(loc);
}
#if SG_THREADS
static sg_mtx sg_once_lock = SG_MTX_INIT;
static sg_cnd sg_once_told = SG_CND_INIT;
static sg_sleepers sg_once_sleepers = { 0, 0 };
static _Thread_local sg_once_who sg_once_me;
static void sg_once_run(sg_once* o, void (*find)(const char*), const char* loc) {
    sg_mtx_lock(&sg_once_lock);
    while (__atomic_load_n(&o->state, __ATOMIC_RELAXED) == 1) {
        /* The thread that finds it, the static that thread waits for, the thread that finds
           that one: back to this thread is a circle. */
        if (o->by == &sg_once_me) { sg_mtx_unlock(&sg_once_lock); sg_static_circle(o->name, NULL, loc); }
        for (sg_once_who* at = o->by; at->waits && __atomic_load_n(&at->waits->state, __ATOMIC_RELAXED) == 1; at = at->waits->by) {
            if (at->waits->by == &sg_once_me) { sg_mtx_unlock(&sg_once_lock); sg_static_circle(o->name, at->waits->name, loc); }
        }
        sg_once_me.waits = o;
        sg_sleepers_wait(&sg_once_sleepers, &sg_once_told, &sg_once_lock, loc);
        sg_once_me.waits = NULL;
    }
    if (__atomic_load_n(&o->state, __ATOMIC_RELAXED) == 2) { sg_mtx_unlock(&sg_once_lock); return; }
    __atomic_store_n(&o->state, 1, __ATOMIC_RELAXED);
    o->by = &sg_once_me;
    sg_mtx_unlock(&sg_once_lock);
    /* A panic while the value is found ends the process (choice 2622): others would wait for it. */
    SG_HELD(1);
    find(loc);
    SG_HELD(-1);
    sg_mtx_lock(&sg_once_lock);
    o->by = NULL;
    __atomic_store_n(&o->state, 2, __ATOMIC_RELEASE);
    sg_sleepers_tell(&sg_once_sleepers, &sg_once_told);
    sg_mtx_unlock(&sg_once_lock);
}
#elif SG_FREESTANDING
static void sg_once_run(sg_once* o, void (*find)(const char*), const char* loc) {
    int before = 0;
    if (__atomic_compare_exchange_n(&o->state, &before, 1, false, __ATOMIC_ACQUIRE, __ATOMIC_ACQUIRE)) {
        find(loc);
        __atomic_store_n(&o->state, 2, __ATOMIC_RELEASE);
        return;
    }
    while (__atomic_load_n(&o->state, __ATOMIC_ACQUIRE) != 2) { }
}
#else
static void sg_once_run(sg_once* o, void (*find)(const char*), const char* loc) {
    if (o->state == 1) sg_static_circle(o->name, NULL, loc);
    o->state = 1;
    find(loc);
    __atomic_store_n(&o->state, 2, __ATOMIC_RELEASE);
}
#endif
