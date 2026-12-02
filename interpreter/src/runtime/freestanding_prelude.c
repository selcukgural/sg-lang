#include <float.h>
#include <limits.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* The text of a panic, kept until the program's `onPanic` is given it; a longer one is cut. */
#define SG_FS_ROOM 1024
static char sg_fs_message[SG_FS_ROOM];
static size_t sg_fs_length;
typedef struct sg_fs_file sg_fs_file;
#define FILE sg_fs_file
#define stderr ((FILE*)1)
#define stdout ((FILE*)2)

/* The first panic is told and the processor waits for ever after it. A panic on another core
   while one is told, or inside `onPanic`, waits too. */
static int sg_fs_panicking;
static void sg_fs_panic_start(void) {
    if (__atomic_exchange_n(&sg_fs_panicking, 1, __ATOMIC_ACQ_REL)) for (;;) { }
}
#define SG_PANIC_START() sg_fs_panic_start()
static _Noreturn void sg_fs_halt(void);
#define SG_PANIC_END() sg_fs_halt()

static size_t sg_fs_strlen(const char* s) { size_t n = 0; while (s[n]) n++; return n; }
static void sg_fs_put(FILE* f, const char* p, size_t n) {
    if (f != stderr) return;
    size_t room = SG_FS_ROOM - 1 - sg_fs_length;
    if (n > room) n = room;
    for (size_t i = 0; i < n; i++) sg_fs_message[sg_fs_length++] = p[i];
}
static int sg_fs_fputs(const char* s, FILE* f) { sg_fs_put(f, s, sg_fs_strlen(s)); return 0; }
static int sg_fs_fputc(int c, FILE* f) { char b = (char)c; sg_fs_put(f, &b, 1); return c; }
static size_t sg_fs_fwrite(const void* p, size_t size, size_t count, FILE* f) { sg_fs_put(f, (const char*)p, size * count); return count; }
static int sg_fs_fflush(FILE* f) { (void)f; return 0; }

/* `vsnprintf` for the formats the runtime and the program write: `%d`, `%u`, `%x`, `%X` with
   `l`, `ll` or `z`; `%c`, `%s`, `%%`; a width and a precision, written or given (`*`), and the
   flags `-` and `0`. `%f` is the one way left to C's library of writing a fractional number, for more than 18
   digits after the point or a number too large or too small for the exact way of `sg_fixed`:
   here it is a panic. */
