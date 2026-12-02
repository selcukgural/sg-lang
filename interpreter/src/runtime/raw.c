static void* sg_raw_alloc(int64_t n, size_t size, size_t align, const char* ty, const char* loc) {
    if (n < 0) sg_panicf(loc, "`Memory.allocate` is given a count below 0: %lld", (long long)n);
    if (size != 0 && (uint64_t)n > (uint64_t)(PTRDIFF_MAX - (align > 16 ? align : 16)) / size)
        sg_panicf(loc, "`Memory.allocate` is asked for more memory than an address can count: %lld items of `%s`", (long long)n, ty);
    size_t bytes = (n ? (size_t)n : 1) * (size ? size : 1);
    void* p = align <= 16 ? sg_libc_calloc(1, bytes) : sg_libc_aligned_alloc(align, (bytes + align - 1) & ~(align - 1));
    if (!p) sg_panicf(loc, "`Memory.allocate` found no memory for %lld items of `%s`", (long long)n, ty);
    if (align > 16) memset(p, 0, bytes);
    return p;
}
/* `Memory.reallocate`: the block at `p`, which holds `had` items, made to hold `n`, the first
   of them kept and the rest zero. A type aligned beyond what `realloc` keeps is moved to a new
   block made as `Memory.allocate` makes one. `null` is a block of no items; `realloc` is never
   asked for 0 bytes, which C leaves to each library. */
static void* sg_raw_realloc(void* p, int64_t had, int64_t n, size_t size, size_t align, const char* ty, const char* loc) {
    if (had < 0) sg_panicf(loc, "`Memory.reallocate` is given a count below 0: %lld", (long long)had);
    if (n < 0) sg_panicf(loc, "`Memory.reallocate` is given a count below 0: %lld", (long long)n);
    if (!p && had) sg_panicf(loc, "`Memory.reallocate` is given `null` and an old count of %lld: `null` holds no items", (long long)had);
    if (size != 0 && (uint64_t)n > (uint64_t)(PTRDIFF_MAX - (align > 16 ? align : 16)) / size)
        sg_panicf(loc, "`Memory.reallocate` is asked for more memory than an address can count: %lld items of `%s`", (long long)n, ty);
    size_t bytes = (size_t)n * size, kept = (size_t)(had < n ? had : n) * size;
    size_t room = bytes ? bytes : 1;
    void* q;
    if (align <= 16) q = sg_libc_realloc(p, room);
    else {
        q = sg_libc_aligned_alloc(align, (room + align - 1) & ~(align - 1));
        if (q && p) { memcpy(q, p, kept); sg_raw_aligned_free(p); }
    }
    if (!q) sg_panicf(loc, "`Memory.reallocate` found no memory for %lld items of `%s`", (long long)n, ty);
    memset((char*)q + kept, 0, room - kept);
    return q;
}
/* In a debug build an item of raw memory is reached only where its type may lie. */
static inline void* sg_raw_aligned(const void* at, size_t align, const char* ty, const char* loc) {
    uintptr_t off = (uintptr_t)at & (align - 1);
    if (off) sg_panicf(loc, "raw memory is reached %llu byte(s) past a multiple of %llu, the alignment of `%s`: `Memory.readUnaligned` and `Memory.writeUnaligned` reach it there", (unsigned long long)off, (unsigned long long)align, ty);
    return (void*)at;
}
static inline void sg_raw_copy(const void* source, void* target, int64_t n, size_t size, size_t align, const char* ty, const char* loc) {
    if (n < 0) sg_panicf(loc, "`Memory.copy` is given a count below 0: %lld", (long long)n);
    if (!n) return;
    sg_raw_aligned(source, align, ty, loc);
    sg_raw_aligned(target, align, ty, loc);
    memmove(target, source, (size_t)n * size);
}
/* `Memory.view` and `Memory.viewRef` (`call`). */
static inline int64_t sg_raw_view(const void* at, int64_t n, size_t align, const char* call, const char* ty, const char* loc) {
    if (n < 0) sg_panicf(loc, "`%s` is given a count below 0: %lld", call, (long long)n);
    if (n && !at) sg_panicf(loc, "`%s` is given `null` and a count of %lld", call, (long long)n);
    if (n) sg_raw_aligned(at, align, ty, loc);
    return n;
}
