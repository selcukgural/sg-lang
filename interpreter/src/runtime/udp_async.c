/* The wait in the frame of the task. `state`: SG_WAITING, SG_OVER (with `code` and `list`), or
   SG_CANCELLED. */
typedef struct { sg_wait w; int state; int code; sg_addrinfo* list; } sg_io_lookup;
static void sg_udp_lookup_start(sg_io_lookup* x, sg_str host, sg_cancel* token, const char* loc) {
    x->code = 0;
    x->list = NULL;
    x->state = SG_OVER;
    memset(&x->w, 0, sizeof x->w);
    if (sg_cancelled(token) || sg_job_cut()) {
        x->state = SG_CANCELLED;
        return;
    }
    sg_lookup* f = calloc(1, sizeof *f);
    if (!f) abort();
    if (!sg_udp_host(host, f->host)) {
        free(f);
        x->code = SG_HOST_NOT_FOUND;
        return;
    }
    memcpy(f->port, "0", 2);
    f->away.run = sg_lookup_run;
    f->away.lost = sg_lookup_lost;
    f->away.keep = true;
    x->state = sg_far_start(&f->away, &x->w, token, loc);
}
static bool sg_udp_lookup_ready(sg_io_lookup* x) {
    if (x->state != SG_WAITING) return true;
    if (!sg_wait_settled(&x->w)) return false;
    x->state = sg_wait_state(&x->w);
    if (x->state != SG_CANCELLED) {
        sg_lookup* f = (sg_lookup*)x->w.on.away;
        x->code = f->code;
        x->list = f->code ? NULL : f->list;
        free(f);
    }
    return true;
}
