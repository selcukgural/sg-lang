typedef struct sg_chan_wait sg_chan_wait;
typedef struct sg_chan {
    sg_mtx m;
    int64_t senders;
    int64_t receivers;
    int64_t cap;
    int64_t head;
    int64_t len;
    size_t size;
    bool aligned;
    void (*drop)(void*);
    /* Who waits to send and who waits to receive, first come first woken. */
    sg_chan_wait* to_send;
    sg_chan_wait* to_send_last;
    sg_chan_wait* to_receive;
    sg_chan_wait* to_receive_last;
    unsigned char* items;
} sg_chan;
/* A thread asleep until it is woken. */
typedef struct { sg_mtx m; sg_cnd c; bool woken; bool counted; } sg_chan_sleeper;
/* One that waits on a channel: a thread (`thread`) or the async task of `d.job`. `d` is what a
   token's cancel ends, on the list of the token while `d.token` is set. `item` is what is sent,
   or where what is received goes; `gave` says how it went: 1 the item went in or came out, 0
   no end of the other kind was left. */
struct sg_chan_wait {
    sg_delay d;
    sg_chan_wait* prev;
    sg_chan_wait* next;
    sg_chan_sleeper* thread;
    sg_chan* chan;
    sg_cancel* token;
    void* item;
    void* dropped;
    bool sends;
    bool listed;
    /* Given a token, so the wait can say it was cancelled: a task let go by an exit with an
       error ends it (1692). */
    bool told;
    /* Put on the token's list once; `d.token` is read only under the clock's lock, since a
       cancel takes it off there. */
    bool linked;
    /* Of a `select` (`SELECT_RUNTIME`): put in the list of its channel in this round, and
       taken out of it by a waker. */
    bool parked;
    bool woke;
    int cut;
    int state;
    int gave;
    /* Where an async task waits: the place of the panic when every task waits (`sg_awake`). */
    const char* loc;
};
SG_COLD static _Noreturn void sg_chan_huge(int64_t cap, size_t size, const char* loc) {
    sg_panicf(loc, "a channel with room for %lld items of %llu bytes does not fit in memory", (long long)cap, (unsigned long long)size);
}
/* `Channel<T>(cap)`: one block, the header and the ring after it. */
static sg_chan* sg_chan_new(int64_t cap, size_t size, size_t align, void (*drop)(void*), const char* loc) {
    if (cap < 1) sg_panicf(loc, "a channel has room for at least one item, and this is %lld", (long long)cap);
    if (size == 0) size = 1;
    if (align < 16) align = 16;
    size_t front = (sizeof(sg_chan) + align - 1) & ~(align - 1);
    if ((uint64_t)cap > (PTRDIFF_MAX - front) / size) sg_chan_huge(cap, size, loc);
    sg_chan* c = sg_alloc(front + (size_t)cap * size, align);
    if (!c) abort();
    memset(c, 0, sizeof *c);
    sg_mtx_init(&c->m);
    c->receivers = 1;
    c->cap = cap;
    c->size = size;
    c->aligned = align > 16;
    c->drop = drop;
    c->items = (unsigned char*)c + front;
    return c;
}
static inline unsigned char* sg_chan_slot(sg_chan* c, int64_t i) { return c->items + (size_t)((c->head + i) % c->cap) * c->size; }
/* The mutex is held: the wait goes last in its list. */
static void sg_chan_list(sg_chan* c, sg_chan_wait* w) {
    sg_chan_wait** first = w->sends ? &c->to_send : &c->to_receive;
    sg_chan_wait** last = w->sends ? &c->to_send_last : &c->to_receive_last;
    w->next = NULL;
    w->prev = *last;
    if (*last) (*last)->next = w;
    else *first = w;
    *last = w;
    w->listed = true;
}
static void sg_chan_unlist(sg_chan* c, sg_chan_wait* w) {
    sg_chan_wait** first = w->sends ? &c->to_send : &c->to_receive;
    sg_chan_wait** last = w->sends ? &c->to_send_last : &c->to_receive_last;
    if (w->prev) w->prev->next = w->next;
    else *first = w->next;
    if (w->next) w->next->prev = w->prev;
    else *last = w->prev;
    w->prev = w->next = NULL;
    w->listed = false;
}
/* The mutex is held: the first that waits to send (`sends`) or to receive is taken out of its
   list and woken, or every one of them with `all`. One woken looks at the channel again. */
