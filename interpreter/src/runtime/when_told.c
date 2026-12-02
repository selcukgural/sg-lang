/* `lock (read token) ... when` (2386): while it sleeps the wait is on the list of its token, and a
   cancel wakes it to look at its condition once more and then give up. A thread links it for each
   sleep; an async task once, in its frame, until the wait is over (`sg_when_told_done`). A token
   that is `CancellationToken.None` is NULL: the wait is the one without a token. */
typedef struct { sg_delay d; sg_cancel* token; sg_when* thread; bool linked; } sg_when_told;
/* A cancel, under the clock's lock: the token has taken the wait off its list already. */
static void sg_when_cut(sg_delay* d) {
    sg_when_told* t = (sg_when_told*)d;
    d->token = NULL;
    if (t->thread) {
        sg_mtx_lock(&t->thread->m);
        t->thread->woken = true;
        sg_live_tell(&t->thread->counted);
        sg_cnd_signal(&t->thread->c);
        sg_mtx_unlock(&t->thread->m);
    } else {
        SG_WAKE_PAUSE();
        sg_wake(d->job);
    }
}
static void sg_when_told_init(sg_when_told* t, sg_cancel* token) {
    memset(t, 0, sizeof *t);
    t->d.over = sg_when_cut;
    t->d.at = -1;
    t->token = token;
}
/* The wait goes on the list of its token: true when the token is cancelled already. */
static bool sg_when_told_link(sg_when_told* t) {
    t->linked = true;
    sg_mtx_lock(&sg_clock_lock);
    bool cancelled = t->token->cancelled;
    if (!cancelled) {
        sg_mtx_lock(&t->token->lock);
        t->d.token = t->token;
        t->d.prev = NULL;
        t->d.next = t->token->first;
        if (t->token->first) t->token->first->prev = &t->d;
        t->token->first = &t->d;
        sg_mtx_unlock(&t->token->lock);
    }
    sg_mtx_unlock(&sg_clock_lock);
    return cancelled;
}
/* The wait is over: it leaves its token's list, unless a cancel took it off. */
static void sg_when_told_done(sg_when_told* t) {
    if (!t->linked) return;
    t->linked = false;
    sg_mtx_lock(&sg_clock_lock);
    sg_delay* d = &t->d;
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
/* The condition fails, with the values locked, on a thread: true, with them still locked, when the
   token is cancelled; else the thread sleeps until a `lock` block on one of them ends or the token
   is cancelled, and takes them again. A token that can cancel ends the wait, so no panic says the
   thread waits alone. */
static bool sg_when_sleep_told(sg_when_link* links, void** values, int count, bool counted, const char* what, const char* hint, const char* loc, const char* at, sg_when_told* t) {
    if (!t->token) {
        sg_when_sleep(links, values, count, counted, what, hint, loc, at);
        return false;
    }
    if (__atomic_load_n(&t->token->cancelled, __ATOMIC_ACQUIRE)) return true;
    sg_when w;
    sg_mtx_init(&w.m);
    sg_cnd_init(&w.c);
    w.woken = false;
    w.counted = false;
    t->thread = &w;
    bool cancelled = sg_when_told_link(t);
    if (!cancelled) {
        sg_when_on(links, values, count, &w, false, what, hint, loc);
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
    }
    sg_when_told_done(t);
    t->thread = NULL;
    sg_mtx_destroy(&w.m);
    sg_cnd_destroy(&w.c);
    return cancelled;
}
/* The same in an async task: true, with the values still locked, when the token is cancelled or
   an exit with an error let the task go; else it waits as `sg_when_wait` does, linked to the token
   until `sg_when_told_done`. */
static bool sg_when_wait_told(sg_when_link* links, void** values, int count, bool counted, const char* what, const char* hint, const char* loc, const char* at, sg_when_told* t) {
    if ((t->token && __atomic_load_n(&t->token->cancelled, __ATOMIC_ACQUIRE)) || sg_job_cut()) return true;
    if (t->token && !t->linked) {
        t->d.job = sg_job_now;
        if (sg_when_told_link(t)) return true;
    }
    sg_when_wait(links, values, count, counted && !t->token, what, hint, loc, at);
    return false;
}
