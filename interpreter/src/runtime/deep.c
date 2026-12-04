/* A value of a type that holds values of its own type (a tree, a chain, a JSON value) is dropped
   by the recursion of its drops only `SG_DEEP` calls deep: past them, what is left of it is
   dropped from a list on the heap, so that no value however deep overflows a stack (choice
   2692). Each step of the list goes on with one value where it was left: a struct at its next
   field, a list at its next item, a block freed after what it holds. A step that comes to a
   value inside puts itself back on the list with the place after it, when something is left
   there, and gives that value back as the step to run next, so the values are dropped in the
   order the recursion drops them: `dispose` first, then the fields in their order, the items in
   theirs. */
#define SG_DEEP 256
/* The drop of a value that holds another where it is (a struct, an enum, a `T?`, a `Result`, an
   array), as the drop of a struct always was: the depth is counted where a block is reached. */
#define SG_DEEP_PART static inline
typedef struct sg_deep sg_deep;
typedef struct sg_deep_next sg_deep_next;
typedef sg_deep_next (*sg_deep_step)(sg_deep* s, void* p, int64_t i);
/* The value a step gives back to be dropped next, from its first step; none when `step` is NULL. */
struct sg_deep_next { sg_deep_step step; void* p; };
#define SG_DEEP_DONE ((sg_deep_next){ NULL, NULL })
typedef struct { sg_deep_step step; void* p; int64_t i; } sg_deep_task;
struct sg_deep { sg_deep_task* ptr; int64_t len; int64_t cap; sg_deep_task here[32]; };
SG_COLD static void sg_deep_grow(sg_deep* s) {
    int64_t cap = s->cap * 2;
    sg_deep_task* grown = s->ptr == s->here ? malloc((size_t)cap * sizeof *grown) : realloc(s->ptr, (size_t)cap * sizeof *grown);
    if (!grown) abort();
    if (s->ptr == s->here) memcpy(grown, s->here, sizeof s->here);
    s->ptr = grown;
    s->cap = cap;
}
static inline void sg_deep_push(sg_deep* s, sg_deep_step step, void* p, int64_t i) {
    if (__builtin_expect(s->len == s->cap, 0)) sg_deep_grow(s);
    s->ptr[s->len++] = (sg_deep_task){ step, p, i };
}
static void sg_deep_end(sg_deep* s) {
    if (s->ptr != s->here) free(s->ptr);
}
/* Drops the value at `p` from its step `i` on, and all it holds. A panic of a `dispose` under a
   `TaskGroup` that goes through here frees the list. */
SG_COLD static void sg_deep_run(sg_deep_step step, void* p, int64_t i) {
    sg_deep s __attribute__((cleanup(sg_deep_end)));
    s.ptr = s.here;
    s.len = 0;
    s.cap = 32;
    sg_deep_next next = step(&s, p, i);
    for (;;) {
        while (next.step) next = next.step(&s, next.p, 0);
        if (!s.len) break;
        sg_deep_task t = s.ptr[--s.len];
        next = t.step(&s, t.p, t.i);
    }
}