static void sg_chan_wake(sg_chan* c, bool sends, bool all) {
    for (;;) {
        sg_chan_wait* w = sends ? c->to_send : c->to_receive;
        if (!w) return;
        sg_chan_unlist(c, w);
        if (w->thread) {
            sg_mtx_lock(&w->thread->m);
            w->thread->woken = true;
            sg_live_tell(&w->thread->counted);
            sg_cnd_signal(&w->thread->c);
            sg_mtx_unlock(&w->thread->m);
        } else {
            SG_WAKE_PAUSE();
            sg_wake(w->d.job);
        }
        if (!all) return;
    }
}
/* One more end: a `Sender` (`sends`) or one more `Channel`. */
static sg_chan* sg_chan_more(sg_chan* c, bool sends) {
    sg_mtx_lock(&c->m);
    if (sends) c->senders++;
    else c->receivers++;
    sg_mtx_unlock(&c->m);
    return c;
}
/* An end lets go. The last of its kind wakes every one that waits on the other side, which now
   goes on alone; the last of all frees the block and drops what is left in it. */
static void sg_chan_less(sg_chan* c, bool sends) {
    sg_mtx_lock(&c->m);
    int64_t left = sends ? --c->senders : --c->receivers;
    if (left == 0) sg_chan_wake(c, !sends, true);
    bool last = c->senders == 0 && c->receivers == 0;
    sg_mtx_unlock(&c->m);
    if (!last) return;
    if (c->drop) {
        for (int64_t i = 0; i < c->len; i++) c->drop(sg_chan_slot(c, i));
    }
    sg_mtx_destroy(&c->m);
    if (c->aligned) sg_aligned_free(c);
    else free(c);
}
static inline void sg_chan_drop_receiver(sg_chan** p) { sg_chan* c = *p; *p = NULL; if (c) sg_chan_less(c, false); }
static inline void sg_chan_drop_sender(sg_chan** p) { sg_chan* c = *p; *p = NULL; if (c) sg_chan_less(c, true); }
static inline sg_chan* sg_chan_move(sg_chan** p) { sg_chan* c = *p; *p = NULL; return c; }
/* The mutex is held: the send or the receive is done if the channel lets it, and `gave` says how.
   An item no end receives is handed back in `dropped`, to be dropped once the mutex is let go. */
static bool sg_chan_try(sg_chan* c, sg_chan_wait* w) {
    if (w->sends) {
        if (c->receivers == 0) {
            w->gave = 0;
            w->dropped = w->item;
            return true;
        }
        if (c->len == c->cap) return false;
        memcpy(sg_chan_slot(c, c->len), w->item, c->size);
        c->len++;
        w->gave = 1;
        sg_chan_wake(c, false, false);
        return true;
    }
    if (c->len > 0) {
        memcpy(w->item, sg_chan_slot(c, 0), c->size);
        c->head = (c->head + 1) % c->cap;
        c->len--;
        w->gave = 1;
        sg_chan_wake(c, true, false);
        return true;
    }
    if (c->senders == 0) {
        w->gave = 0;
        return true;
    }
    return false;
}
/* A cancel, under the clock's lock: the token has taken the wait off its list already. */
static void sg_chan_cut(sg_delay* d) {
    sg_chan_wait* w = (sg_chan_wait*)d;
    d->token = NULL;
    __atomic_store_n(&w->cut, 1, __ATOMIC_RELEASE);
    if (w->thread) {
        sg_mtx_lock(&w->thread->m);
        w->thread->woken = true;
        sg_live_tell(&w->thread->counted);
        sg_cnd_signal(&w->thread->c);
        sg_mtx_unlock(&w->thread->m);
    } else {
        SG_WAKE_PAUSE();
        sg_wake(d->job);
    }
}
static void sg_chan_wait_init(sg_chan_wait* w, sg_chan* c, bool sends, void* item, sg_cancel* token, sg_chan_sleeper* thread) {
    memset(w, 0, sizeof *w);
    w->d.job = thread ? NULL : sg_job_now;
    w->d.over = sg_chan_cut;
    w->d.at = -1;
    w->thread = thread;
    w->chan = c;
    w->token = token;
    w->item = item;
    w->sends = sends;
    w->state = SG_WAITING;
}
/* The mutex is held, and the channel cannot let the wait go on: true when the token is
   cancelled, otherwise the wait is on the token's list (once) and in the channel's. */