static _Noreturn void sg_fs_no_fixed(void);
typedef struct { char* out; size_t room; size_t n; } sg_fs_text;
static void sg_fs_add(sg_fs_text* t, char c) { if (t->n + 1 < t->room) t->out[t->n] = c; t->n++; }
static int sg_fs_vsnprintf(char* out, size_t room, const char* format, va_list args) {
    sg_fs_text t = { out, room, 0 };
    for (const char* f = format; *f; f++) {
        if (*f != '%') { sg_fs_add(&t, *f); continue; }
        f++;
        bool left = false, zero = false;
        for (;; f++) {
            if (*f == '-') left = true;
            else if (*f == '0') zero = true;
            else break;
        }
        int width = 0;
        if (*f == '*') { width = va_arg(args, int); if (width < 0) { left = true; width = -width; } f++; }
        else while (*f >= '0' && *f <= '9') width = width * 10 + (*f++ - '0');
        int precision = -1;
        if (*f == '.') {
            f++;
            precision = 0;
            if (*f == '*') { precision = va_arg(args, int); f++; }
            else while (*f >= '0' && *f <= '9') precision = precision * 10 + (*f++ - '0');
        }
        int size = 0;
        while (*f == 'l') { size++; f++; }
        if (*f == 'z') { size = 3; f++; }
        char digits[24];
        const char* text = digits;
        int len = 0;
        bool negative = false, number = false;
        switch (*f) {
        case 'd': case 'i': {
            long long v = size == 2 ? va_arg(args, long long) : size == 1 ? va_arg(args, long) : size == 3 ? (long long)va_arg(args, size_t) : va_arg(args, int);
            negative = v < 0;
            unsigned long long u = negative ? 0ULL - (unsigned long long)v : (unsigned long long)v;
            char* at = digits + sizeof digits;
            do { *--at = (char)('0' + u % 10); u /= 10; } while (u);
            text = at;
            len = (int)(digits + sizeof digits - at);
            number = true;
            break;
        }
        case 'u': case 'x': case 'X': {
            unsigned long long u = size == 2 ? va_arg(args, unsigned long long) : size == 1 ? va_arg(args, unsigned long) : size == 3 ? va_arg(args, size_t) : va_arg(args, unsigned);
            unsigned base = *f == 'u' ? 10 : 16;
            const char* hex = *f == 'X' ? "0123456789ABCDEF" : "0123456789abcdef";
            char* at = digits + sizeof digits;
            do { *--at = hex[u % base]; u /= base; } while (u);
            text = at;
            len = (int)(digits + sizeof digits - at);
            number = true;
            break;
        }
        case 'c': digits[0] = (char)va_arg(args, int); len = 1; break;
        case 's':
            text = va_arg(args, const char*);
            while ((precision < 0 || len < precision) && text[len]) len++;
            break;
        case '%': digits[0] = '%'; len = 1; break;
        case 'f': sg_fs_no_fixed();
        default: return -1;
        }
        /* A precision on a number is the digits it has at least, none for 0 with a precision of
           0; with one, `0` is not read. */
        if (number && precision == 0 && len == 1 && text[0] == '0') len = 0;
        int least = number && precision > len ? precision - len : 0;
        if (number && precision >= 0) zero = false;
        int fill = width - len - least - (negative ? 1 : 0);
        if (!left && !zero) for (; fill > 0; fill--) sg_fs_add(&t, ' ');
        if (negative) sg_fs_add(&t, '-');
        if (!left && zero) for (; fill > 0; fill--) sg_fs_add(&t, '0');
        for (; least > 0; least--) sg_fs_add(&t, '0');
        for (int i = 0; i < len; i++) sg_fs_add(&t, text[i]);
        for (; fill > 0; fill--) sg_fs_add(&t, ' ');
    }
    if (room > 0) out[t.n < room ? t.n : room - 1] = 0;
    return (int)t.n;
}
static int sg_fs_snprintf(char* out, size_t room, const char* format, ...) {
    va_list args;
    va_start(args, format);
    int n = sg_fs_vsnprintf(out, room, format, args);
    va_end(args);
    return n;
}
static int sg_fs_vfprintf(FILE* f, const char* format, va_list args) {
    if (f != stderr) return 0;
    size_t room = SG_FS_ROOM - sg_fs_length;
    int n = sg_fs_vsnprintf(sg_fs_message + sg_fs_length, room, format, args);
    if (n > 0) sg_fs_length += (size_t)n < room ? (size_t)n : room - 1;
    return n;
}
static int sg_fs_fprintf(FILE* f, const char* format, ...) {
    va_list args;
    va_start(args, format);
    int n = sg_fs_vfprintf(f, format, args);
    va_end(args);
    return n;
}
#define strlen(s) sg_fs_strlen(s)
#define fputs(s, f) sg_fs_fputs(s, f)
#define fputc(c, f) sg_fs_fputc(c, f)
#define fwrite(p, size, count, f) sg_fs_fwrite(p, size, count, f)
#define fflush(f) sg_fs_fflush(f)
#define vsnprintf sg_fs_vsnprintf
#define snprintf sg_fs_snprintf
#define vfprintf sg_fs_vfprintf
#define fprintf sg_fs_fprintf
#define printf(...) sg_fs_fprintf(stdout, __VA_ARGS__)
#define puts(s) sg_fs_fputs(s, stdout)

/* Memory comes from the program's `allocate` and goes back through its `release`, which are
   told the size and the alignment `allocate` was asked for: they are kept in front of the
   block, in 16 bytes (or as many as the alignment, when it is more). A program without them
   allocates nothing (the build refuses what would), and these are never called. */
