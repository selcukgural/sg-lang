/* A text cut in the middle of a character is cut before it, so that `onPanic` is given UTF-8. */
static void f_onPanic(sg_str v_message);
static _Noreturn void sg_fs_halt(void) {
    static int told;
    if (!__atomic_exchange_n(&told, 1, __ATOMIC_ACQ_REL)) {
        int64_t n = (int64_t)sg_fs_length;
        int64_t bad = sg_utf8_bad((const uint8_t*)sg_fs_message, n);
        f_onPanic((sg_str){ (const uint8_t*)sg_fs_message, bad >= 0 ? bad : n });
    }
    for (;;) { }
}
static _Noreturn void sg_fs_no_parse(void) {
    sg_fs_fputs("panic: a fractional number is read with C's library, which a program without an operating system does not have\n", stderr);
    sg_fs_halt();
}
static _Noreturn void sg_fs_no_fixed(void) {
    sg_fs_fputs("panic: a fractional number is written with more than 18 digits after the point, or is too large or too small for that, and a program without an operating system writes it only with fewer\n", stderr);
    sg_fs_halt();
}
/* `frexp` and `ldexp` by the bits of the number. */
static double sg_fs_frexp(double v, int* e) {
    *e = 0;
    if (v == 0 || v != v || __builtin_isinf(v)) return v;
    uint64_t bits;
    __builtin_memcpy(&bits, &v, 8);
    int exp = (int)(bits >> 52 & 0x7ff);
    if (exp == 0) {
        v *= 0x1p64;
        __builtin_memcpy(&bits, &v, 8);
        exp = (int)(bits >> 52 & 0x7ff) - 64;
    }
    *e = exp - 1022;
    bits = (bits & ~(0x7ffULL << 52)) | (1022ULL << 52);
    __builtin_memcpy(&v, &bits, 8);
    return v;
}
static double sg_fs_ldexp(double v, int e) {
    while (e > 1023) { v *= 0x1p1023; e -= 1023; if (__builtin_isinf(v)) return v; }
    while (e < -1022) { v *= 0x1p-1022; e += 1022; if (v == 0) return v; }
    uint64_t bits = (uint64_t)(e + 1023) << 52;
    double scale;
    __builtin_memcpy(&scale, &bits, 8);
    return v * scale;
}

#if defined(__GNUC__) && !defined(__clang__)
#define SG_FS_PLAIN __attribute__((weak, optimize("no-tree-loop-distribute-patterns")))
#else
#define SG_FS_PLAIN __attribute__((weak))
#endif
SG_FS_PLAIN void* (memcpy)(void* restrict to, const void* restrict from, size_t n) {
    uint8_t* t = (uint8_t*)to;
    const uint8_t* f = (const uint8_t*)from;
    while (n--) *t++ = *f++;
    return to;
}
SG_FS_PLAIN void* (memmove)(void* to, const void* from, size_t n) {
    uint8_t* t = (uint8_t*)to;
    const uint8_t* f = (const uint8_t*)from;
    if (t < f) while (n--) *t++ = *f++;
    else while (n--) t[n] = f[n];
    return to;
}
SG_FS_PLAIN void* (memset)(void* to, int c, size_t n) {
    uint8_t* t = (uint8_t*)to;
    while (n--) *t++ = (uint8_t)c;
    return to;
}
/* A C compiler for macOS writes a `memset` of zeros as `bzero`. */
#if defined(__APPLE__)
SG_FS_PLAIN void bzero(void* to, size_t n) {
    uint8_t* t = (uint8_t*)to;
    while (n--) *t++ = 0;
}
#endif
SG_FS_PLAIN int (memcmp)(const void* a, const void* b, size_t n) {
    const uint8_t* x = (const uint8_t*)a;
    const uint8_t* y = (const uint8_t*)b;
    for (; n; n--, x++, y++) if (*x != *y) return *x < *y ? -1 : 1;
    return 0;
}