/* The wait goes on the list of its token, once: true when the token is cancelled already. */
static bool sg_chan_link(sg_chan_wait* w) {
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
static bool sg_chan_park(sg_chan* c, sg_chan_wait* w) {
    if (__atomic_load_n(&w->cut, __ATOMIC_ACQUIRE)) return true;
    if (w->told && !w->thread && sg_job_cut()) return true;
    if (w->token && !w->linked && sg_chan_link(w)) return true;
    sg_chan_list(c, w);
    return false;
}
/* The wait is over: it leaves its token's list, and an item that no end received is dropped. */
static void sg_chan_done(sg_chan_wait* w) {
    if (w->linked) {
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
    if (w->dropped && w->chan->drop) w->chan->drop(w->dropped);
}
/* `send` and `receive` on a thread: 1 or 0 as `gave` says, -1 when the token is cancelled
   first. A channel that lets the wait go on is not left for a cancel. A sent item the channel
   does not take is dropped. */
static int sg_chan_block(sg_chan* c, bool sends, void* item, sg_cancel* token, const char* loc) {
    sg_chan_sleeper s;
    sg_chan_wait w;
    sg_chan_wait_init(&w, c, sends, item, token, &s);
    bool slept = false;
    int result;
    sg_mtx_lock(&c->m);
    for (;;) {
        if (sg_chan_try(c, &w)) {
            result = w.gave;
            break;
        }
        if (!slept) {
            sg_mtx_init(&s.m);
            sg_cnd_init(&s.c);
            s.counted = false;
            slept = true;
        }
        s.woken = false;
        if (sg_chan_park(c, &w)) {
            result = -1;
            w.dropped = sends ? item : NULL;
            break;
        }
        sg_mtx_unlock(&c->m);
        sg_mtx_lock(&s.m);
        if (!s.woken) {
            s.counted = sg_live_sleep(loc);
            while (!s.woken) sg_cnd_wait(&s.c, &s.m);
        }
        sg_mtx_unlock(&s.m);
        sg_mtx_lock(&c->m);
        if (w.listed) sg_chan_unlist(c, &w);
    }
    sg_mtx_unlock(&c->m);
    sg_chan_done(&w);
    if (slept) {
        sg_mtx_destroy(&s.m);
        sg_cnd_destroy(&s.c);
    }
    return result;
}
static inline int sg_chan_send(sg_chan* c, void* item, sg_cancel* token, const char* loc) { return sg_chan_block(c, true, item, token, loc); }
static inline int sg_chan_receive(sg_chan* c, void* out, sg_cancel* token, const char* loc) { return sg_chan_block(c, false, out, token, loc); }
/* `await sender.sendAsync(item)`, `await channel.receiveAsync()`, in the frame of the async
   function: the work is looked at where it starts and each time the task is woken
   (`sg_chan_ready`), until it is done (SG_OVER, with `gave`) or cancelled (SG_CANCELLED). */
static bool sg_chan_ready(sg_chan_wait* w) {
    if (w->state != SG_WAITING) return true;
    sg_chan* c = w->chan;
    sg_mtx_lock(&c->m);
    if (w->listed) sg_chan_unlist(c, w);
    bool done = true;
    if (sg_chan_try(c, w)) {
        w->state = SG_OVER;
    } else if (sg_chan_park(c, w)) {
        w->state = SG_CANCELLED;
        w->dropped = w->sends ? w->item : NULL;
    } else {
        done = false;
    }
    sg_mtx_unlock(&c->m);
    if (done) sg_chan_done(w);
    else sg_job_at(w->d.job, w->loc);
    return done;
}
static inline void sg_chan_start(sg_chan_wait* w, sg_chan* c, bool sends, void* item, bool told, sg_cancel* token, const char* loc) {
    sg_chan_wait_init(w, c, sends, item, token, NULL);
    w->told = told;
    w->loc = loc;
    (void)sg_chan_ready(w);
}