#if SG_HEAP
static uint8_t* f_allocate(uint64_t v_size, uint64_t v_align);
static void f_release(uint8_t* v_block, uint64_t v_size, uint64_t v_align);
static void* sg_fs_alloc(size_t size, size_t align) {
    if (align < 16) align = 16;
    if (size > SIZE_MAX - align) return NULL;
    uint8_t* block = f_allocate(size + align, align);
    if (!block) return NULL;
    uint64_t* front = (uint64_t*)(block + align);
    front[-2] = size + align;
    front[-1] = align;
    return front;
}
static void sg_fs_free(void* p) {
    if (!p) return;
    uint64_t* front = (uint64_t*)p;
    f_release((uint8_t*)p - front[-1], front[-2], front[-1]);
}
static void* sg_fs_realloc(void* p, size_t size) {
    if (!p) return sg_fs_alloc(size, 16);
    uint64_t* front = (uint64_t*)p;
    size_t had = (size_t)(front[-2] - front[-1]);
    uint8_t* q = (uint8_t*)sg_fs_alloc(size, (size_t)front[-1]);
    if (!q) return NULL;
    for (size_t i = 0; i < had && i < size; i++) q[i] = ((uint8_t*)p)[i];
    sg_fs_free(p);
    return q;
}
#else
static void* sg_fs_alloc(size_t size, size_t align) { (void)size; (void)align; return NULL; }
static void sg_fs_free(void* p) { (void)p; }
static void* sg_fs_realloc(void* p, size_t size) { (void)p; (void)size; return NULL; }
#endif
static void* sg_fs_calloc(size_t count, size_t size) {
    if (size && count > SIZE_MAX / size) return NULL;
    uint8_t* p = (uint8_t*)sg_fs_alloc(count * size, 16);
    if (p) for (size_t i = 0; i < count * size; i++) p[i] = 0;
    return p;
}
/* What runs out of memory ends in `abort`. */
static _Noreturn void sg_fs_abort(void) {
    sg_fs_panic_start();
    sg_fs_fputs("panic: there is no memory left: `allocate` gave `null`\n", stderr);
    sg_fs_halt();
}
#define malloc(n) sg_fs_alloc(n, 16)
#define calloc(count, size) sg_fs_calloc(count, size)
#define realloc(p, n) sg_fs_realloc(p, n)
#define aligned_alloc(align, n) sg_fs_alloc(n, align)
#define free(p) sg_fs_free(p)
#define abort() sg_fs_abort()

void* memcpy(void* restrict to, const void* restrict from, size_t n);
void* memmove(void* to, const void* from, size_t n);
void* memset(void* to, int c, size_t n);
int memcmp(const void* a, const void* b, size_t n);
static void* sg_fs_memchr(const void* p, int c, size_t n) {
    const uint8_t* at = (const uint8_t*)p;
    for (; n; n--, at++) if (*at == (uint8_t)c) return (void*)at;
    return NULL;
}
#define memchr(p, c, n) sg_fs_memchr(p, c, n)
/* `exit` is refused when the program is built; it is here so that the runtime reads. */
#define exit(code) ((void)(code), sg_fs_halt())
#define memcpy(to, from, n) __builtin_memcpy(to, from, n)
#define memmove(to, from, n) __builtin_memmove(to, from, n)
#define memset(to, c, n) __builtin_memset(to, c, n)
#define memcmp(a, b, n) __builtin_memcmp(a, b, n)

/* Of `<math.h>`, what the runtime itself uses; the functions a program would call are refused
   when it is built. */
#define isinf(x) __builtin_isinf(x)
#define isnan(x) __builtin_isnan(x)
#define isfinite(x) __builtin_isfinite(x)
#define signbit(x) __builtin_signbit(x)
#define fabs(x) __builtin_fabs(x)
/* Clang's `<float.h>` defines the last two from its twenty-third version on, as `float`s. */
#undef NAN
#undef INFINITY
#define NAN __builtin_nan("")
#define INFINITY __builtin_inf()
static double sg_fs_frexp(double v, int* e);
static double sg_fs_ldexp(double v, int e);
#define frexp(v, e) sg_fs_frexp(v, e)
#define ldexp(v, e) sg_fs_ldexp(v, e)
/* `double.parse` is refused when the program is built; the runtime's reading of a fractional
   number still reads, and GCC compiles it even when nothing calls it. */
static _Noreturn void sg_fs_no_parse(void);
static double sg_fs_strtod(const char* text, char** end) { (void)text; (void)end; sg_fs_no_parse(); }
#define strtod(text, end) sg_fs_strtod(text, end)
#define strtof(text, end) ((float)sg_fs_strtod(text, end))
static int sg_fs_errno;
#define errno sg_fs_errno
#define EIO 5
#define EINTR 4

