#ifndef SG_FREESTANDING
#define SG_FREESTANDING 0
#endif
/* `-ffast-math` and `-Ofast` after `--` make Clang warn at each `NAN` and `INFINITY` of the
   runtime and of the program's own `double.NaN`, which `sg build` has said once already (choice
   2235). Not for the program's own C files, before which the state of the command line comes
   back. */
#if defined(__clang__) && defined(__has_warning)
#if __has_warning("-Wnan-infinity-disabled")
#define SG_NAN_QUIET 1
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnan-infinity-disabled"
#endif
#endif
/* A program may compare a value with itself (`n == n`, `while i < i`), and so does the C
   written for it: the C compiler's word on that speaks of C nobody wrote by hand (choice 2699).
   Not for the program's own C files, before which the state of the command line comes back. */
#if defined(__clang__) || defined(__GNUC__)
#define SG_SELF_QUIET 1
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wtautological-compare"
#endif
#if !SG_FREESTANDING
#if defined(_WIN32)
/* The C library's warnings against `wcscpy` and its kin are for code that does not count its
   lengths; the runtime does. Before the first header of C's library. */
#define _CRT_SECURE_NO_WARNINGS
#endif
#include <math.h>
#include <stdarg.h>
#include <stdbool.h>
/* `offsetof`, which `Memory.offsetOf` is: glibc's other headers do not bring it, macOS's do. */
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#if defined(_WIN32)
/* Windows: only its functions of UTF-16 are called, the text turned at the edge (`sg_wide`). */
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <shellapi.h>
#include <io.h>
#include <fcntl.h>
#elif !(defined(__APPLE__) || defined(__FreeBSD__) || defined(__OpenBSD__) || defined(__NetBSD__))
#include <sys/random.h>
#endif
#endif

#if !SG_FREESTANDING
/* The address below which no more than an eighth of this thread's stack is left (choice 1832), set
   with the guard of the stack; 0 on a thread that did not set it, which is never short. */
static _Thread_local uintptr_t sg_stack_mark;
#endif

#if defined(_WIN32) && !SG_FREESTANDING
/* The output and the standard error on Windows. A stream that is a console is written with
   `WriteConsoleW`, the UTF-8 turned into UTF-16 there: a character split between two writes is
   kept until its last byte comes, and a byte that is not UTF-8 is shown as U+FFFD, as a terminal
   of Linux or macOS shows it; the code page of the console is not changed. A stream that is a
   file or a pipe gets the bytes as they are (in binary mode, set by `sg_start`). The functions of
   C that write to `stdout` and `stderr` come here (the macros below), so that the program's C
   writes the same as elsewhere. A write to a console holds the lock of its stream, as C's own
   writes do: a line of one task is not cut by another's, the bytes kept of a split character are
   one stream's at a time, and a panic, which holds the streams to the end, is written alone. */
static int sg_con_state[3];
static uint8_t sg_con_held[3][4];
static int sg_con_held_n[3];
static int sg_con_index(FILE* f) { return f == stdout ? 1 : f == stderr ? 2 : 0; }
/* Whether the stream `i` (1 the output, 2 the standard error) is a console; asked once. */
static bool sg_con_is(int i) {
    if (!i) return false;
    int state = __atomic_load_n(&sg_con_state[i], __ATOMIC_RELAXED);
    if (!state) {
        DWORD mode;
        HANDLE h = GetStdHandle(i == 1 ? STD_OUTPUT_HANDLE : STD_ERROR_HANDLE);
        state = h && h != INVALID_HANDLE_VALUE && GetConsoleMode(h, &mode) ? 1 : 2;
        __atomic_store_n(&sg_con_state[i], state, __ATOMIC_RELAXED);
    }
    return state == 1;
}
/* How long the UTF-8 character that starts with `b` is, 0 for a byte that cannot start one. */
static int sg_con_width(uint8_t b) { return b < 0x80 ? 1 : b < 0xC2 ? 0 : b < 0xE0 ? 2 : b < 0xF0 ? 3 : b < 0xF5 ? 4 : 0; }
/* Whether the bytes are one whole character of UTF-8: the shortest form, no surrogate. */
static uint32_t sg_con_char(const uint8_t* p, int n, bool* ok) {
    uint32_t c = n == 1 ? p[0] : n == 2 ? p[0] & 0x1F : n == 3 ? p[0] & 0x0F : p[0] & 0x07;
    *ok = true;
    for (int i = 1; i < n; i++) {
        if ((p[i] & 0xC0) != 0x80) { *ok = false; return 0; }
        c = (c << 6) | (p[i] & 0x3F);
    }
    if ((n == 3 && (c < 0x800 || (c >= 0xD800 && c < 0xE000))) || (n == 4 && (c < 0x10000 || c > 0x10FFFF))) *ok = false;
    return c;
}
static void sg_con_put(HANDLE h, const wchar_t* w, size_t n) {
    while (n > 0) {
        DWORD put = 0;
        DWORD part = n > 8192 ? 8192 : (DWORD)n;
        if (!WriteConsoleW(h, w, part, &put, NULL) || put == 0) return;
        w += put;
        n -= put;
    }
}
/* A character into `w` at `k`: one unit of UTF-16, or two. */
static size_t sg_con_unit(wchar_t* w, size_t k, uint32_t c) {
    if (c < 0x10000) { w[k] = (wchar_t)c; return k + 1; }
    c -= 0x10000;
    w[k] = (wchar_t)(0xD800 + (c >> 10));
    w[k + 1] = (wchar_t)(0xDC00 + (c & 0x3FF));
    return k + 2;
}
/* The bytes onto the console of stream `i`. A character that is cut, or wrong, after its first
   byte is one U+FFFD, and what broke it is read again. */
static void sg_con_write(int i, const uint8_t* p, size_t n) {
    HANDLE h = GetStdHandle(i == 1 ? STD_OUTPUT_HANDLE : STD_ERROR_HANDLE);
    wchar_t w[1024];
    size_t k = 0, at = 0;
    uint8_t* held = sg_con_held[i];
    int* held_n = &sg_con_held_n[i];
    bool ok;
    if (*held_n > 0) {
        int width = sg_con_width(held[0]);
        while (*held_n < width && at < n && (p[at] & 0xC0) == 0x80) held[(*held_n)++] = p[at++];
        if (*held_n < width && at == n) return;
        uint32_t c = *held_n == width ? sg_con_char(held, width, &ok) : (ok = false, 0);
        k = ok ? sg_con_unit(w, k, c) : sg_con_unit(w, k, 0xFFFD);
        *held_n = 0;
    }
    while (at < n) {
        if (k + 2 > sizeof w / sizeof w[0]) { sg_con_put(h, w, k); k = 0; }
        int width = sg_con_width(p[at]);
        if (width <= 1) { k = sg_con_unit(w, k, width ? p[at] : 0xFFFD); at++; continue; }
        size_t have = 1;
        while ((int)have < width && at + have < n && (p[at + have] & 0xC0) == 0x80) have++;
        if ((int)have < width) {
            if (at + have == n) { memcpy(held, p + at, have); *held_n = (int)have; break; }
            k = sg_con_unit(w, k, 0xFFFD);
            at += have;
            continue;
        }
        uint32_t c = sg_con_char(p + at, width, &ok);
        k = sg_con_unit(w, k, ok ? c : 0xFFFD);
        at += (size_t)width;
    }
    if (k > 0) sg_con_put(h, w, k);
}
static size_t sg_win_fwrite(const void* p, size_t size, size_t count, FILE* f) {
    int i = sg_con_index(f);
    if (!sg_con_is(i)) return (fwrite)(p, size, count, f);
    _lock_file(f);
    (fflush)(f);
    sg_con_write(i, (const uint8_t*)p, size * count);
    _unlock_file(f);
    return count;
}
static int sg_win_vfprintf(FILE* f, const char* format, va_list args) {
    int i = sg_con_index(f);
    if (!sg_con_is(i)) return (vfprintf)(f, format, args);
    char local[512];
    va_list again;
    va_copy(again, args);
    int n = (vsnprintf)(local, sizeof local, format, args);
    if (n < 0) { va_end(again); return n; }
    char* text = local;
    if ((size_t)n >= sizeof local) {
        text = (malloc)((size_t)n + 1);
        if (!text) abort();
        (vsnprintf)(text, (size_t)n + 1, format, again);
    }
    va_end(again);
    _lock_file(f);
    (fflush)(f);
    sg_con_write(i, (const uint8_t*)text, (size_t)n);
    _unlock_file(f);
    if (text != local) (free)(text);
    return n;
}
static int sg_win_fprintf(FILE* f, const char* format, ...) {
    va_list args;
    va_start(args, format);
    int n = sg_win_vfprintf(f, format, args);
    va_end(args);
    return n;
}
static int sg_win_printf(const char* format, ...) {
    va_list args;
    va_start(args, format);
    int n = sg_win_vfprintf(stdout, format, args);
    va_end(args);
    return n;
}
static int sg_win_fputs(const char* text, FILE* f) { sg_win_fwrite(text, 1, strlen(text), f); return 0; }
static int sg_win_fputc(int c, FILE* f) { char b = (char)c; sg_win_fwrite(&b, 1, 1, f); return c; }
static int sg_win_puts(const char* text) {
    _lock_file(stdout);
    sg_win_fputs(text, stdout);
    int c = sg_win_fputc('\n', stdout);
    _unlock_file(stdout);
    return c;
}
#define fwrite(p, size, count, f) sg_win_fwrite(p, size, count, f)
#define vfprintf(f, format, args) sg_win_vfprintf(f, format, args)
#define fprintf(f, ...) sg_win_fprintf(f, __VA_ARGS__)
#define printf(...) sg_win_printf(__VA_ARGS__)
#define fputs(text, f) sg_win_fputs(text, f)
#define fputc(c, f) sg_win_fputc(c, f)
#define puts(text) sg_win_puts(text)

/* Text of UTF-16 from Windows as UTF-8, into a block C's `malloc` gives, which the count of
   blocks does not see (`sg_owned_from_wide` gives one it does): a half of a pair of UTF-16 that
   stands alone becomes the three bytes it would have (WTF-8), which are not UTF-8, so that it is
   the error a name that is not UTF-8 is elsewhere, at the same place. */
static char* sg_from_wide(const wchar_t* w, int64_t n, int64_t* len) {
    char* out = (malloc)((size_t)n * 3 + 1);
    if (!out) abort();
    int64_t k = 0;
    for (int64_t i = 0; i < n; i++) {
        uint32_t c = (uint16_t)w[i];
        if (c >= 0xD800 && c < 0xDC00 && i + 1 < n && (uint16_t)w[i + 1] >= 0xDC00 && (uint16_t)w[i + 1] < 0xE000) {
            c = 0x10000 + ((c - 0xD800) << 10) + ((uint16_t)w[++i] - 0xDC00);
        }
        if (c < 0x80) out[k++] = (char)c;
        else if (c < 0x800) { out[k++] = (char)(0xC0 | (c >> 6)); out[k++] = (char)(0x80 | (c & 0x3F)); }
        else if (c < 0x10000) { out[k++] = (char)(0xE0 | (c >> 12)); out[k++] = (char)(0x80 | ((c >> 6) & 0x3F)); out[k++] = (char)(0x80 | (c & 0x3F)); }
        else { out[k++] = (char)(0xF0 | (c >> 18)); out[k++] = (char)(0x80 | ((c >> 12) & 0x3F)); out[k++] = (char)(0x80 | ((c >> 6) & 0x3F)); out[k++] = (char)(0x80 | (c & 0x3F)); }
    }
    out[k] = 0;
    *len = k;
    return out;
}

/* The words of a command line of Windows, by the rules of C's library since 2008, as Rust reads
   them: the program's name up to a space or a tab outside quotes, its quotes dropped; then words
   apart where a space or a tab is outside quotes; `2n` backslashes and a quote are `n` and the
   quote opens or closes, `2n+1` and a quote are `n` and the quote itself; other backslashes are
   themselves; `""` inside quotes is a quote. Written here, not taken from `CommandLineToArgvW`,
   whose library brings `user32` along, and a console program that has `user32` is not told of
   the user logging off or of the system shutting down. `out` holds each word ended by a zero;
   `*n` counts them. */
static wchar_t* sg_split_command_line(const wchar_t* line, wchar_t*** words, int* n) {
    size_t len = wcslen(line);
    /* An empty line names no program: its name is then the path of its file. */
    size_t room = len == 0 ? 32768 : len + 2;
    wchar_t* out = (malloc)(room * sizeof(wchar_t));
    wchar_t** list = (malloc)((len / 2 + 3) * sizeof(wchar_t*));
    if (!out || !list) abort();
    size_t at = 0, k = 0;
    int count = 0;
    if (len == 0) {
        DWORD got = GetModuleFileNameW(NULL, out, (DWORD)room);
        out[got < room ? got : 0] = 0;
        list[count++] = out;
        *words = list;
        *n = count;
        return out;
    }
    bool quoted = false;
    list[count++] = out;
    for (; at < len; at++) {
        wchar_t c = line[at];
        if (c == L'"') { quoted = !quoted; continue; }
        if ((c == L' ' || c == L'\t') && !quoted) break;
        out[k++] = c;
    }
    out[k++] = 0;
    while (at < len && (line[at] == L' ' || line[at] == L'\t')) at++;
    if (at < len) {
        size_t start = k;
        bool any = false;
        quoted = false;
        while (at < len) {
            wchar_t c = line[at++];
            if ((c == L' ' || c == L'\t') && !quoted) {
                out[k++] = 0;
                list[count++] = out + start;
                start = k;
                any = false;
                while (at < len && (line[at] == L' ' || line[at] == L'\t')) at++;
                continue;
            }
            any = true;
            if (c == L'\\') {
                size_t slashes = 1;
                while (at < len && line[at] == L'\\') { slashes++; at++; }
                if (at < len && line[at] == L'"') {
                    for (size_t i = 0; i < slashes / 2; i++) out[k++] = L'\\';
                    if (slashes % 2 == 1) { out[k++] = L'"'; at++; }
                } else {
                    for (size_t i = 0; i < slashes; i++) out[k++] = L'\\';
                }
            } else if (c == L'"' && quoted) {
                if (at < len && line[at] == L'"') { out[k++] = L'"'; at++; }
                else if (at < len) quoted = false;
                else break;
            } else if (c == L'"') {
                quoted = true;
            } else {
                out[k++] = c;
            }
        }
        if (k > start || any || quoted) {
            out[k++] = 0;
            list[count++] = out + start;
        }
    }
    *words = list;
    *n = count;
    return out;
}

/* What a program does first on Windows: its streams in binary mode, so that `\n` is written as
   it is; no window and no report of Windows when it aborts; and the words of its command line
   from Windows' own UTF-16, as UTF-8, whatever the code page. */
/* A stack that overflows (choice 1815): told as what it is. The thread keeps 64 KB in reserve for
   the handler to run on. */
static LONG CALLBACK sg_on_overflow(EXCEPTION_POINTERS* e) {
    if (e->ExceptionRecord->ExceptionCode != EXCEPTION_STACK_OVERFLOW) return EXCEPTION_CONTINUE_SEARCH;
    static const char said[] = "panic: stack overflow: calls are nested deeper than the stack of this thread holds\n"
        "  a recursion that does not end, or one as deep as data nested a million levels; a loop, or a stack of the program's own on the heap, takes no room here\n";
    DWORD written;
    WriteFile(GetStdHandle(STD_ERROR_HANDLE), said, sizeof said - 1, &written, NULL);
    ExitProcess(1);
}
static void sg_guard_thread(void) {
    ULONG room = 64 << 10;
    SetThreadStackGuarantee(&room);
    ULONG_PTR low, high;
    GetCurrentThreadStackLimits(&low, &high);
    sg_stack_mark = (uintptr_t)low + ((uintptr_t)high - (uintptr_t)low) / 8;
}
static void sg_start(int* argc, char*** argv) {
    sg_guard_thread();
    AddVectoredExceptionHandler(1, sg_on_overflow);
    _setmode(0, _O_BINARY);
    _setmode(1, _O_BINARY);
    _setmode(2, _O_BINARY);
    _set_abort_behavior(0, _WRITE_ABORT_MSG | _CALL_REPORTFAULT);
    if (!argc) return;
    int n = 0;
    wchar_t** words = NULL;
    wchar_t* block = sg_split_command_line(GetCommandLineW(), &words, &n);
    char** utf8 = (malloc)(sizeof(char*) * ((size_t)n + 1));
    if (!utf8) abort();
    for (int i = 0; i < n; i++) {
        int64_t len;
        utf8[i] = sg_from_wide(words[i], (int64_t)wcslen(words[i]), &len);
    }
    utf8[n] = NULL;
    (free)(words);
    (free)(block);
    /* The words live as long as the process, as C's own do. */
    *argc = n;
    *argv = utf8;
}
#elif !SG_FREESTANDING
#include <fcntl.h>
#include <unistd.h>
/* What a program does first on Linux and macOS: a standard stream that was closed when it
   started (`program >&-`) is opened on `/dev/null`, as Rust's runtime does, so that the first
   file the program opens does not take its number and get what `print` writes. With no
   `/dev/null` to open, the program stops before it does anything. */
static void sg_start_streams(void) {
    for (int fd = 0; fd < 3; fd++) {
        if (fcntl(fd, F_GETFD) == -1 && errno == EBADF && open("/dev/null", O_RDWR) != fd) abort();
    }
}
/* A stack that overflows (choice 1815): each thread has a small stack of its own for signals
   (`sigaltstack`), and a fault at the guard below its stack is told as what it is, where a plain
   SIGSEGV said nothing, as Rust's runtime tells it. A fault elsewhere (in C, or past `unsafe`) is
   left to the system: the handler gives the signal back its default and returns to fault again. */
#include <pthread.h>
#include <signal.h>
static __thread uintptr_t sg_stack_low;
/* The stack for signals `sg_guard_thread` gave this thread, if it gave one. */
#include <sys/mman.h>
#define SG_ALT_STACK ((size_t)64 << 10)
static __thread void* sg_alt_stack;
/* The lowest address of this thread's stack, and its stack for signals. */
static void sg_guard_thread(void) {
#if defined(__APPLE__)
    pthread_t self = pthread_self();
    size_t size = pthread_get_stacksize_np(self);
    sg_stack_low = (uintptr_t)pthread_get_stackaddr_np(self) - size;
    sg_stack_mark = sg_stack_low + size / 8;
#else
    pthread_attr_t attr;
    if (pthread_getattr_np(pthread_self(), &attr) == 0) {
        void* base;
        size_t size;
        if (pthread_attr_getstack(&attr, &base, &size) == 0) {
            sg_stack_low = (uintptr_t)base;
            sg_stack_mark = sg_stack_low + size / 8;
        }
        pthread_attr_destroy(&attr);
    }
#endif
    /* A thread that has a stack for signals already keeps it: the address sanitizer gives each
       thread one and lets it go itself, and so may a program of C that calls SG. */
    stack_t alt;
    if (sigaltstack(NULL, &alt) == 0 && !(alt.ss_flags & SS_DISABLE) && alt.ss_size >= (16 << 10)) return;
    /* Pages of the system, as Rust's runtime takes them, not a block of `malloc`: the stack of the
       first thread lives as long as the process, and a finder of leaks would report a block. */
    alt.ss_size = SG_ALT_STACK;
    alt.ss_sp = mmap(NULL, alt.ss_size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    alt.ss_flags = 0;
    if (alt.ss_sp == MAP_FAILED) return;
    if (sigaltstack(&alt, NULL) == 0) sg_alt_stack = alt.ss_sp;
    else munmap(alt.ss_sp, alt.ss_size);
}
/* The end of a thread: the stack for signals it was given here is let go. */
static void sg_unguard_thread(void) {
    if (!sg_alt_stack) return;
    stack_t off = { .ss_flags = SS_DISABLE };
    if (sigaltstack(&off, NULL) == 0) munmap(sg_alt_stack, SG_ALT_STACK);
    sg_alt_stack = NULL;
}
static void sg_on_fault(int sig, siginfo_t* info, void* context) {
    (void)context;
    uintptr_t at = (uintptr_t)info->si_addr, low = sg_stack_low;
    /* The guard below the stack, and a frame that a probe found past it. */
    if (low != 0 && at < low + ((uintptr_t)64 << 10) && at + ((uintptr_t)1 << 20) >= low) {
        static const char said[] = "panic: stack overflow: calls are nested deeper than the stack of this thread holds\n"
            "  a recursion that does not end, or one as deep as data nested a million levels; a loop, or a stack of the program's own on the heap, takes no room here\n";
        ssize_t written = write(2, said, sizeof said - 1);
        (void)written;
        _exit(1);
    }
    signal(sig, SIG_DFL);
}
static void sg_start(int* argc, char*** argv) {
    (void)argc;
    (void)argv;
    sg_start_streams();
    sg_guard_thread();
    struct sigaction a;
    memset(&a, 0, sizeof a);
    a.sa_sigaction = sg_on_fault;
    a.sa_flags = SA_SIGINFO | SA_ONSTACK;
    sigemptyset(&a.sa_mask);
    sigaction(SIGSEGV, &a, NULL);
    sigaction(SIGBUS, &a, NULL);
}
#else
#define sg_start(argc, argv) ((void)0)
#endif
#if !SG_FREESTANDING
/* The program's `main` runs on a thread whose stack is 1 GB less 1 MB (choices 1821, 2401), as the
   interpreter runs it: the system takes a page of it when it is first touched, so a stack that is
   not used costs nothing. Where the system gives no such thread, `main` runs where it is. Not a
   whole 1 GB: macOS puts the first such stack at 0x7000000000, so its top was 0x7040000000, an odd
   multiple of 1 GB, and on Apple's M3 two arrays on either side of such an address are read and
   written up to seven times slower; 1 MB less keeps that address out of the stack. */
#ifndef SG_MAIN_STACK
#define SG_MAIN_STACK (((size_t)1 << 30) - ((size_t)1 << 20))
#endif
typedef int (*sg_main_fn)(int, char**);
typedef struct { sg_main_fn f; int argc; char** argv; int code; } sg_main_call;
/* The end of the thread `main` ran on: what a task lets go of when it ends (`sg_main_thread_end`). */
static void sg_main_thread_end(void);
#if defined(_WIN32)
#include <process.h>
static unsigned __stdcall sg_main_thread(void* given) {
    sg_main_call* c = (sg_main_call*)given;
    c->code = c->f(c->argc, c->argv);
    sg_main_thread_end();
    return 0;
}
__attribute__((unused)) static int sg_main_on_stack(sg_main_fn f, int argc, char** argv) {
    sg_main_call c = { f, argc, argv, 0 };
    uintptr_t h = _beginthreadex(NULL, (unsigned)SG_MAIN_STACK, sg_main_thread, &c, STACK_SIZE_PARAM_IS_A_RESERVATION, NULL);
    if (!h) return f(argc, argv);
    WaitForSingleObject((HANDLE)h, INFINITE);
    CloseHandle((HANDLE)h);
    return c.code;
}
#else
static void* sg_main_thread(void* given) {
    sg_main_call* c = (sg_main_call*)given;
    c->code = c->f(c->argc, c->argv);
    sg_main_thread_end();
    return NULL;
}
__attribute__((unused)) static int sg_main_on_stack(sg_main_fn f, int argc, char** argv) {
    sg_main_call c = { f, argc, argv, 0 };
    pthread_attr_t attr;
    pthread_t thread;
    if (pthread_attr_init(&attr) != 0) return f(argc, argv);
    int code = pthread_attr_setstacksize(&attr, SG_MAIN_STACK);
    if (code == 0) code = pthread_create(&thread, &attr, sg_main_thread, &c);
    pthread_attr_destroy(&attr);
    if (code != 0) return f(argc, argv);
    pthread_join(thread, NULL);
    return c.code;
}
#endif
#endif

/* The output, as `print` and `Stdout` write it (choice 1545): a block of 64 KB of the program's
   own, given to C's `stdout` when it is full, when the program ends (`atexit`, set when the
   first bytes come), and before anything else writes where the output goes: `printError` and
   the standard error, a panic, another program started, a read of a terminal, a call of C (its
   `printf` writes into C's `stdout` straight). The output of a terminal is given on at the end of
   each call, as C's line by line. One lock of the program's own (choice 1546), taken for each
   call, so that a line of one thread is never cut by another's, a thread of C that calls SG
   back among them: on macOS `os_unfair_lock`, on Windows a slim reader/writer lock, elsewhere
   pthread's, each one atomic operation when nobody else holds it. A panic takes the lock and
   keeps it to the end (`sg_out_end`), as it keeps C's streams. Where the block goes out with no
   `Result` to tell an error to, the error ends the program as the interpreter's (`sg_out_failed`,
   choice 1547). Without an operating system nothing is written to the output (the checker
   refuses `print`). */
#if SG_FREESTANDING
#define sg_out_flush() ((void)0)
#define sg_out_give() ((void)0)
#else
#if !defined(_WIN32)
#include <signal.h>
#include <unistd.h>
#endif
#if defined(__APPLE__)
#include <os/lock.h>
static os_unfair_lock sg_out_mx = OS_UNFAIR_LOCK_INIT;
static inline void sg_out_lock(void) { os_unfair_lock_lock(&sg_out_mx); }
static inline void sg_out_unlock(void) { os_unfair_lock_unlock(&sg_out_mx); }
#elif defined(_WIN32)
static SRWLOCK sg_out_mx = SRWLOCK_INIT;
static inline void sg_out_lock(void) { AcquireSRWLockExclusive(&sg_out_mx); }
static inline void sg_out_unlock(void) { ReleaseSRWLockExclusive(&sg_out_mx); }
#else
#include <pthread.h>
static pthread_mutex_t sg_out_mx = PTHREAD_MUTEX_INITIALIZER;
static inline void sg_out_lock(void) { pthread_mutex_lock(&sg_out_mx); }
static inline void sg_out_unlock(void) { pthread_mutex_unlock(&sg_out_mx); }
#endif
#define SG_OUT_ROOM 65536
static char sg_out_block[SG_OUT_ROOM];
/* What the block holds; read without the lock (`sg_out_give`) only to learn whether it is 0. */
static int64_t sg_out_n;
/* 0 not asked yet, 1 the output is a terminal, 2 it is not. */
static int sg_out_shown;
static bool sg_out_hooked;
/* Set by a panic, which holds the lock to the end: the block is given and is not used again. */
static bool sg_out_ended;
/* What the program reads of `errno` (and of Windows' last error, `C.lastError()`) is what its
   own calls of C left: writing the output, and asking whether it is a terminal, keep both. */
#if defined(_WIN32)
typedef struct { int e; DWORD w; } sg_out_errors;
static inline sg_out_errors sg_out_keep(void) { return (sg_out_errors){ errno, GetLastError() }; }
static inline void sg_out_back(sg_out_errors kept) { errno = kept.e; SetLastError(kept.w); }
#else
typedef struct { int e; } sg_out_errors;
static inline sg_out_errors sg_out_keep(void) { return (sg_out_errors){ errno }; }
static inline void sg_out_back(sg_out_errors kept) { errno = kept.e; }
#endif
/* The error of C's `stdout` that just failed. An output that was never open (`>&-`) takes what
   is written and drops it, as the interpreter's, which is Rust's (choice 1547). A pipe whose
   reader is gone is `EPIPE` on Windows too, whichever of its two errors the system gave. */
static int sg_out_error(void) {
    int code = errno ? errno : EIO;
#if defined(_WIN32)
    DWORD system = GetLastError();
    if (system == ERROR_NO_DATA || system == ERROR_BROKEN_PIPE) code = EPIPE;
#endif
    if (code == EBADF) {
        clearerr(stdout);
        return 0;
    }
    return code;
}
/* Bytes into C's `stdout`: 0, or the error of the system. */
static int sg_out_write(const void* bytes, int64_t n) {
    sg_out_errors kept = sg_out_keep();
    errno = 0;
    int code = fwrite(bytes, 1, (size_t)n, stdout) == (size_t)n ? 0 : sg_out_error();
    sg_out_back(kept);
    return code;
}
/* What the block holds went nowhere, and no `Result` is there to tell it to (choice 1547): the
   program ends as the interpreter's does, under the lock, which it keeps as a panic does. A pipe
   whose reader is gone ends it silently, by `SIGPIPE` where there is one, set back to its default
   first as the interpreter sets it (choice 1330), and with 0 where there is not; any other error
   with its message and 1. At the end of the program (`at_exit`) C's `exit` is not called again. */
__attribute__((cold, noinline)) static _Noreturn void sg_out_failed(int code, bool at_exit) {
    __atomic_store_n(&sg_out_ended, true, __ATOMIC_RELEASE);
    int status = 0;
    if (code == EPIPE) {
#if !defined(_WIN32)
        signal(SIGPIPE, SIG_DFL);
        raise(SIGPIPE);
#endif
    } else {
        fprintf(stderr, "error: cannot write output: %s (os error %d)\n", strerror(code), code);
        fflush(stderr);
        status = 1;
    }
#if SG_LIBRARY
    (void)at_exit;
    (void)status;
    abort();
#else
    if (at_exit) _exit(status);
    exit(status);
#endif
}
/* The block into C's `stdout`, under the lock. */
static int sg_out_drain(void) {
    int64_t n = sg_out_n;
    if (!n) return 0;
    __atomic_store_n(&sg_out_n, 0, __ATOMIC_RELAXED);
    return sg_out_write(sg_out_block, n);
}
/* C's `stdout` given on, under the lock: 0, or the error of the system. */
static int sg_out_push(void) {
    sg_out_errors kept = sg_out_keep();
    errno = 0;
    int code = fflush(stdout) == 0 ? 0 : sg_out_error();
    sg_out_back(kept);
    return code;
}
/* The end of the program: what the block holds, and what C's `stdout` keeps of it, go out, and
   an error ends it as one of `print` does. */
static void sg_out_at_exit(void) {
    if (__atomic_load_n(&sg_out_ended, __ATOMIC_ACQUIRE)) return;
    sg_out_lock();
    int code = sg_out_drain();
    if (!code) code = sg_out_push();
    if (__builtin_expect(code != 0, 0)) sg_out_failed(code, true);
    sg_out_unlock();
}
/* Taken before a call writes; the first time the block is given at the end, and whether the
   output is a terminal is asked. */
static inline void sg_out_begin(void) {
    sg_out_lock();
    if (__builtin_expect(!sg_out_hooked, 0)) {
        sg_out_errors kept = sg_out_keep();
        sg_out_hooked = true;
        atexit(sg_out_at_exit);
#if defined(_WIN32)
        sg_out_shown = sg_con_is(1) ? 1 : 2;
#else
        sg_out_shown = isatty(1) ? 1 : 2;
#endif
        sg_out_back(kept);
    }
}
/* The first error of the call that holds the lock, kept by `sg_out_put` and read at its end. */
static int sg_out_err;
/* After a call wrote: a terminal is given the call's bytes at once. 0, or the call's error. */
static inline int sg_out_done(void) {
    int code = sg_out_err;
    sg_out_err = 0;
    if (sg_out_shown == 1) {
        int drained = sg_out_drain();
        if (!code) code = drained;
    }
    sg_out_unlock();
    return code;
}
/* After `print` wrote: as `sg_out_done`, and an error ends the program (choice 1547). */
static inline void sg_out_said(void) {
    int code = sg_out_err;
    if (!code && sg_out_shown == 1) code = sg_out_drain();
    if (__builtin_expect(code != 0, 0)) sg_out_failed(code, false);
    sg_out_unlock();
}
/* Bytes into the block, under the lock; those that do not fit are written after it straight.
   An error is kept for the end of the call (`sg_out_err`). */
static void sg_out_put(const void* bytes, int64_t count) {
    if (count <= 0) return;
    if (count > SG_OUT_ROOM - sg_out_n) {
        int code = sg_out_drain();
        if (count >= SG_OUT_ROOM) {
            int wrote = sg_out_write(bytes, count);
            if (!code) code = wrote;
        } else {
            memcpy(sg_out_block, bytes, (size_t)count);
            __atomic_store_n(&sg_out_n, count, __ATOMIC_RELAXED);
        }
        if (code && !sg_out_err) sg_out_err = code;
        return;
    }
    memcpy(sg_out_block + sg_out_n, bytes, (size_t)count);
    __atomic_store_n(&sg_out_n, sg_out_n + count, __ATOMIC_RELAXED);
}
static inline void sg_out_byte(char c) { sg_out_put(&c, 1); }
static inline void sg_out_str(const char* text) { sg_out_put(text, (int64_t)strlen(text)); }
/* A number in at least `least` digits (1 to 20), zeros before it, the sign before them: what
   `%.*lld` writes, `{n:D4}` (choice 1673). */
static void sg_out_digits(unsigned long long left, bool negative, int least) {
    int count = 1;
    for (unsigned long long rest = left; rest >= 10; rest /= 10) count++;
    if (count < least) count = least;
    char digits[24];
    char* at = digits + sizeof digits;
    for (int i = 0; i < count; i++) { *--at = (char)('0' + left % 10); left /= 10; }
    if (negative) *--at = '-';
    sg_out_put(at, digits + sizeof digits - at);
}
static inline void sg_out_int(long long value, int least) {
    sg_out_digits(value < 0 ? 0ULL - (unsigned long long)value : (unsigned long long)value, value < 0, least);
}
static inline void sg_out_uint(unsigned long long value, int least) { sg_out_digits(value, false, least); }
/* The same, never put in the place of a call: what a function with very many pieces of `print`
   calls (choice 2595), since the C compiler takes a time that grows faster than the function
   when each piece of each line is put in place. A program without one carries none. */
__attribute__((noinline, unused)) static void sg_out_begin_far(void) { sg_out_begin(); }
__attribute__((noinline, unused)) static void sg_out_said_far(void) { sg_out_said(); }
__attribute__((noinline, unused)) static void sg_out_put_far(const void* bytes, int64_t count) { sg_out_put(bytes, count); }
__attribute__((noinline, unused)) static void sg_out_str_far(const char* text) { sg_out_str(text); }
__attribute__((noinline, unused)) static void sg_out_int_far(long long value, int least) { sg_out_int(value, least); }
__attribute__((noinline, unused)) static void sg_out_uint_far(unsigned long long value, int least) { sg_out_uint(value, least); }
/* Whole calls of their own: bytes (`Stdout.write`), and what the block holds given on with C's
   own (the old `fflush(stdout)`): `sg_out_flushed` gives its error to `Stdout.flush`, whose
   `Result` tells it; `sg_out_flush`, before the standard error, another program or a read of a
   terminal, ends the program on one as `print` does (choice 1547). */
static int sg_out_bytes(const void* bytes, int64_t count) {
    sg_out_begin();
    sg_out_put(bytes, count);
    return sg_out_done();
}
static int sg_out_flushed(void) {
    if (__atomic_load_n(&sg_out_ended, __ATOMIC_ACQUIRE)) {
        (void)fflush(stdout);
        return 0;
    }
    sg_out_lock();
    int code = sg_out_drain();
    int pushed = sg_out_push();
    sg_out_unlock();
    return code ? code : pushed;
}
static void sg_out_flush(void) {
    if (__atomic_load_n(&sg_out_ended, __ATOMIC_ACQUIRE)) {
        (void)fflush(stdout);
        return;
    }
    sg_out_lock();
    int code = sg_out_drain();
    if (!code) code = sg_out_push();
    if (__builtin_expect(code != 0, 0)) sg_out_failed(code, false);
    sg_out_unlock();
}
/* `main` ended with an error (choice 1603). What was printed goes out first, with `SIGPIPE` left
   out, so that the error is told whatever became of the output (`sg_main_failing`); an error of
   the output other than a pipe whose reader is gone is told after it (`sg_main_failed`), and the
   output is not written again at the end. */
static int sg_main_failing(void) {
#if !defined(_WIN32)
    signal(SIGPIPE, SIG_IGN);
#endif
    return sg_out_flushed();
}
static void sg_main_failed(int code) {
    __atomic_store_n(&sg_out_ended, true, __ATOMIC_RELEASE);
    if (code && code != EPIPE) {
        fprintf(stderr, "error: cannot write output: %s (os error %d)\n", strerror(code), code);
        fflush(stderr);
    }
}
/* Before C is called, and when C's call of SG returns: what the block holds goes into C's
   `stdout` first, so that it comes before what C writes there; an error ends the program. */
static inline void sg_out_give(void) {
    if (__builtin_expect(__atomic_load_n(&sg_out_n, __ATOMIC_RELAXED) != 0, 0)) {
        sg_out_lock();
        int code = sg_out_drain();
        if (__builtin_expect(code != 0, 0)) sg_out_failed(code, false);
        sg_out_unlock();
    }
}
/* A panic: the lock is taken and kept, the block given. A pipe whose reader is gone does not end
   the program by `SIGPIPE` before the panic is told (choice 1602): it is left out from here on,
   as the interpreter has it, and the panic ends the program with 1. */
static void sg_out_end(void) {
    if (__atomic_load_n(&sg_out_ended, __ATOMIC_ACQUIRE)) return;
#if !defined(_WIN32)
    signal(SIGPIPE, SIG_IGN);
#endif
    sg_out_lock();
    (void)sg_out_drain();
    __atomic_store_n(&sg_out_ended, true, __ATOMIC_RELEASE);
}
#endif

/* A debug build counts the blocks it takes for values and gives back, on every system, and a
   program or a test that ends with some still taken is reported (`sg_blocks_left`). Raw memory
   (`Memory.allocate`, `Memory.free`) is not counted, since C's blocks go back that way too and
   the other way round: it calls C's functions through `sg_libc_free` and the others. Nor are the
   blocks the runtime keeps while a thread or the process lives (`SG_KEPT`), nor those of the C
   files of the program, before which the names are C's again. */
#ifndef SG_COUNT
#define SG_COUNT 0
#endif
/* C's own functions, for raw memory: in parentheses no macro of the count replaces them; without
   an operating system they are the program's allocator. */
#if SG_FREESTANDING
#define sg_libc_calloc(count, size) calloc(count, size)
#define sg_libc_aligned_alloc(align, size) aligned_alloc(align, size)
#define sg_libc_free(p) free(p)
#define sg_libc_realloc(p, size) realloc(p, size)
#elif defined(_WIN32)
/* Windows' C has no `aligned_alloc`: `_aligned_malloc`, whose block only `_aligned_free` gives
   back. */
#define sg_libc_calloc(count, size) (calloc)(count, size)
#define sg_libc_aligned_alloc(align, size) _aligned_malloc(size, align)
#define sg_libc_free(p) (free)(p)
#define sg_libc_realloc(p, size) (realloc)(p, size)
#else
#define sg_libc_calloc(count, size) (calloc)(count, size)
#define sg_libc_aligned_alloc(align, size) (aligned_alloc)(align, size)
#define sg_libc_free(p) (free)(p)
#define sg_libc_realloc(p, size) (realloc)(p, size)
#endif
#if SG_COUNT
static int64_t sg_blocks;
static inline void* sg_counted(void* p) {
    if (p) __atomic_fetch_add(&sg_blocks, 1, __ATOMIC_RELAXED);
    return p;
}
static inline void* sg_counted_realloc(void* old, size_t size) {
    void* p = (realloc)(old, size);
    if (p && !old) __atomic_fetch_add(&sg_blocks, 1, __ATOMIC_RELAXED);
    return p;
}
static inline void sg_counted_free(void* p) {
    if (p) __atomic_fetch_sub(&sg_blocks, 1, __ATOMIC_RELAXED);
    (free)(p);
}
#define malloc(size) sg_counted((malloc)(size))
#define calloc(count, size) sg_counted((calloc)(count, size))
#define aligned_alloc(align, size) sg_counted((aligned_alloc)(align, size))
#define realloc(old, size) sg_counted_realloc(old, size)
#define free(p) sg_counted_free(p)
/* The blocks the runtime keeps for as long as a thread or the process lives, or until its clock
   lets them go, which are no value's: each part of the runtime says when it takes one and when
   it gives one back (`SG_KEPT`). */
static int64_t sg_kept;
#define SG_KEPT(n) ((void)__atomic_fetch_add(&sg_kept, (n), __ATOMIC_RELAXED))
static inline int64_t sg_blocks_now(void) { return __atomic_load_n(&sg_blocks, __ATOMIC_RELAXED) - __atomic_load_n(&sg_kept, __ATOMIC_RELAXED); }
/* The blocks still taken when the program, a test or a library ends, against those taken
   before it began. True if there were any. */
static bool sg_blocks_left(const char* ended, int64_t before) {
    int64_t left = sg_blocks_now() - before;
    if (left == 0) return false;
    sg_out_flush();
    if (left > 0) fprintf(stderr, "leak: %s ended with %lld %s of memory never given back\n", ended, (long long)left, left == 1 ? "block" : "blocks");
    else fprintf(stderr, "leak: %s gave back %lld %s of memory more than it took\n", ended, (long long)-left, left == -1 ? "block" : "blocks");
    fputs("  note: safe SG gives back every block it takes, so this is a mistake in sg\n", stderr);
    return true;
}
#else
#define SG_KEPT(n) ((void)0)
#endif
#if defined(_WIN32) && !SG_FREESTANDING
/* Text of UTF-8 as UTF-16 ended by a zero, in a block of `malloc`, and the units it has.
   `MultiByteToWideChar` counts in `int`: a text longer than a gigabyte goes in pieces, each
   cut where a character starts (choice 1336). */
static wchar_t* sg_wide_of(const uint8_t* ptr, int64_t len, int64_t* count) {
    const int64_t piece = (int64_t)1 << 30;
    int64_t n = 0;
    for (int64_t at = 0, k; at < len; at += k) {
        k = len - at > piece ? piece : len - at;
        while (at + k < len && (ptr[at + k] & 0xC0) == 0x80) k--;
        n += MultiByteToWideChar(CP_UTF8, 0, (const char*)ptr + at, (int)k, NULL, 0);
    }
    wchar_t* w = malloc(((size_t)n + 1) * sizeof(wchar_t));
    if (!w) abort();
    int64_t made = 0;
    for (int64_t at = 0, k; at < len; at += k) {
        k = len - at > piece ? piece : len - at;
        while (at + k < len && (ptr[at + k] & 0xC0) == 0x80) k--;
        made += MultiByteToWideChar(CP_UTF8, 0, (const char*)ptr + at, (int)k, w + made, (int)(n - made > 0x7FFFFFFF ? 0x7FFFFFFF : n - made));
    }
    w[made] = 0;
    *count = made;
    return w;
}
/* A name as Windows takes it, in UTF-16 ended by a zero, in a block of `malloc`, and the units it
   has: the bytes the name stands for (`sg_name_unescape`) read as WTF-8, so a half of a pair that
   came alone goes back alone. A byte that is no part of WTF-8, which only a text not made from a
   name of the system can give, is U+FFFD (choice 1959). */
static inline int sg_utf8_step(const uint8_t* p, int64_t n, int64_t at, uint32_t* out, bool halves);
static int64_t sg_name_unescape(const uint8_t* p, int64_t n, uint8_t* out);
static wchar_t* sg_name_wide(const uint8_t* ptr, int64_t len, int64_t* count) {
    uint8_t* b = malloc((size_t)len + 1);
    if (!b) abort();
    int64_t m = sg_name_unescape(ptr, len, b);
    wchar_t* w = malloc(((size_t)m + 1) * sizeof(wchar_t));
    if (!w) abort();
    int64_t k = 0;
    for (int64_t at = 0; at < m;) {
        uint32_t c;
        int step = sg_utf8_step(b, m, at, &c, true);
        if (step == 0) { w[k++] = 0xFFFD; at++; continue; }
        if (c >= 0x10000) {
            c -= 0x10000;
            w[k++] = (wchar_t)(0xD800 + (c >> 10));
            w[k++] = (wchar_t)(0xDC00 + (c & 0x3FF));
        } else {
            w[k++] = (wchar_t)c;
        }
        at += step;
    }
    w[k] = 0;
    free(b);
    *count = k;
    return w;
}
#endif

/* A panic ends the process. A library (`sg build --library` or `--shared`) aborts: other
   threads of the program that loaded it may be running, and C's `exit` would run that
   program's `atexit` functions under them. Without an operating system the panic goes to the
   program's `onPanic` (see `FREESTANDING_PRELUDE`). */
#ifndef SG_LIBRARY
#define SG_LIBRARY 0
#endif
/* A program with a `TaskGroup` ends only the task of the group a panic is under (`sg_panic_end`,
   choices 2619, 2621 to 2634). */
#ifndef SG_UNWIND
#define SG_UNWIND 0
#endif
#if SG_FREESTANDING
#elif SG_UNWIND
static _Noreturn void sg_panic_end(void);
#define SG_PANIC_END() sg_panic_end()
#elif SG_LIBRARY
#define SG_PANIC_END() abort()
#else
#define SG_PANIC_END() exit(1)
#endif
/* An `export` function: seen from outside a shared library, whose other names are hidden. Without
   an operating system there is no DLL to export from. */
#if defined(_WIN32) && !SG_FREESTANDING
#define SG_EXPORT __declspec(dllexport)
#else
#define SG_EXPORT __attribute__((visibility("default")))
#endif
/* On Windows the C names the libraries of the system the runtime calls, so that a function of C
   an `extern` block declares without a library is found in them as in C's own, and a static
   library built from SG brings them to the program that links it. A library nothing is taken
   from is not loaded. C's `printf`, `snprintf`, `sscanf` and their kin are functions in a header
   of Microsoft's C library, not in the library itself: `legacy_stdio_definitions` has them for
   an `extern` block that declares one. Without an operating system, none of them. */
#if defined(_WIN32) && !SG_FREESTANDING
#pragma comment(lib, "legacy_stdio_definitions")
#pragma comment(lib, "kernel32")
#pragma comment(lib, "advapi32")
#pragma comment(lib, "ws2_32")
#pragma comment(lib, "bcrypt")
#pragma comment(lib, "ntdll")
#endif

/* `C.lastError()` and `C.setLastError(n)`: the system's last error, `GetLastError` on Windows and
   `errno` on Linux and macOS. */
#if defined(_WIN32)
#define SG_LAST_ERROR() ((int32_t)GetLastError())
#define SG_SET_LAST_ERROR(n) SetLastError((DWORD)(n))
#else
#define SG_LAST_ERROR() ((int32_t)errno)
#define SG_SET_LAST_ERROR(n) ((void)(errno = (int)(n)))
#endif

/* The error of a call of the system that failed. A call that failed and left `errno` at 0
   would otherwise read as success to the code that asked, with what it was to fill unset. */
static inline int sg_os_error(void) { return errno ? errno : EIO; }
/* The most bytes one call of the system is asked to read or to write. macOS refuses a count
   above INT_MAX (EINVAL) where Linux moves what it can (at most this many), so a buffer of
   2 GiB or more is given in parts: every caller goes on after a call that moved fewer bytes. */
#define SG_CALL_MOST ((int64_t)0x7ffff000)
static inline size_t sg_call_most(int64_t n) { return (size_t)(n > SG_CALL_MOST ? SG_CALL_MOST : n); }

/* `align(N)` on a type: Microsoft's compiler writes it in front, the others as an attribute. */
#ifndef SG_ALIGNED
#ifdef _MSC_VER
#define SG_ALIGNED(n) __declspec(align(n))
#else
#define SG_ALIGNED(n) __attribute__((aligned(n)))
#endif
#endif
/* Room for a value of a type aligned beyond what `malloc` gives (16 bytes on the machines the
   language runs on): C11's `aligned_alloc`, whose size is a multiple of the alignment and whose
   block `free` gives back. On Windows `_aligned_malloc`, whose block only `_aligned_free` gives
   back (`sg_aligned_free`). */
#if defined(_WIN32) && !SG_FREESTANDING
static inline void* sg_alloc(size_t size, size_t align) {
    if (align <= 16) return malloc(size);
#if SG_COUNT
    return sg_counted(_aligned_malloc(size, align));
#else
    return _aligned_malloc(size, align);
#endif
}
static inline void sg_aligned_free(void* p) {
#if SG_COUNT
    if (p) __atomic_fetch_sub(&sg_blocks, 1, __ATOMIC_RELAXED);
#endif
    _aligned_free(p);
}
/* Raw memory aligned beyond 16 bytes, given back as `Memory.allocate` made it, not counted. */
static inline void sg_raw_aligned_free(void* p) { _aligned_free(p); }
#else
static inline void* sg_alloc(size_t size, size_t align) {
    if (align <= 16) return malloc(size);
    return aligned_alloc(align, (size + align - 1) & ~(align - 1));
}
static inline void sg_aligned_free(void* p) { free(p); }
/* Raw memory aligned beyond 16 bytes, given back as `Memory.allocate` made it, not counted. */
static inline void sg_raw_aligned_free(void* p) { sg_libc_free(p); }
#endif
/* A block of `sg_alloc`, `sg_grow` or `sg_reserve` given back, by the alignment of what it holds:
   on Windows a block aligned beyond 16 bytes goes back only through `_aligned_free`. The test is
   one the C compiler makes. */
#define sg_free_as(p, T) (_Alignof(T) > 16 ? sg_aligned_free(p) : free(p))

/* The generated code puts every operation in parentheses. */
#if defined(__clang__)
#pragma clang diagnostic ignored "-Wparentheses-equality"
#pragma clang diagnostic ignored "-Wgnu-statement-expression"
#endif

/* The bytes of a const array of `byte` are written as one text, which fills the array to its
   last byte, with no zero after it, and may be as long as the file of `embed`. */
#if defined(__clang__)
#pragma clang diagnostic ignored "-Wunknown-warning-option"
#pragma clang diagnostic ignored "-Wunterminated-string-initialization"
#pragma clang diagnostic ignored "-Woverlength-strings"
#elif defined(__GNUC__)
#pragma GCC diagnostic ignored "-Woverlength-strings"
#if __GNUC__ >= 15
#pragma GCC diagnostic ignored "-Wunterminated-string-initialization"
#endif
#endif

/* A fractional operation is rounded on its own, as the interpreter does it: `a * b + c` is
   never one fused instruction. gcc does not read this line; `sg build` passes
   `-ffp-contract=off` for it. */
#if defined(__clang__)
#pragma STDC FP_CONTRACT OFF
#endif

/* A panic is never the usual path: its code is kept out of the way of the code that runs. */
#define SG_COLD __attribute__((cold, noinline))

/* A temporary of a debug build is left out of what clang writes for a debugger (choice 2575):
   a block that declares one would be a block of its own there, and lldb would stop twice on
   the line of SG whose C holds it. gcc warns of the attribute and makes no such second stop. */
#if defined(__clang__)
#define SG_NODEBUG __attribute__((nodebug))
#else
#define SG_NODEBUG
#endif

/* A function whose frame may be larger than a page (`SG_PROBE_FROM`) is called through a small
   one that first takes the room it needs below itself and touches it a page at a time, from the
   top down. Below a stack the system leaves a page or more that no program may touch: a frame
   made all at once could start beyond it, in the memory of another thread, and write there.
   Touched from the top, the stack ends on that page, as deep recursion does. Rust's stack
   probes do the same; GCC and Clang do it on Linux with `-fstack-clash-protection`, Apple's
   Clang and Windows on their own, but not every Clang on macOS.
   A frame that lies wholly above the mark of the thread (an eighth of its stack above the bottom,
   `sg_stack_mark`) cannot reach the guard, and is not touched (choice 1836): touching every page
   of it at each call took a quarter of the time of a recursion whose function holds a large value.
   A thread that set no mark, and one below its mark, touch as before. */
__attribute__((noinline, unused)) static void sg_touch_stack(size_t bytes) {
    volatile unsigned char* room = (volatile unsigned char*)__builtin_alloca(bytes);
    for (size_t at = bytes; at > 0; at = at > 4096 ? at - 4096 : 0) room[at - 1] = 0;
}
__attribute__((always_inline, unused)) static inline void sg_probe_stack(size_t bytes) {
#if !SG_FREESTANDING
    uintptr_t here = (uintptr_t)__builtin_frame_address(0), mark = sg_stack_mark;
    if (mark != 0 && here > mark && here - mark > bytes) return;
#endif
    sg_touch_stack(bytes);
}

/* Threads, locks and conditions, the one way the runtime reaches them (`SG_SYNC`: a program with
   threads of its own or of the runtime): pthread on Linux and macOS; on Windows a slim
   reader/writer lock taken only one way, its condition variable and `_beginthreadex`. A lock is
   given back by the thread that took it, which a `lock` block, that never waits, makes sure of.
   A condition with a time waits on the monotonic clock (`sg_cnd_init_timed`); on Windows its
   time is counted in milliseconds, rounded up. A thread has 1 GB less 1 MB of stack, as the main
   thread has and for the same reason (`SG_MAIN_STACK`), reserved and taken a page at a time as
   it is used (choices 1821, 2402); 8 MB where the system will not give that much. */
#if SG_SYNC
/* A test that needs a small stack builds with its own `-DSG_THREAD_STACK=...`. */
#ifndef SG_THREAD_STACK
#define SG_THREAD_STACK (((size_t)1 << 30) - ((size_t)1 << 20))
#endif
#define SG_THREAD_STACK_SMALL ((size_t)8 << 20)
#if defined(_WIN32)
#include <process.h>
typedef SRWLOCK sg_mtx;
typedef CONDITION_VARIABLE sg_cnd;
typedef HANDLE sg_thread;
#define SG_MTX_INIT SRWLOCK_INIT
#define SG_CND_INIT CONDITION_VARIABLE_INIT
#define SG_THREAD_MAIN(name, arg) unsigned __stdcall name(void* arg)
#define SG_THREAD_END 0
typedef unsigned (__stdcall* sg_thread_body)(void*);
static inline void sg_mtx_init(sg_mtx* m) { InitializeSRWLock(m); }
static inline void sg_mtx_destroy(sg_mtx* m) { (void)m; }
static inline void sg_mtx_lock(sg_mtx* m) { AcquireSRWLockExclusive(m); }
static inline void sg_mtx_unlock(sg_mtx* m) { ReleaseSRWLockExclusive(m); }
static inline bool sg_mtx_trylock(sg_mtx* m) { return TryAcquireSRWLockExclusive(m) != 0; }
static inline void sg_cnd_init(sg_cnd* c) { InitializeConditionVariable(c); }
static inline void sg_cnd_init_timed(sg_cnd* c) { InitializeConditionVariable(c); }
static inline void sg_cnd_destroy(sg_cnd* c) { (void)c; }
static inline void sg_cnd_wait(sg_cnd* c, sg_mtx* m) { SleepConditionVariableSRW(c, m, INFINITE, 0); }
/* Whether the condition was told (or woke on its own) before `ns` were over. */
static inline bool sg_cnd_wait_ns(sg_cnd* c, sg_mtx* m, int64_t ns) {
    int64_t ms = ns <= 0 ? 0 : (ns + 999999) / 1000000;
    if (ms >= (int64_t)INFINITE) ms = (int64_t)INFINITE - 1;
    return SleepConditionVariableSRW(c, m, (DWORD)ms, 0) || GetLastError() != ERROR_TIMEOUT;
}
static inline void sg_cnd_signal(sg_cnd* c) { WakeConditionVariable(c); }
static inline void sg_cnd_broadcast(sg_cnd* c) { WakeAllConditionVariable(c); }
static inline void sg_yield(void) { SwitchToThread(); }
/* The cores the system has on, in every group of them. */
static inline int sg_cores(void) {
    DWORD n = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    return n > 0 ? (int)n : 1;
}
/* 0, or the error of C's library. A thread nobody joins has its handle closed at once. */
typedef struct { sg_thread_body body; void* arg; } sg_thread_begin;
static unsigned __stdcall sg_thread_guarded(void* given) {
    sg_thread_begin begin = *(sg_thread_begin*)given;
    (free)(given);
    sg_guard_thread();
    return begin.body(begin.arg);
}
static int sg_thread_start(sg_thread* thread, sg_thread_body body, void* arg, bool detached) {
    sg_thread_begin* begin = (malloc)(sizeof(sg_thread_begin));
    if (!begin) return ENOMEM;
    begin->body = body;
    begin->arg = arg;
    errno = 0;
    uintptr_t h = _beginthreadex(NULL, (unsigned)SG_THREAD_STACK, sg_thread_guarded, begin, STACK_SIZE_PARAM_IS_A_RESERVATION, NULL);
    if (!h) h = _beginthreadex(NULL, (unsigned)SG_THREAD_STACK_SMALL, sg_thread_guarded, begin, STACK_SIZE_PARAM_IS_A_RESERVATION, NULL);
    if (!h) {
        (free)(begin);
        return errno ? errno : EAGAIN;
    }
    if (detached) CloseHandle((HANDLE)h);
    else *thread = (HANDLE)h;
    return 0;
}
static inline void sg_thread_join(sg_thread thread) {
    if (WaitForSingleObject(thread, INFINITE) != WAIT_OBJECT_0) abort();
    CloseHandle(thread);
}
/* A thread nobody will join: its handle is let go, and the thread goes on. */
static inline void sg_thread_detach(sg_thread thread) { CloseHandle(thread); }
#else
#include <pthread.h>
#include <sched.h>
#include <time.h>
#include <unistd.h>
typedef pthread_mutex_t sg_mtx;
typedef pthread_cond_t sg_cnd;
typedef pthread_t sg_thread;
#define SG_MTX_INIT PTHREAD_MUTEX_INITIALIZER
#define SG_CND_INIT PTHREAD_COND_INITIALIZER
#define SG_THREAD_MAIN(name, arg) void* name(void* arg)
#define SG_THREAD_END NULL
typedef void* (*sg_thread_body)(void*);
static inline void sg_mtx_init(sg_mtx* m) { if (pthread_mutex_init(m, NULL) != 0) abort(); }
static inline void sg_mtx_destroy(sg_mtx* m) { pthread_mutex_destroy(m); }
static inline void sg_mtx_lock(sg_mtx* m) { pthread_mutex_lock(m); }
static inline void sg_mtx_unlock(sg_mtx* m) { pthread_mutex_unlock(m); }
static inline bool sg_mtx_trylock(sg_mtx* m) { return pthread_mutex_trylock(m) == 0; }
static inline void sg_cnd_init(sg_cnd* c) { pthread_cond_init(c, NULL); }
static inline void sg_cnd_init_timed(sg_cnd* c) {
    pthread_condattr_t attr;
    pthread_condattr_init(&attr);
#if !defined(__APPLE__)
    pthread_condattr_setclock(&attr, CLOCK_MONOTONIC);
#endif
    pthread_cond_init(c, &attr);
    pthread_condattr_destroy(&attr);
}
static inline void sg_cnd_destroy(sg_cnd* c) { pthread_cond_destroy(c); }
static inline void sg_cnd_wait(sg_cnd* c, sg_mtx* m) { pthread_cond_wait(c, m); }
/* Whether the condition was told (or woke on its own) before `ns` were over. */
static inline bool sg_cnd_wait_ns(sg_cnd* c, sg_mtx* m, int64_t ns) {
    struct timespec t;
#if defined(__APPLE__)
    t.tv_sec = (time_t)(ns / 1000000000);
    t.tv_nsec = (long)(ns % 1000000000);
    return pthread_cond_timedwait_relative_np(c, m, &t) != ETIMEDOUT;
#else
    clock_gettime(CLOCK_MONOTONIC, &t);
    int64_t at = (int64_t)t.tv_nsec + ns % 1000000000;
    t.tv_sec += (time_t)(ns / 1000000000 + at / 1000000000);
    t.tv_nsec = (long)(at % 1000000000);
    return pthread_cond_timedwait(c, m, &t) != ETIMEDOUT;
#endif
}
static inline void sg_cnd_signal(sg_cnd* c) { pthread_cond_signal(c); }
static inline void sg_cnd_broadcast(sg_cnd* c) { pthread_cond_broadcast(c); }
static inline void sg_yield(void) { sched_yield(); }
#if defined(__linux__) && !defined(_GNU_SOURCE)
/* glibc and musl have it whether or not the header shows it. */
extern int sched_getaffinity(pid_t pid, size_t size, void* mask);
#endif
/* The cores the program may use: on Linux the ones it may run on (`taskset`, the cpuset of a
   container) and no more than its share of time (the quota of a container, cgroup v2), as
   Rust's `available_parallelism` counts them, so that a pool never has more threads than that. */
static inline int sg_cores(void) {
    long n = sysconf(_SC_NPROCESSORS_ONLN);
    int cores = n > 0 ? (int)n : 1;
#ifdef __linux__
    unsigned long mask[16];
    memset(mask, 0, sizeof mask);
    if (sched_getaffinity(0, sizeof mask, (void*)mask) == 0) {
        int allowed = 0;
        for (size_t i = 0; i < sizeof mask / sizeof mask[0]; i++) allowed += __builtin_popcountl(mask[i]);
        if (allowed > 0 && allowed < cores) cores = allowed;
    }
    FILE* f = fopen("/sys/fs/cgroup/cpu.max", "r");
    if (f) {
        char quota[32];
        long period = 0;
        if (fscanf(f, "%31s %ld", quota, &period) == 2 && strcmp(quota, "max") != 0 && period > 0) {
            long share = (atol(quota) + period - 1) / period;
            if (share >= 1 && share < cores) cores = (int)share;
        }
        fclose(f);
    }
#endif
    return cores;
}
/* A thread starts with the guard of its stack (choice 1815): what it runs and with what. */
typedef struct { sg_thread_body body; void* arg; } sg_thread_begin;
static void* sg_thread_guarded(void* given) {
    sg_thread_begin begin = *(sg_thread_begin*)given;
    (free)(given);
#if !SG_FREESTANDING
    sg_guard_thread();
#endif
    void* out = begin.body(begin.arg);
#if !SG_FREESTANDING
    sg_unguard_thread();
#endif
    return out;
}
/* 0, or the error the system gave. */
static int sg_thread_start(sg_thread* thread, sg_thread_body body, void* arg, bool detached) {
    sg_thread_begin* begin = (malloc)(sizeof(sg_thread_begin));
    if (!begin) return ENOMEM;
    begin->body = body;
    begin->arg = arg;
    pthread_attr_t attr;
    int code = pthread_attr_init(&attr);
    if (code == 0) {
        code = pthread_attr_setstacksize(&attr, SG_THREAD_STACK);
        if (code == 0 && detached) code = pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
        if (code == 0) code = pthread_create(thread, &attr, sg_thread_guarded, begin);
        /* A system that gives no stack of 1 GB gives the 8 MB of before. */
        if (code == EAGAIN || code == ENOMEM) {
            code = pthread_attr_setstacksize(&attr, SG_THREAD_STACK_SMALL);
            if (code == 0) code = pthread_create(thread, &attr, sg_thread_guarded, begin);
        }
        pthread_attr_destroy(&attr);
    }
    if (code != 0) (free)(begin);
    return code;
}
static inline void sg_thread_join(sg_thread thread) {
    if (pthread_join(thread, NULL) != 0) abort();
}
/* A thread nobody will join: the system frees it when it ends. */
static inline void sg_thread_detach(sg_thread thread) {
    if (pthread_detach(thread) != 0) abort();
}
#endif
#endif

/* A program with tasks or `locked` values runs on several threads (see `TASK_RUNTIME`). Each
   thread knows the task it runs, so that a panic names the line that started it; a panic holds
   the output from its first line to the end of the process, so that two panics do not mix and
   nothing is written after one. A line of `print` is one call of `printf`, which C writes
   whole.

   A task is a thread of its own (`Task.run`), the machine of an async function that the pool
   runs, or a delay. `waiter` is who waits for it: nobody yet, the async task that awaits it, a
   thread asleep in `wait` (its lowest bit set), the group of the list of tasks it is in (its
   second bit set), the `TaskGroup` it was given to (both bits set), or `SG_ENDED`. */
#if SG_THREADS
typedef struct sg_task {
    sg_thread thread;
    const char* name;
    const char* at;
    void (*run)(struct sg_task*);
    bool (*poll)(struct sg_task*);
    struct sg_task* next;
    /* The task that ended after it in the group of its list; in a `TaskGroup`, the task after it
       among those that run, and `before` the one before. */
    struct sg_task* later;
    struct sg_task* before;
    void* waiter;
    void* closing;
    int kind;
    int state;
    /* Whether the block of the task came aligned beyond 16 bytes, by what it holds: its
       arguments may be, and they are not in the type that frees it (`sg_task_free`). */
    bool aligned;
    /* The task holds the input (choice 1746, `sg_in_hold`). In the room after `aligned`. */
    bool holds_in;
    /* The task is under a `TaskGroup`: given to one where it is started, or started by a task
       that is (choice 2632). A panic in it ends it alone, and `panicked` says so. */
#if SG_UNWIND
    bool bounded;
    bool panicked;
#endif
    /* An exit with an error let the task go (choice 1691): every wait in it that can say so
       ends with `Cancelled`, now and from then on. Set once, never cleared. */
    int cut;
    /* A task on a thread of its own: when it was started among them (see `sg_me_t`). */
    int64_t order;
    /* An async task: where it waits now, written by itself as it begins to wait (`sg_job_at`). */
    const char* wait_at;
#if SG_UNWIND
    /* What it still held of other tasks when it panicked (choice 2633): they are let go, and it
       ends once they have (`sg_left_poll`). */
    struct sg_left* left;
#endif
} sg_task;
static _Thread_local sg_task* sg_task_now = NULL;
#if SG_UNWIND
/* A panic under a `TaskGroup` (choices 2619, 2621 to 2634). The task of the group, and every
   task it starts, runs behind a bound (`sg_bound`): in `sg_job_run` for an async task, in
   `sg_task_main` for a thread. A panic there is told as any other, then the frames above the bound
   are unwound, each dropping what it holds (the C compiler's `cleanup`, with `-fexceptions`),
   and the task ends as panicked; whoever waits for it panics in turn where it waits, without a
   second message, and a group goes on. A panic that is not under a group, one in a `lock` block,
   while a static is found or while the runtime holds a lock of its own (`sg_hold_now`, `SG_HELD`),
   one when every task waits, and one while a panic unwinds end the process as before. The program ends with 1 when a task of a group panicked (`sg_some_panicked`). */
#if defined(_WIN32)
/* The exception of a panic: a code of an application's own (bit 29), not one to go on after. */
#define SG_PANIC_CODE 0xE0534750u
typedef int sg_jmp;
#else
#include <setjmp.h>
#include <unwind.h>
typedef jmp_buf sg_jmp;
#endif
typedef struct sg_bound {
    sg_jmp at;
    void* cfa;
    struct sg_bound* outer;
    /* The task whose frames it bounds: a panic of another task, run inside it on this thread, ends
       the process. */
    struct sg_task* task;
} sg_bound;
static _Thread_local sg_bound* sg_bound_now = NULL;
static _Thread_local int sg_hold_now = 0;
/* 0, 1 while a panic that unwinds is told, 2 while it unwinds. */
static _Thread_local int sg_panic_now = 0;
static bool sg_some_panicked = false;
static inline bool sg_isolates(void) {
    return sg_bound_now && sg_bound_now->task == sg_task_now && __atomic_load_n(&sg_task_now->bounded, __ATOMIC_RELAXED) && !sg_hold_now && !sg_panic_now;
}
#define SG_HELD(n) (sg_hold_now += (n))
#else
#define SG_HELD(n) ((void)0)
#endif
static void sg_panic_start(void) {
#if SG_UNWIND
    /* The output is given on and held while the message is written, then let go. */
    if (sg_isolates()) {
        sg_panic_now = 1;
        sg_out_lock();
        (void)sg_out_drain();
#if defined(_WIN32)
        _lock_file(stdout);
        _lock_file(stderr);
#else
        flockfile(stdout);
        flockfile(stderr);
#endif
        fflush(stdout);
        return;
    }
#endif
    sg_out_end();
#if defined(_WIN32)
    _lock_file(stdout);
    _lock_file(stderr);
#else
    flockfile(stdout);
    flockfile(stderr);
#endif
    fflush(stdout);
}
#define SG_PANIC_START() sg_panic_start()
static void sg_task_note(void) {
    if (!sg_task_now || !sg_task_now->name) return;
    fprintf(stderr, "  in the task `%s` started here:\n", sg_task_now->name);
    fputs(sg_task_now->at, stderr);
}
#if SG_UNWIND
#if !defined(_WIN32)
static _Thread_local struct _Unwind_Exception sg_unwind_exc;
/* Asked at each frame before it is unwound: the frame of the bound itself is not, and the bound
   goes on from where it began (`sg_bounded_poll`, `sg_bounded_run`). */
static _Unwind_Reason_Code sg_unwind_stop(int version, _Unwind_Action actions, _Unwind_Exception_Class kind,
                                          struct _Unwind_Exception* exc, struct _Unwind_Context* frame, void* arg) {
    (void)version;
    (void)kind;
    (void)exc;
    (void)arg;
    if ((actions & _UA_END_OF_STACK) || (uintptr_t)_Unwind_GetCFA(frame) > (uintptr_t)sg_bound_now->cfa) _longjmp(sg_bound_now->at, 1);
    return _URC_NO_REASON;
}
#endif
/* The end of a panic: the process, or, under a group, the task (see `sg_bound`). The output is let
   go, then the frames are unwound; a system that cannot unwind them ends the process. */
static _Noreturn void sg_panic_end(void) {
    if (sg_panic_now == 1) {
        fflush(stderr);
#if defined(_WIN32)
        _unlock_file(stderr);
        _unlock_file(stdout);
#else
        funlockfile(stderr);
        funlockfile(stdout);
#endif
        sg_out_unlock();
        sg_panic_now = 2;
        __atomic_store_n(&sg_some_panicked, true, __ATOMIC_RELAXED);
#if defined(_WIN32)
        RaiseException(SG_PANIC_CODE, EXCEPTION_NONCONTINUABLE, 0, NULL);
#else
        memset(&sg_unwind_exc, 0, sizeof sg_unwind_exc);
        sg_unwind_exc.exception_class = 0x5347000050414e43ull;
        (void)_Unwind_ForcedUnwind(&sg_unwind_exc, sg_unwind_stop, NULL);
#endif
    }
#if SG_LIBRARY
    abort();
#else
    exit(1);
#endif
}
/* A drop in an async function: the place is left as after a move, so that a panic later in the
   frame does not drop it again as it unwinds the frame (`a_unwind_...`). */
#define SG_DROP_OUT(type, place) do { __typeof__(place) sg_out_value = sg_move_##type(&(place)); sg_drop_##type(&sg_out_value); } while (0)
/* Whoever waits for a task that panicked panics in turn, where it waits: the message was told. */
SG_COLD static _Noreturn void sg_repanic(void) {
    sg_panic_start();
    sg_panic_end();
}
#endif
#else
#ifndef SG_PANIC_START
#define SG_PANIC_START() (sg_out_end(), fflush(stdout))
#endif
#define sg_task_note() ((void)0)
/* With no tasks nothing unwinds (choice 2632). */
#define SG_HELD(n) ((void)0)
#endif

SG_COLD static _Noreturn void sg_die(const char* loc) {
    fputs(loc, stderr);
    sg_task_note();
    SG_PANIC_END();
}
/* A failing operation hands its numbers over as `__int128`, which holds a value of every
   integer type, signed or not; they are written in full. */
SG_COLD static void sg_err_int(__int128 v) {
    if (v < 0) fprintf(stderr, "%lld", (long long)v);
    else fprintf(stderr, "%llu", (unsigned long long)v);
}
/* The way out that does not panic, written under the place as the interpreter writes it. */
/* Every place ends with a byte after its terminating zero: 1 for the call of a function of the
   language's own module, where a panic inside it is shown. A hint there would name code the
   caller cannot see, so it is left out. */
static bool sg_called(const char* loc) {
    return loc[strlen(loc) + 1] == 1;
}
/* A place whose byte after the terminating zero is 2 gives its own hint, written after that byte:
   an overflow of arithmetic that is widened afterwards names the wider type, and arithmetic on a
   distinct type casts to its base, which has the methods the hint names. */
static const char* sg_own_hint(const char* loc) {
    return loc[strlen(loc) + 1] == 2 ? loc + strlen(loc) + 2 : NULL;
}
SG_COLD static _Noreturn void sg_die_hint(const char* loc, const char* hint) {
    fputs(loc, stderr);
    sg_task_note();
    if (sg_own_hint(loc)) hint = sg_own_hint(loc);
    if (!sg_called(loc)) fprintf(stderr, "  hint: %s\n", hint);
    SG_PANIC_END();
}
#if SG_THREADS
/* The count of what could end a wait (slice 193, as Go's `checkdead`): the threads of the program
   that are awake, and the waits for something outside the tasks (a delay on the clock, a socket
   or another program on the loop of the network, work on a thread of input and output). A thread
   of the program takes one off when it sleeps until a task tells it, and whoever tells it puts
   one back for it first; a wait for something outside holds one until it has woken what waits.
   The thread that takes the last one sees every task wait with nothing left that could end a
   wait: the panic the interpreter gives. Only `main`, the threads of tasks and those of the pool
   are counted (`sg_me.mine`); one is held for good where the program is a library, since the
   program that loaded it may still send. The tasks of the pool are not counted, only its threads,
   so a task that goes on without a wait, or waits and is woken, never touches the count. */
static int64_t sg_awake = 1;
/* The threads that are counted, each with the place of its last wait (`at`): `main` (order -1), the threads
   of the pool (0; the place of the last wait of a task each ran) and the threads of tasks, in
   the order they were started. The panic shows the wait of the task started last, then a thread
   of the pool, then `main`: the place the interpreter shows, which runs `main` until it waits
   and a task until it waits, one after another, so that the task started last waits last. Every
   counted thread sleeps when the panic comes, and no thread starts or ends: the list is still. */
typedef struct sg_me_t { struct sg_me_t* prev; struct sg_me_t* next; const char* at; int64_t order; const char* const* also; bool mine; } sg_me_t;
static sg_me_t sg_mes = { &sg_mes, &sg_mes, NULL, 0, NULL, false };
static sg_mtx sg_mes_lock = SG_MTX_INIT;
static int64_t sg_mes_started __attribute__((unused)) = 0;
static _Thread_local sg_me_t sg_me;
__attribute__((unused)) static void sg_me_join(int64_t order) {
    sg_me.at = NULL;
    sg_me.order = order;
    sg_me.also = NULL;
    sg_mtx_lock(&sg_mes_lock);
    sg_me.next = &sg_mes;
    sg_me.prev = sg_mes.prev;
    sg_mes.prev->next = &sg_me;
    sg_mes.prev = &sg_me;
    sg_mtx_unlock(&sg_mes_lock);
    sg_me.mine = true;
}
__attribute__((unused)) static void sg_me_leave(void) {
    sg_mtx_lock(&sg_mes_lock);
    sg_me.prev->next = sg_me.next;
    sg_me.next->prev = sg_me.prev;
    sg_mtx_unlock(&sg_mes_lock);
}
SG_COLD static _Noreturn void sg_deadlock(const char* loc) {
    /* Nothing is left to go on: the process ends, also under a group (choice 2622). */
    SG_HELD(1);
    SG_PANIC_START();
    fputs("panic: every task waits, and nothing is left that could end a wait\n", stderr);
    const sg_me_t* best = NULL;
    sg_mtx_lock(&sg_mes_lock);
    const char* found = NULL;
    for (const sg_me_t* m = sg_mes.next; m != &sg_mes; m = m->next) {
        /* A thread of the pool: where the last task it ran began to wait. */
        const char* at = m->also && *m->also ? *m->also : m->at;
        if (at && (!best || m->order > best->order)) {
            best = m;
            found = at;
        }
    }
    sg_mtx_unlock(&sg_mes_lock);
    if (found) loc = found;
    if (loc) fputs(loc, stderr);
    SG_PANIC_END();
}
static inline void sg_live_up(void) { __atomic_add_fetch(&sg_awake, 1, __ATOMIC_SEQ_CST); }
static inline void sg_live_down(const char* loc) {
    if (__atomic_sub_fetch(&sg_awake, 1, __ATOMIC_SEQ_CST) == 0) sg_deadlock(loc);
}
/* The async task `job` begins to wait at `loc`: the place is kept in it, without a look at the
   thread (a variable of a thread costs a call on macOS), and the thread of the pool that ran it
   takes it when the task stops (`sg_pool_run`). */
static inline void sg_job_at(struct sg_task* job, const char* loc) {
    if (loc) job->wait_at = loc;
}
/* A thread is to sleep at `loc` until a task tells it, under the lock its teller takes: whether
   it was counted, which the teller reads there. A wait with no place of its own keeps the place
   of the thread's last wait: `main` that waits for an async `main` keeps where that task waited
   while it ran on this thread. */
static inline bool sg_live_sleep(const char* loc) {
    /* One look at the thread's variables: on macOS each costs a call. */
    sg_me_t* me = &sg_me;
    if (!me->mine) return false;
    if (loc) me->at = loc;
    sg_live_down(me->at);
    return true;
}
/* The thread of the pool that is to sleep: its place is that of the last wait of a task it ran. */
static inline void sg_live_idle(void) { sg_live_down(sg_me.also && *sg_me.also ? *sg_me.also : sg_me.at); }
/* Under the same lock: the teller of a sleeper that was counted puts one back for it. */
static inline void sg_live_tell(bool* counted) {
    if (*counted) {
        *counted = false;
        sg_live_up();
    }
}
/* The threads asleep on a condition that is broadcast, under its lock: the count of a broadcast
   (`told`), which a sleeper waits to see change, so that a thread woken by the system alone sleeps
   on without being counted twice; and how many of them were counted. */
typedef struct { uint64_t told; int64_t counted; } sg_sleepers;
__attribute__((unused)) static void sg_sleepers_wait(sg_sleepers* s, sg_cnd* c, sg_mtx* m, const char* loc) {
    uint64_t told = s->told;
    if (sg_live_sleep(loc)) s->counted++;
    do sg_cnd_wait(c, m); while (s->told == told);
}
__attribute__((unused)) static void sg_sleepers_tell(sg_sleepers* s, sg_cnd* c) {
    s->told++;
    if (s->counted) {
        __atomic_add_fetch(&sg_awake, s->counted, __ATOMIC_SEQ_CST);
        s->counted = 0;
    }
    sg_cnd_broadcast(c);
}
/* A wait for something outside the tasks holds one while it waits; the one that ends it lets go
   of it after it has woken what waits. */
static inline void sg_outside_hold(void) { sg_live_up(); }
static inline void sg_outside_end(void) { sg_live_down(NULL); }
#if SG_ATOMIC_WAIT
/* `wait` and the notifies of an atomic value (2385): the threads that wait sleep in one of 256
   places, chosen by the address of the value, as parking_lot and libstdc++ keep them; values that
   share a place share its condition, so a notify wakes every thread asleep there, and each looks
   at its own value again. `waiters` lets a notify with nobody asleep there take no lock: the
   waiter counts itself and then reads the value, the notifier wrote the value and then reads the
   count, each with a full fence between, so one of the two always sees the other. */
typedef struct { sg_mtx m; sg_cnd c; sg_sleepers s; int64_t waiters; } sg_aw_slot;
static sg_aw_slot sg_aw_slots[256] = { [0 ... 255] = { SG_MTX_INIT, SG_CND_INIT, { 0, 0 }, 0 } };
static inline sg_aw_slot* sg_aw_slot_of(const void* p) {
    uintptr_t a = (uintptr_t)p;
    return &sg_aw_slots[((a >> 3) ^ (a >> 11)) & 255];
}
/* Sleeps while the value is `old`, read with the order `o`; one asleep is counted with the
   threads that wait (`sg_live_sleep`), so a program whose every task waits panics. */
#define sg_atomic_wait(p, old, o, loc) ({ \
    __typeof__(*(p)) sg_w_old_ = (old); \
    if (__atomic_load_n(p, o) == sg_w_old_) { \
        sg_aw_slot* sg_k_ = sg_aw_slot_of(p); \
        sg_mtx_lock(&sg_k_->m); \
        __atomic_add_fetch(&sg_k_->waiters, 1, __ATOMIC_SEQ_CST); \
        __atomic_thread_fence(__ATOMIC_SEQ_CST); \
        while (__atomic_load_n(p, o) == sg_w_old_) sg_sleepers_wait(&sg_k_->s, &sg_k_->c, &sg_k_->m, loc); \
        __atomic_sub_fetch(&sg_k_->waiters, 1, __ATOMIC_RELAXED); \
        sg_mtx_unlock(&sg_k_->m); \
    } \
    (void)0; })
static inline void sg_atomic_notify(const void* p) {
    sg_aw_slot* k = sg_aw_slot_of(p);
    __atomic_thread_fence(__ATOMIC_SEQ_CST);
    if (__atomic_load_n(&k->waiters, __ATOMIC_RELAXED) == 0) return;
    sg_mtx_lock(&k->m);
    sg_sleepers_tell(&k->s, &k->c);
    sg_mtx_unlock(&k->m);
}
#endif
#define SG_LIVE_MAIN() (SG_LIBRARY ? (void)0 : sg_me_join(-1))
#else
#define SG_LIVE_MAIN() ((void)0)
#endif
/* `fetchMax` and `fetchMin` (2382): Clang's builtin, else a loop that writes only while the value
   is still on the wrong side, its reads keeping the order of a failed compare and exchange. */
#if defined(__has_builtin)
#if __has_builtin(__atomic_fetch_max) && __has_builtin(__atomic_fetch_min)
#define SG_FETCH_MAX_BUILTIN 1
#endif
#endif
#if SG_FETCH_MAX_BUILTIN
#define sg_fetch_max(p, v, o, f) __atomic_fetch_max(p, v, o)
#define sg_fetch_min(p, v, o, f) __atomic_fetch_min(p, v, o)
#else
#define sg_fetch_max(p, v, o, f) ({ __typeof__(*(p)) sg_v_ = (v), sg_o_ = __atomic_load_n(p, f); \
    while (sg_o_ < sg_v_ && !__atomic_compare_exchange_n(p, &sg_o_, sg_v_, 1, o, f)) {} sg_o_; })
#define sg_fetch_min(p, v, o, f) ({ __typeof__(*(p)) sg_v_ = (v), sg_o_ = __atomic_load_n(p, f); \
    while (sg_o_ > sg_v_ && !__atomic_compare_exchange_n(p, &sg_o_, sg_v_, 1, o, f)) {} sg_o_; })
#endif
/* `fetchAdd` and `fetchSub` that overflow: the value is written by then, and the panic ends the
   program. */
SG_COLD static _Noreturn void sg_overflow_atomic(__int128 a, const char* op, __int128 b, const char* ty, const char* loc) {
    SG_PANIC_START();
    fputs("panic: overflow: ", stderr);
    sg_err_int(a);
    fprintf(stderr, " %s ", op);
    sg_err_int(b);
    fprintf(stderr, " does not fit in %s\n", ty);
    sg_die_hint(loc, op[0] == '+' ? "`wrappingFetchAdd` wraps around" : "`wrappingFetchSub` wraps around");
}
SG_COLD static _Noreturn void sg_overflow(__int128 a, const char* op, __int128 b, const char* ty, const char* loc) {
    SG_PANIC_START();
    fputs("panic: overflow: ", stderr);
    sg_err_int(a);
    fprintf(stderr, " %s ", op);
    sg_err_int(b);
    fprintf(stderr, " does not fit in %s\n", ty);
    switch (op[0]) {
    case '+': sg_die_hint(loc, "`tryAdd` gives `null` instead, and `wrappingAdd` wraps around");
    case '-': sg_die_hint(loc, "`trySubtract` gives `null` instead, and `wrappingSubtract` wraps around");
    case '*': sg_die_hint(loc, "`tryMultiply` gives `null` instead, and `wrappingMultiply` wraps around");
    default: sg_die_hint(loc, "`tryDivide` gives `null` instead");
    }
}
SG_COLD static _Noreturn void sg_neg_overflow(__int128 a, const char* ty, const char* loc) {
    SG_PANIC_START();
    fputs("panic: overflow: -(", stderr);
    sg_err_int(a);
    fprintf(stderr, ") does not fit in %s\n", ty);
    sg_die_hint(loc, "`tryNegate` gives `null` instead, and `wrappingNegate` wraps around");
}
SG_COLD static _Noreturn void sg_abs_overflow(__int128 a, const char* ty, const char* unsigned_ty, const char* loc) {
    SG_PANIC_START();
    fputs("panic: overflow: the absolute value of ", stderr);
    sg_err_int(a);
    fprintf(stderr, " does not fit in %s\n", ty);
    fputs(loc, stderr);
    sg_task_note();
    if (!sg_called(loc)) fprintf(stderr, "  hint: `tryAbs` gives `null` instead, `wrappingAbs` wraps around, and `unsignedAbs` gives a `%s`\n", unsigned_ty);
    SG_PANIC_END();
}
SG_COLD static _Noreturn void sg_clamp_fail(__int128 low, __int128 high, const char* loc) {
    SG_PANIC_START();
    fputs("panic: `clamp`: the low end ", stderr);
    sg_err_int(low);
    fputs(" is above the high end ", stderr);
    sg_err_int(high);
    fputs("\n", stderr);
    sg_die(loc);
}
SG_COLD static _Noreturn void sg_npow_overflow(__int128 a, const char* ty, const char* loc) {
    SG_PANIC_START();
    fputs("panic: overflow: the next power of two of ", stderr);
    sg_err_int(a);
    fprintf(stderr, " does not fit in %s\n", ty);
    sg_die(loc);
}
SG_COLD static _Noreturn void sg_log2_zero(const char* loc) {
    SG_PANIC_START();
    fputs("panic: log2 of 0: no power of two is 0\n", stderr);
    sg_die(loc);
}
SG_COLD static _Noreturn void sg_shift_fail(__int128 n, const char* ty, int bits, const char* loc) {
    SG_PANIC_START();
    fputs("panic: shift by ", stderr);
    sg_err_int(n);
    fprintf(stderr, " is out of range: %s has %d bits\n", ty, bits);
    char hint[112];
    snprintf(hint, sizeof hint, "`& %d` on the count keeps it in range; `rotateLeft` and `rotateRight` turn the bits instead", bits - 1);
    sg_die_hint(loc, hint);
}
SG_COLD static _Noreturn void sg_div_zero(__int128 a, const char* op, const char* loc) {
    SG_PANIC_START();
    fputs("panic: division by zero: ", stderr);
    sg_err_int(a);
    fprintf(stderr, " %s 0\n", op);
    if (op[0] == '/') sg_die_hint(loc, "`tryDivide` gives `null` instead");
    sg_die(loc);
}
/* A conversion between `float` and `double` makes a signalling `NaN` quiet, as the machine
   does; written out, so that a C compiler that folds `(float)(double)x` into `x` makes it quiet
   too and every build gives the same bits. */
static inline float sg_quiet_f(float f) {
    if (__builtin_expect(f != f, 0)) { uint32_t b; __builtin_memcpy(&b, &f, 4); b |= 0x400000u; __builtin_memcpy(&f, &b, 4); }
    return f;
}
static inline double sg_quiet_d(double d) {
    if (__builtin_expect(d != d, 0)) { uint64_t b; __builtin_memcpy(&b, &d, 8); b |= 0x8000000000000ull; __builtin_memcpy(&d, &b, 8); }
    return d;
}
/* The first letter of a type's name in the name of a method: `Int` in `tryToInt`; `CLong` stays. */
static char sg_title(char c) { return c >= 'a' && c <= 'z' ? (char)(c - 'a' + 'A') : c; }
SG_COLD static _Noreturn void sg_cast_fail(__int128 v, const char* ty, const char* loc) {
    SG_PANIC_START();
    fputs("panic: value ", stderr);
    sg_err_int(v);
    fprintf(stderr, " does not fit in %s\n", ty);
    fputs(loc, stderr);
    sg_task_note();
    if (sg_own_hint(loc))
        fprintf(stderr, "  hint: %s\n", sg_own_hint(loc));
    else if (!sg_called(loc))
        fprintf(stderr, "  hint: `tryTo%c%s()` gives `null` when the value does not fit, and `wrappingTo%c%s()` cuts it to size\n",
                sg_title(ty[0]), ty + 1, sg_title(ty[0]), ty + 1);
    SG_PANIC_END();
}
SG_COLD static _Noreturn void sg_panic(const char* text, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: %s\n", text);
    sg_die(loc);
}
SG_COLD static _Noreturn void sg_assert_fail(const char* text, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: assert failed: %s\n", text);
    sg_die(loc);
}
SG_COLD static _Noreturn void sg_assert_fail_i(const char* text, __int128 l, __int128 r, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: assert failed: %s\n  left:  ", text);
    sg_err_int(l);
    fputs("\n  right: ", stderr);
    sg_err_int(r);
    fputs("\n", stderr);
    sg_die(loc);
}
SG_COLD static _Noreturn void sg_assert_fail_b(const char* text, bool l, bool r, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: assert failed: %s\n  left:  %s\n  right: %s\n", text, l ? "true" : "false", r ? "true" : "false");
    sg_die(loc);
}

/* A fractional number as text: the fewest digits that read back as the same number (as a
   `float` when `single`), and of those the nearest (Dragonbox, see `shortest.rs`), laid out as
   JavaScript does it: `0.1`, `100`, `1.5e+21`, `1e-7`. Writes at most 32 bytes into `out` and
   gives how many. Only a program that prints a fractional number has the tables
   (`SG_FLOATS`); in the others this is never called. */
#if SG_FLOATS
static void sg_dragon(double v, bool single, uint64_t* digits, int* exp);
#endif
static int sg_shortest(char* out, double v, bool single) {
    if (v != v) { memcpy(out, "NaN", 3); return 3; }
    if (isinf(v)) { if (v > 0) { memcpy(out, "Infinity", 8); return 8; } memcpy(out, "-Infinity", 9); return 9; }
    if (v == 0) { if (signbit(v)) { memcpy(out, "-0", 2); return 2; } out[0] = '0'; return 1; }
#if SG_FLOATS
    uint64_t whole;
    int exp;
    sg_dragon(v, single, &whole, &exp);
    char written[24];
    char* end = written + sizeof written;
    char* at = end;
    do { *--at = (char)('0' + whole % 10); whole /= 10; } while (whole);
    int count = (int)(end - at);
    int point = exp + count;
    const char* digits = at;
    int n = 0;
    while (count > 1 && digits[count - 1] == '0') count--;
    if (v < 0) out[n++] = '-';
    if (count <= point && point <= 21) {
        memcpy(out + n, digits, (size_t)count); n += count;
        for (int i = count; i < point; i++) out[n++] = '0';
    } else if (0 < point && point <= 21) {
        memcpy(out + n, digits, (size_t)point); n += point;
        out[n++] = '.';
        memcpy(out + n, digits + point, (size_t)(count - point)); n += count - point;
    } else if (-6 < point && point <= 0) {
        out[n++] = '0'; out[n++] = '.';
        for (int i = 0; i < -point; i++) out[n++] = '0';
        memcpy(out + n, digits, (size_t)count); n += count;
    } else {
        out[n++] = digits[0];
        if (count > 1) { out[n++] = '.'; memcpy(out + n, digits + 1, (size_t)(count - 1)); n += count - 1; }
        int power = point - 1;
        out[n++] = 'e';
        out[n++] = power < 0 ? '-' : '+';
        if (power < 0) power = -power;
        if (power >= 100) out[n++] = (char)('0' + power / 100);
        if (power >= 10) out[n++] = (char)('0' + power / 10 % 10);
        out[n++] = (char)('0' + power % 10);
    }
    return n;
#else
    (void)single;
    abort();
#endif
}
SG_COLD static void sg_err_float(double v, bool single) {
    char text[40];
    int n = sg_shortest(text, v, single);
    fwrite(text, 1, (size_t)n, stderr);
}
SG_COLD static _Noreturn void sg_fcast_fail(double v, bool single, const char* ty, const char* loc) {
    SG_PANIC_START();
    fputs("panic: value ", stderr);
    sg_err_float(v, single);
    fprintf(stderr, " does not fit in %s\n", ty);
    fputs(loc, stderr);
    sg_task_note();
    if (sg_own_hint(loc)) fprintf(stderr, "  hint: %s\n", sg_own_hint(loc));
    else if (!sg_called(loc)) fprintf(stderr, "  hint: `tryTo%c%s()` gives `null` when the value does not fit, and `saturatingTo%c%s()` the nearest end\n", sg_title(ty[0]), ty + 1, sg_title(ty[0]), ty + 1);
    SG_PANIC_END();
}
SG_COLD static _Noreturn void sg_assert_fail_fd(const char* text, double l, double r, bool single, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: assert failed: %s\n  left:  ", text);
    sg_err_float(l, single);
    fputs("\n  right: ", stderr);
    sg_err_float(r, single);
    fputs("\n", stderr);
    sg_die(loc);
}
SG_COLD static _Noreturn void sg_assert_fail_d(const char* text, double l, double r, const char* loc) { sg_assert_fail_fd(text, l, r, false, loc); }
SG_COLD static _Noreturn void sg_assert_fail_f(const char* text, double l, double r, const char* loc) { sg_assert_fail_fd(text, l, r, true, loc); }
/* `equals` and `compare` on fractional numbers: a total order where `NaN` equals itself and
   comes first, and `-0.0` equals `0.0`. A `float` comes in as the `double` that holds it. */
static inline bool sg_feq(double a, double b) { return a == b || (a != a && b != b); }
static inline int32_t sg_fcmp(double a, double b) {
    if (a != a) return b != b ? 0 : -1;
    if (b != b) return 1;
    return (a > b) - (a < b);
}
/* `min` and `max` on fractional numbers, as C# has them: `NaN` if either side is one, and
   `-0.0` is less than `0.0`. C's `fmin` gives the other side for a `NaN`, and either zero. */
static inline double sg_fmin(double a, double b) {
    if (a != a || b != b) return NAN;
    if (a == b) return signbit(a) ? a : b;
    return a < b ? a : b;
}
static inline double sg_fmax(double a, double b) {
    if (a != a || b != b) return NAN;
    if (a == b) return signbit(a) ? b : a;
    return a > b ? a : b;
}
/* `clamp` on fractional numbers: `max` and then `min` as above; an end that is `NaN`, or a low
   end above the high one, is a panic. */
SG_COLD static _Noreturn void sg_fclamp_fail(double low, double high, bool single, const char* loc) {
    SG_PANIC_START();
    if (low != low || high != high) {
        fprintf(stderr, "panic: `clamp`: the %s end is NaN\n", low != low ? "low" : "high");
    } else {
        fputs("panic: `clamp`: the low end ", stderr);
        sg_err_float(low, single);
        fputs(" is above the high end ", stderr);
        sg_err_float(high, single);
        fputs("\n", stderr);
    }
    sg_die(loc);
}
static inline double sg_fclamp(double v, double low, double high, bool single, const char* loc) {
    if (__builtin_expect(!(low <= high), 0)) sg_fclamp_fail(low, high, single, loc);
    return sg_fmin(sg_fmax(v, low), high);
}
/* The next number above, as IEEE 754's `nextUp`, from the bits; `nextDown` is its mirror. */
static inline double sg_next_up(double v) {
    if (v != v || v == INFINITY) return v;
    uint64_t b = 1;
    if (v != 0) { memcpy(&b, &v, 8); b = v > 0 ? b + 1 : b - 1; }
    memcpy(&v, &b, 8);
    return v;
}
static inline float sg_next_upf(float v) {
    if (v != v || v == INFINITY) return v;
    uint32_t b = 1;
    if (v != 0) { memcpy(&b, &v, 4); b = v > 0 ? b + 1 : b - 1; }
    memcpy(&v, &b, 4);
    return v;
}
static inline double sg_next_down(double v) { return -sg_next_up(-v); }
static inline float sg_next_downf(float v) { return -sg_next_upf(-v); }
/* The power of two of a number, as `ilogb` finds it, from the bits; false for 0, `NaN` and the
   infinities, for which `ilogb` gives a number of its own on each system. */
static inline bool sg_exponent(double v, int32_t* e) {
    *e = 0;
    if (v == 0 || !isfinite(v)) return false;
    uint64_t b;
    memcpy(&b, &v, 8);
    int stored = (int)((b >> 52) & 0x7ff);
    *e = stored ? stored - 1023 : -1023 - (__builtin_clzll(b & 0xfffffffffffffull) - 12);
    return true;
}
static inline bool sg_exponentf(float v, int32_t* e) {
    *e = 0;
    if (v == 0 || !isfinite(v)) return false;
    uint32_t b;
    memcpy(&b, &v, 4);
    int stored = (int)((b >> 23) & 0xff);
    *e = stored ? stored - 127 : -127 - (__builtin_clz(b & 0x7fffffu) - 9);
    return true;
}
/* `Memory.zeroSecurely`: the zeros are written, and the empty `asm` that takes the address and
   may read all memory keeps the C compiler from leaving them out as never read again (what
   glibc's `explicit_bzero` does; C23's `memset_explicit` is not on every system yet). */
static void sg_zero_secure(void* p, size_t n) {
    if (n) memset(p, 0, n);
    __asm__ __volatile__("" : : "r"(p) : "memory");
}
#if !SG_FREESTANDING
/* `logGamma`: `lgamma` writes the sign into a variable all threads share, and `lgamma_r` gives
   it back instead. Windows has no `lgamma_r`, and its `lgamma` writes no such variable. */
#ifndef _WIN32
extern double lgamma_r(double, int*);
extern float lgammaf_r(float, int*);
static inline double sg_lgamma(double v) { int sign; return lgamma_r(v, &sign); }
static inline float sg_lgammaf(float v) { int sign; return lgammaf_r(v, &sign); }
#else
static inline double sg_lgamma(double v) { return lgamma(v); }
static inline float sg_lgammaf(float v) { return lgammaf(v); }
#endif
/* `fraction`: what `modf` leaves after the whole part. */
static inline double sg_fraction(double v) { double whole; return modf(v, &whole); }
static inline float sg_fractionf(float v) { float whole; return modff(v, &whole); }
#endif
/* `int.parse` and the other integer types (`parseHex` with `base` 16): -1 when the text is a number between `lo` and
   `hi`, -2 when it is a number past them, otherwise where it stops being a number (its length
   when it ends too early). The same rules as `parse_number` in the interpreter. */
static int sg_digit(uint8_t c, int base) {
    int d = c >= '0' && c <= '9' ? c - '0' : (c | 0x20) >= 'a' && (c | 0x20) <= 'z' ? (c | 0x20) - 'a' + 10 : 99;
    return d < base ? d : -1;
}
static int64_t sg_read_whole(const uint8_t* p, int64_t n, int base, __int128 lo, __int128 hi, __int128* out) {
    int64_t start = n > 0 && (p[0] == '-' || p[0] == '+');
    if (start && p[0] == '-' && lo == 0) return 0;
    int64_t at = start;
    while (at < n && sg_digit(p[at], base) >= 0) at++;
    if (at == start || at < n) return at;
    __int128 v = 0;
    for (int64_t i = start; i < n; i++) {
        v = v * base + sg_digit(p[i], base);
        if (v > ((__int128)1 << 64)) return -2;
    }
    if (p[0] == '-') v = -v;
    if (v < lo || v > hi) return -2;
    *out = v;
    return -1;
}
/* `double.parse` and `float.parse`, with the same answers. What `print` writes is read back:
   `NaN`, `Infinity`, `-Infinity`. A number of few digits and a small exponent, as most are, is
   its digits times or over a power of ten, both held exactly, so one operation rounds it
   correctly (Clinger's fast path; Rust takes it too). Any other goes to the C library, which
   rounds to the nearest number as Rust does, and gives an infinity past the largest; the
   program sets no locale, so the point is a point. */
static int64_t sg_read_fraction(const uint8_t* p, int64_t n, bool single, double* out) {
    static const double tens[] = { 1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11,
                                   1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22 };
    int64_t start = n > 0 && (p[0] == '-' || p[0] == '+');
    if (!start && n == 3 && memcmp(p, "NaN", 3) == 0) { *out = NAN; return -1; }
    if (n - start == 8 && memcmp(p + start, "Infinity", 8) == 0) { *out = start && p[0] == '-' ? -INFINITY : INFINITY; return -1; }
    int64_t at = start, digits = 0, kept = 0, scale = 0;
    uint64_t m = 0;
    while (at < n && p[at] >= '0' && p[at] <= '9') {
        if (kept < 19) { m = m * 10 + (uint64_t)(p[at] - '0'); kept += m != 0; } else scale++;
        at++; digits++;
    }
    if (at < n && p[at] == '.') {
        at++;
        while (at < n && p[at] >= '0' && p[at] <= '9') {
            if (kept < 19) { m = m * 10 + (uint64_t)(p[at] - '0'); kept += m != 0; scale--; }
            at++; digits++;
        }
    }
    if (digits == 0) return at;
    int64_t exponent = 0;
    if (at < n && (p[at] == 'e' || p[at] == 'E')) {
        at++;
        bool below = at < n && p[at] == '-';
        if (at < n && (p[at] == '-' || p[at] == '+')) at++;
        int64_t from = at;
        while (at < n && p[at] >= '0' && p[at] <= '9') { if (exponent < 100000) exponent = exponent * 10 + (p[at] - '0'); at++; }
        if (at == from) return at;
        if (below) exponent = -exponent;
    }
    if (at < n) return at;
    int64_t e = scale + exponent;
    bool negative = p[0] == '-';
    if (kept < 19 && (single ? m <= (1u << 24) && e >= -10 && e <= 10 : m <= ((uint64_t)1 << 53) && e >= -22 && e <= 22)) {
        if (single) {
            float v = (float)m;
            v = e < 0 ? v / (float)tens[-e] : v * (float)tens[e];
            *out = negative ? -(double)v : (double)v;
        } else {
            double v = (double)m;
            v = e < 0 ? v / tens[-e] : v * tens[e];
            *out = negative ? -v : v;
        }
        return -1;
    }
    char small[64];
    char* text = n < 64 ? small : malloc((size_t)n + 1);
    if (!text) abort();
    memcpy(text, p, (size_t)n);
    text[n] = 0;
    double v = single ? (double)strtof(text, NULL) : strtod(text, NULL);
    if (text != small) free(text);
    *out = v;
    return -1;
}
/* The whole numbers a type holds, as the powers of two at its ends: `lo <= t < hi`. 2^n is
   made by a shift and a doubling, which needs no `ldexp` of the library in a debug build either
   (a program without an operating system has none). */
#define SG_POW2(n) ((double)(1ull << ((n) - 1)) * 2.0)
#define SG_LO(T) ((T)-1 < 0 ? -SG_POW2(sizeof(T) * 8 - 1) : 0.0)
#define SG_HI(T) ((T)-1 < 0 ? SG_POW2(sizeof(T) * 8 - 1) : SG_POW2(sizeof(T) * 8))
/* Whether the whole part of `v` fits in `T`, tested on `v` itself: `trunc` is a call of the
   library on x86-64, and the conversion to `T` cuts toward zero on its own. A whole part at
   least `lo` is a number above `lo - 1`; at 64 bits `lo - 1` rounds to `lo`, and no number lies
   between the two. `NaN` fails both. */
/* Whether a value of `T` is below zero, read from the top bit: a comparison that is always false
   for an unsigned type is a warning of GCC. */
#define SG_NEGATIVE(T, a) ((T)-1 < 0 && ((uint64_t)(a) >> 63))
#define SG_FITS(T, v) (((v) >= SG_LO(T) || (v) > SG_LO(T) - 1.0) && (v) < SG_HI(T))
#define SG_MAX(T) ((T)-1 < 0 ? (T)((((uint64_t)1) << (sizeof(T) * 8 - 1)) - 1) : (T)-1)

/* A rotation as C compilers turn into one instruction, and the bits of a number turned around:
   Clang has a builtin for it, GCC is given the three swaps and the swap of the bytes. */
static inline uint8_t sg_rotl8(uint8_t u, unsigned k) { k &= 7; return (uint8_t)((u << k) | (u >> (-k & 7))); }
static inline uint16_t sg_rotl16(uint16_t u, unsigned k) { k &= 15; return (uint16_t)((u << k) | (u >> (-k & 15))); }
static inline uint32_t sg_rotl32(uint32_t u, unsigned k) { k &= 31; return (u << k) | (u >> (-k & 31)); }
static inline uint64_t sg_rotl64(uint64_t u, unsigned k) { k &= 63; return (u << k) | (u >> (-k & 63)); }
static inline uint64_t sg_rbit64(uint64_t x) {
#if defined(__clang__)
    return __builtin_bitreverse64(x);
#else
    x = ((x >> 1) & 0x5555555555555555ull) | ((x & 0x5555555555555555ull) << 1);
    x = ((x >> 2) & 0x3333333333333333ull) | ((x & 0x3333333333333333ull) << 2);
    x = ((x >> 4) & 0x0F0F0F0F0F0F0F0Full) | ((x & 0x0F0F0F0F0F0F0F0Full) << 4);
    return __builtin_bswap64(x);
#endif
}

/* One set of checked operations for each integer type. Overflow is caught by the compiler's
   own overflow builtins: one branch that is never taken in a correct program. `sg_steps`:
   how many rounds of a loop a sum can take when one round adds between `lo` and `hi`, before
   it could overflow; `sg_upto`: the counter of a loop that many rounds on, or the most the
   type holds (see `sums.rs`). */
static inline __int128 sg_fewer(__int128 a, __int128 b) { return a < b ? a : b; }
#define SG_INT(T, N, NAME) \
static inline T sg_add_##N(T a, T b, const char* loc) { T r; if (__builtin_expect(__builtin_add_overflow(a, b, &r), 0)) sg_overflow(a, "+", b, NAME, loc); return r; } \
static inline T sg_sub_##N(T a, T b, const char* loc) { T r; if (__builtin_expect(__builtin_sub_overflow(a, b, &r), 0)) sg_overflow(a, "-", b, NAME, loc); return r; } \
static inline T sg_mul_##N(T a, T b, const char* loc) { T r; if (__builtin_expect(__builtin_mul_overflow(a, b, &r), 0)) sg_overflow(a, "*", b, NAME, loc); return r; } \
static inline T sg_div_##N(T a, T b, const char* loc) { \
    if (__builtin_expect(b == 0, 0)) sg_div_zero(a, "/", loc); \
    if ((T)-1 < 0 && b == (T)-1) { T r; if (__builtin_sub_overflow((T)0, a, &r)) sg_overflow(a, "/", b, NAME, loc); return r; } \
    return a / b; } \
static inline T sg_rem_##N(T a, T b, const char* loc) { \
    if (__builtin_expect(b == 0, 0)) sg_div_zero(a, "%", loc); \
    if ((T)-1 < 0 && b == (T)-1) return 0; \
    return a % b; } \
static inline T sg_neg_##N(T a, const char* loc) { T r; if (__builtin_expect(__builtin_sub_overflow((T)0, a, &r), 0)) sg_neg_overflow(a, NAME, loc); return r; } \
static inline T sg_cast_##N(__int128 v, const char* loc) { T r = (T)v; if (__builtin_expect((__int128)r != v, 0)) sg_cast_fail(v, NAME, loc); return r; } \
static inline T sg_fcast_##N(double v, bool single, const char* loc) { if (__builtin_expect(!SG_FITS(T, v), 0)) sg_fcast_fail(v, single, NAME, loc); return (T)v; } \
static inline T sg_sat_##N(double v) { if (SG_FITS(T, v)) return (T)v; if (v != v) return 0; return v < 0 ? (T)SG_LO(T) : SG_MAX(T); } \
static inline T sg_abs_##N(T a, const char* unsigned_ty, const char* loc) { \
    if (SG_NEGATIVE(T, a)) { T r; if (__builtin_expect(__builtin_sub_overflow((T)0, a, &r), 0)) sg_abs_overflow(a, NAME, unsigned_ty, loc); return r; } \
    return a; } \
static inline T sg_wabs_##N(T a) { return SG_NEGATIVE(T, a) ? (T)(0 - (uint64_t)a) : a; } \
/* The nearest end of the type where the operator would overflow. */ \
static inline T sg_sadd_##N(T a, T b) { T r; if (!__builtin_add_overflow(a, b, &r)) return r; return SG_NEGATIVE(T, b) ? (T)SG_LO(T) : SG_MAX(T); } \
static inline T sg_ssub_##N(T a, T b) { T r; if (!__builtin_sub_overflow(a, b, &r)) return r; return SG_NEGATIVE(T, b) ? SG_MAX(T) : (T)SG_LO(T); } \
static inline T sg_smul_##N(T a, T b) { T r; if (!__builtin_mul_overflow(a, b, &r)) return r; return (SG_NEGATIVE(T, a) != SG_NEGATIVE(T, b)) ? (T)SG_LO(T) : SG_MAX(T); } \
static inline T sg_wadd_##N(T a, T b) { return (T)((uint64_t)a + (uint64_t)b); } \
static inline T sg_wsub_##N(T a, T b) { return (T)((uint64_t)a - (uint64_t)b); } \
static inline T sg_wmul_##N(T a, T b) { return (T)((uint64_t)a * (uint64_t)b); } \
static inline T sg_shl_##N(T a, __int128 n, const char* loc) { if (__builtin_expect(n < 0 || n >= (__int128)sizeof(T) * 8, 0)) sg_shift_fail(n, NAME, (int)sizeof(T) * 8, loc); return (T)((uint64_t)a << n); } \
static inline T sg_shr_##N(T a, __int128 n, const char* loc) { if (__builtin_expect(n < 0 || n >= (__int128)sizeof(T) * 8, 0)) sg_shift_fail(n, NAME, (int)sizeof(T) * 8, loc); return (T)(a >> n); } \
static inline T sg_wshl_##N(T a, uint64_t n) { return (T)((uint64_t)a << (n & (sizeof(T) * 8 - 1))); } \
static inline T sg_wshr_##N(T a, uint64_t n) { return (T)(a >> (n & (sizeof(T) * 8 - 1))); } \
/* The rounds a sum may go without its test. Divided in 64 bits without a sign, where both \
   numbers fit: a division of 128 bits calls the C compiler's library, which Windows does not link. */ \
static inline __int128 sg_steps_##N(T sum, int64_t lo, int64_t hi) { \
    __int128 room = (__int128)1 << 100; \
    if (hi > 0) room = (__int128)((uint64_t)((__int128)SG_MAX(T) - sum) / (uint64_t)hi); \
    if (lo < 0) { __int128 down = (__int128)((uint64_t)((__int128)sum - ((T)-1 < 0 ? -(__int128)SG_MAX(T) - 1 : 0)) / (0 - (uint64_t)lo)); if (down < room) room = down; } \
    return room; } \
static inline T sg_upto_##N(T at, __int128 rounds) { return (__int128)at + rounds > (__int128)SG_MAX(T) ? SG_MAX(T) : (T)(at + rounds); } \
/* The bits of the number, as C23's <stdbit.h> has them, read without its sign. */ \
static inline uint64_t sg_bits_##N(T a) { return sizeof(T) == 8 ? (uint64_t)a : (uint64_t)a & ((1ull << (sizeof(T) * 8 % 64)) - 1); } \
static inline int32_t sg_ones_##N(T a) { return __builtin_popcountll(sg_bits_##N(a)); } \
static inline int32_t sg_zeros_##N(T a) { return (int32_t)(sizeof(T) * 8) - __builtin_popcountll(sg_bits_##N(a)); } \
static inline int32_t sg_lz_##N(T a) { uint64_t u = sg_bits_##N(a); return u == 0 ? (int32_t)(sizeof(T) * 8) : __builtin_clzll(u) - (int32_t)(64 - sizeof(T) * 8); } \
static inline int32_t sg_tz_##N(T a) { uint64_t u = sg_bits_##N(a); return u == 0 ? (int32_t)(sizeof(T) * 8) : __builtin_ctzll(u); } \
static inline int32_t sg_lo_##N(T a) { return sg_lz_##N((T)~a); } \
static inline int32_t sg_to_##N(T a) { return sg_tz_##N((T)~a); } \
static inline T sg_rotl_##N(T a, unsigned k) { \
    switch (sizeof(T)) { case 1: return (T)sg_rotl8((uint8_t)a, k); case 2: return (T)sg_rotl16((uint16_t)a, k); case 4: return (T)sg_rotl32((uint32_t)a, k); default: return (T)sg_rotl64((uint64_t)a, k); } } \
static inline T sg_rotr_##N(T a, unsigned k) { return sg_rotl_##N(a, 0u - k); } \
static inline T sg_rbytes_##N(T a) { \
    switch (sizeof(T)) { case 1: return a; case 2: return (T)__builtin_bswap16((uint16_t)a); case 4: return (T)__builtin_bswap32((uint32_t)a); default: return (T)__builtin_bswap64((uint64_t)a); } } \
static inline T sg_rbits_##N(T a) { return (T)(sg_rbit64((uint64_t)a) >> (64 - sizeof(T) * 8)); } \
static inline bool sg_pow2_##N(T a) { uint64_t u = sg_bits_##N(a); return u != 0 && (u & (u - 1)) == 0; } \
static inline int32_t sg_log2_##N(T a, const char* loc) { uint64_t u = sg_bits_##N(a); if (__builtin_expect(u == 0, 0)) { sg_log2_zero(loc); } return 63 - __builtin_clzll(u); } \
static inline T sg_npow_##N(T a, const char* loc) { \
    uint64_t u = sg_bits_##N(a); if (u <= 1) { return 1; } int b = 64 - __builtin_clzll(u - 1); \
    if (__builtin_expect(b >= (int)(sizeof(T) * 8), 0)) { sg_npow_overflow((__int128)u, NAME, loc); } return (T)(1ull << b); } \
static inline T sg_wnpow_##N(T a) { uint64_t u = sg_bits_##N(a); if (u <= 1) { return 1; } int b = 64 - __builtin_clzll(u - 1); return b >= (int)(sizeof(T) * 8) ? 0 : (T)(1ull << b); }

SG_INT(int8_t, sbyte, "sbyte")
SG_INT(uint8_t, byte, "byte")
SG_INT(int16_t, short, "short")
SG_INT(uint16_t, ushort, "ushort")
SG_INT(int32_t, int, "int")
SG_INT(uint32_t, uint, "uint")
SG_INT(int64_t, long, "long")
SG_INT(uint64_t, ulong, "ulong")
SG_INT(int64_t, nint, "nint")
SG_INT(uint64_t, nuint, "nuint")
SG_INT(long, CLong, "CLong")
SG_INT(unsigned long, CULong, "CULong")

/* Text. A `read string` is a window: where the bytes are and how many. A `string` owns its
   bytes; capacity 0 means they are a constant inside the program, or were moved away, and
   there is nothing to free. */
typedef struct { const uint8_t* ptr; int64_t len; } sg_str;
typedef struct { uint8_t* ptr; int64_t len; int64_t cap; } sg_string;
#define SG_LIT(text, n) ((sg_string){ (uint8_t*)(text), (n), 0 })
/* `p + n` for the bytes of a text or a list, which have no address when they hold nothing: nothing may be
   added to a null pointer in C, not even zero (choice 2684). */
#define SG_PAST(p, n) ((n) ? (p) + (n) : (p))
#define SG_STR(text, n) ((sg_str){ (const uint8_t*)(text), (n) })
/* A `read string?` with nothing in it: a window of length -1. */
#define SG_NO_STR ((sg_str){ NULL, -1 })
static inline sg_str sg_view(const sg_string* s) { return (sg_str){ s->ptr, s->len }; }
/* A text of the program's own block is let go apart from where it is dropped: GCC 15 follows a
   literal (whose `cap` is 0) through a `Result` into the drop and says `free` is called on it,
   whatever the `cap > 0` before it says. A call more where a block is let go anyway. */
__attribute__((noinline, unused)) static void sg_free_text(uint8_t* p) { free(p); }
static inline void sg_drop_string(sg_string* s) { if (s->cap > 0) sg_free_text(s->ptr); }
static inline sg_string sg_move_string(sg_string* s) { sg_string v = *s; s->cap = 0; return v; }
static sg_string sg_clone(sg_str s) {
    if (s.len == 0) return SG_LIT("", 0);
    uint8_t* bytes = malloc((size_t)s.len);
    if (!bytes) abort();
    memcpy(bytes, s.ptr, (size_t)s.len);
    return (sg_string){ bytes, s.len, s.len };
}
static inline bool sg_eq(sg_str a, sg_str b) { return a.len == b.len && (a.len == 0 || memcmp(a.ptr, b.ptr, (size_t)a.len) == 0); }
static inline int sg_cmp(sg_str a, sg_str b) {
    int64_t n = a.len < b.len ? a.len : b.len;
    int c = n ? memcmp(a.ptr, b.ptr, (size_t)n) : 0;
    return c ? c : (a.len > b.len) - (a.len < b.len);
}
SG_COLD static _Noreturn void sg_index_fail(long long at, long long len, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: index %lld is out of range: the length is %lld\n", at, len);
    sg_die(loc);
}
static void sg_etold(const char* format, ...);
SG_COLD static _Noreturn void sg_range_fail(sg_str s, long long from, long long to, const char* loc) {
    SG_PANIC_START();
    if (from < 0 || from > s.len || to < 0 || to > s.len) {
        fprintf(stderr, "panic: range %lld..%lld is out of range: the length is %lld\n", from, to, (long long)s.len);
    } else if (from > to) {
        fprintf(stderr, "panic: range %lld..%lld ends before it starts\n", from, to);
    } else {
        /* One end is inside a character: find where that character starts and ends. */
        long long cut = (from < s.len && (s.ptr[from] & 0xC0) == 0x80) ? from : to;
        long long first = cut;
        while (first > 0 && (s.ptr[first] & 0xC0) == 0x80) first--;
        long long last = first + 1;
        while (last < s.len && (s.ptr[last] & 0xC0) == 0x80) last++;
        sg_etold("panic: range %lld..%lld cuts a character in half\n  `%.*s` takes bytes %lld..%lld; a `string` is always valid UTF-8\n",
                 from, to, (int64_t)(last - first), (const char*)s.ptr + first, first, last);
    }
    sg_die(loc);
}
/* A byte of the text; the index is checked in every build, because this is what keeps memory safe. */
static inline uint8_t sg_at(sg_str s, int64_t at, const char* loc) {
    if (__builtin_expect(at < 0 || at >= s.len, 0)) sg_index_fail(at, s.len, loc);
    return s.ptr[at];
}
static inline sg_str sg_slice(sg_str s, int64_t from, int64_t to, const char* loc) {
    if (__builtin_expect(from < 0 || to > s.len || from > to
            || (from < s.len && (s.ptr[from] & 0xC0) == 0x80) || (to < s.len && (s.ptr[to] & 0xC0) == 0x80), 0))
        sg_range_fail(s, from, to, loc);
    return (sg_str){ SG_PAST(s.ptr, from), to - from };
}
/* A range of items: its ends are checked in every build, like an index. */
SG_COLD static _Noreturn void sg_span_fail(long long from, long long to, long long len, const char* loc) {
    SG_PANIC_START();
    if (from < 0 || from > len || to < 0 || to > len) fprintf(stderr, "panic: range %lld..%lld is out of range: the length is %lld\n", from, to, len);
    else fprintf(stderr, "panic: range %lld..%lld ends before it starts\n", from, to);
    sg_die(loc);
}
/* An index or an end of a range written `a + c`, with `c` a constant that is not negative and
   the sum of a signed type, in a checked build. The sum is not tested on its own: it wraps, a
   sum that overflowed is negative, and the check of the place refuses it. Only there, on the
   way out, is the overflow found and told as the test of the sum would have told it: `a` is
   what the wrapped sum less `c` is in the type of the sum. One test where there were two, and
   the program stops where and as it stopped before. */
typedef struct { long long c; const char* ty; int bits; int first; const char* loc; } sg_sum;
SG_COLD static void sg_sum_told(long long at, const sg_sum* s) {
    if (!s || at >= 0) return;
    int drop = 64 - s->bits;
    long long a = (long long)(((unsigned long long)at - (unsigned long long)s->c) << drop) >> drop;
    if (a < 0) return;
    if (s->first) sg_overflow(s->c, "+", a, s->ty, s->loc);
    sg_overflow(a, "+", s->c, s->ty, s->loc);
}
SG_COLD static _Noreturn void sg_index_sum_fail(long long at, long long len, const sg_sum* s, const char* loc) {
    sg_sum_told(at, s);
    sg_index_fail(at, len, loc);
}
/* An item past the end of a list, an array or a slice: the hint names the way that does not
   panic (choice 1401). */
SG_COLD static _Noreturn void sg_item_fail(long long at, long long len, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: index %lld is out of range: the length is %lld\n", at, len);
    sg_die_hint(loc, "`.get(i)` reads with `null` instead; before a write, compare the index with `.length()`");
}
/* `xs[^n]` and `xs[a..^n]` (1921): the place `len - n`, for an `n` from 1 to the length in an
   index and from 0 to the length at an end of a range. The count is said as it was written. */
SG_COLD static _Noreturn void sg_end_fail(long long count, long long len, bool bound, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: %s ^%lld is out of range: the length is %lld\n", bound ? "range bound" : "index", count, len);
    /* What may be counted from the end, as the interpreter says it. */
    char hint[96];
    if (bound) snprintf(hint, sizeof hint, "an end of a range goes from `^0`, the end, to `^%lld`, the start", len);
    else if (len == 0) snprintf(hint, sizeof hint, "it is empty, so there is nothing to count from the end");
    else if (len == 1) snprintf(hint, sizeof hint, "from the end, `^1` is the only one");
    else snprintf(hint, sizeof hint, "from the end, `^1` is the last and `^%lld` the first", len);
    sg_die_hint(loc, hint);
}
static inline int64_t sg_from_end(int64_t count, int64_t len, const char* loc) {
    if (__builtin_expect((uint64_t)count - 1 >= (uint64_t)len, 0)) sg_end_fail(count, len, false, loc);
    return len - count;
}
static inline int64_t sg_bound_from_end(int64_t count, int64_t len, const char* loc) {
    if (__builtin_expect((uint64_t)count > (uint64_t)len, 0)) sg_end_fail(count, len, true, loc);
    return len - count;
}
SG_COLD static _Noreturn void sg_item_sum_fail(long long at, long long len, const sg_sum* s, const char* loc) {
    sg_sum_told(at, s);
    sg_item_fail(at, len, loc);
}
/* The index of an item of an array in a `packed` struct, checked: the item is reached through the
   field itself, which C knows may lie anywhere, not through a pointer to the array's type. */
static inline int64_t sg_item_index(int64_t at, int64_t len, const char* loc) {
    if (__builtin_expect((uint64_t)at >= (uint64_t)len, 0)) sg_item_fail(at, len, loc);
    return at;
}
static inline int64_t sg_item_indexs(int64_t at, int64_t len, const sg_sum* s, const char* loc) {
    if (__builtin_expect((uint64_t)at >= (uint64_t)len, 0)) sg_item_sum_fail(at, len, s, loc);
    return at;
}
SG_COLD static _Noreturn void sg_span_sum_fail(long long from, long long to, long long len, const sg_sum* sf, const sg_sum* st, const char* loc) {
    sg_sum_told(from, sf);
    sg_sum_told(to, st);
    sg_span_fail(from, to, len, loc);
}
static inline uint8_t sg_ats(sg_str s, int64_t at, const sg_sum* sum, const char* loc) {
    if (__builtin_expect((uint64_t)at >= (uint64_t)s.len, 0)) sg_index_sum_fail(at, s.len, sum, loc);
    return s.ptr[at];
}
static inline sg_str sg_slices(sg_str s, int64_t from, int64_t to, const sg_sum* sf, const sg_sum* st, const char* loc) {
    if (__builtin_expect(from < 0 || to > s.len || from > to
            || (from < s.len && (s.ptr[from] & 0xC0) == 0x80) || (to < s.len && (s.ptr[to] & 0xC0) == 0x80), 0)) {
        sg_sum_told(from, sf);
        sg_sum_told(to, st);
        sg_range_fail(s, from, to, loc);
    }
    return (sg_str){ SG_PAST(s.ptr, from), to - from };
}
/* A number kept in bytes, the lowest byte first (little-endian) or the highest first
   (big-endian): one load or one store, turned around where the machine keeps its bytes the
   other way. */
#if __BYTE_ORDER__ == __ORDER_BIG_ENDIAN__
#define SG_LE16(v) __builtin_bswap16(v)
#define SG_LE32(v) __builtin_bswap32(v)
#define SG_LE64(v) __builtin_bswap64(v)
#define SG_BE16(v) (v)
#define SG_BE32(v) (v)
#define SG_BE64(v) (v)
#else
#define SG_LE16(v) (v)
#define SG_LE32(v) (v)
#define SG_LE64(v) (v)
#define SG_BE16(v) __builtin_bswap16(v)
#define SG_BE32(v) __builtin_bswap32(v)
#define SG_BE64(v) __builtin_bswap64(v)
#endif
SG_COLD static _Noreturn void sg_bytes_fail(const char* what, int64_t want, int64_t len, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: `%s` reads %lld bytes, and it was given %lld\n", what, (long long)want, (long long)len);
    sg_die(loc);
}
/* How many of the bytes, from the first, are whole characters of UTF-8, read one by one from
   `at`, which is the start of a character: all of them when they are text, otherwise where the
   first byte lies that is not part of a character, or the first byte of a character the end cuts
   off. Sixteen bytes are passed at a time while they are ASCII; in the sixteen that hold a byte
   past ASCII, the count of the zero bits below its high bit goes straight to it (choice 1550).
   Characters past ASCII that follow one another are read in the inner loop, without going back
   to the sixteen-byte test after each (choice 2423). */
static int64_t sg_utf8_from(const uint8_t* b, int64_t len, int64_t at) {
    for (;;) {
        while (at + 16 <= len) {
            uint64_t x, y;
            memcpy(&x, b + at, 8);
            memcpy(&y, b + at + 8, 8);
            uint64_t high = SG_LE64(x) & 0x8080808080808080ULL;
            if (!high) {
                high = SG_LE64(y) & 0x8080808080808080ULL;
                if (!high) { at += 16; continue; }
                at += 8;
            }
            at += __builtin_ctzll(high) >> 3;
            break;
        }
        while (at < len && b[at] < 0x80) at++;
        if (at >= len) return len;
        do {
            uint8_t first = b[at];
            if (first >= 0xC2 && first <= 0xDF) {
                if (at + 1 >= len || (b[at + 1] & 0xC0) != 0x80) return at;
                at += 2;
            } else if (first >= 0xE0 && first <= 0xEF) {
                if (at + 2 >= len) return at;
                uint8_t low = first == 0xE0 ? 0xA0 : 0x80, high = first == 0xED ? 0x9F : 0xBF;
                if (b[at + 1] < low || b[at + 1] > high || (b[at + 2] & 0xC0) != 0x80) return at;
                at += 3;
            } else if (first >= 0xF0 && first <= 0xF4) {
                if (at + 3 >= len) return at;
                uint8_t low = first == 0xF0 ? 0x90 : 0x80, high = first == 0xF4 ? 0x8F : 0xBF;
                if (b[at + 1] < low || b[at + 1] > high || (b[at + 2] & 0xC0) != 0x80 || (b[at + 3] & 0xC0) != 0x80) return at;
                at += 4;
            } else {
                return at;
            }
            if (at >= len) return len;
        } while (b[at] >= 0x80);
    }
}

/* The check of sixteen bytes at a time in vectors (choices 2421, 2422), the way of Keiser and
   Lemire ("Validating UTF-8 in less than one instruction per byte", 2021): each byte, with the
   one, two and three before it, is looked up by its halves of four bits in three tables of
   sixteen, whose bits name the errors the pair may make. On ARM64 every processor has the
   instructions; on x86-64 the lookup needs SSSE3, which the processor is asked for once with
   `cpuid`. The vectors are those of the compiler, so no header of the processor's instructions
   is read (one costs a C compile some 40 ms); only the lookup is the processor's own. Programs
   without an operating system, or built with `-DSG_UTF8_SCALAR`, read the bytes one by one
   (choice 2424). */
#if !SG_FREESTANDING && !defined(SG_UTF8_SCALAR) && __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__ \
    && (defined(__aarch64__) || defined(_M_ARM64))
#define SG_UTF8_VECTOR 1
#define SG_UTF8_TARGET
#elif !SG_FREESTANDING && !defined(SG_UTF8_SCALAR) && (defined(__x86_64__) || defined(_M_X64))
#define SG_UTF8_VECTOR 1
#if defined(__SSSE3__)
#define SG_UTF8_TARGET
#else
#define SG_UTF8_TARGET __attribute__((target("ssse3")))
#define SG_UTF8_ASK 1
#endif
#endif

#ifdef SG_UTF8_VECTOR
typedef uint8_t sg_u8x16 __attribute__((vector_size(16)));
typedef uint64_t sg_u64x2 __attribute__((vector_size(16)));
typedef char sg_i8x16 __attribute__((vector_size(16)));
static inline SG_UTF8_TARGET sg_u8x16 sg_v_load(const uint8_t* p) { sg_u8x16 v; memcpy(&v, p, 16); return v; }
static inline SG_UTF8_TARGET sg_u8x16 sg_v_splat(uint8_t b) { return (sg_u8x16){ b, b, b, b, b, b, b, b, b, b, b, b, b, b, b, b }; }
/* Each byte of `index`, below 16, picks a byte of `table`. */
static inline SG_UTF8_TARGET sg_u8x16 sg_v_lookup(sg_u8x16 table, sg_u8x16 index) {
#if defined(__aarch64__) || defined(_M_ARM64)
    sg_u8x16 r;
    __asm__("tbl %0.16b, {%1.16b}, %2.16b" : "=w"(r) : "w"(table), "w"(index));
    return r;
#else
    return (sg_u8x16)__builtin_ia32_pshufb128((sg_i8x16)table, (sg_i8x16)index);
#endif
}
static inline SG_UTF8_TARGET sg_u8x16 sg_v_subs(sg_u8x16 a, sg_u8x16 b) { return (a - b) & (sg_u8x16)(a > b); }
static inline SG_UTF8_TARGET bool sg_v_any(sg_u8x16 a) { sg_u64x2 w = (sg_u64x2)a; return (w[0] | w[1]) != 0; }
static inline SG_UTF8_TARGET bool sg_v_ascii(sg_u8x16 a) { sg_u64x2 w = (sg_u64x2)a; return ((w[0] | w[1]) & 0x8080808080808080ULL) == 0; }
/* The sixteen bytes that end `n` bytes before the end of `cur`: the last `n` of `prev`, then `cur`. */
#if defined(__clang__) || __GNUC__ >= 12
#define SG_V_PREV(prev, cur, n) __builtin_shufflevector((prev), (cur), 16 - (n), 17 - (n), 18 - (n), 19 - (n), \
    20 - (n), 21 - (n), 22 - (n), 23 - (n), 24 - (n), 25 - (n), 26 - (n), 27 - (n), 28 - (n), 29 - (n), 30 - (n), 31 - (n))
#else
#define SG_V_PREV(prev, cur, n) __builtin_shuffle((prev), (cur), (sg_u8x16){ 16 - (n), 17 - (n), 18 - (n), 19 - (n), \
    20 - (n), 21 - (n), 22 - (n), 23 - (n), 24 - (n), 25 - (n), 26 - (n), 27 - (n), 28 - (n), 29 - (n), 30 - (n), 31 - (n) })
#endif
/* The bits of the errors: 1 a lead byte without its continuation, 2 a continuation after ASCII,
   4 an overlong form of three bytes, 8 a code point past U+10FFFF, 16 a surrogate, 32 an
   overlong form of two bytes, 64 past U+10FFFF or overlong in four bytes, 128 two continuations
   where the byte before them is not a lead of three or four. */
static const uint8_t sg_utf8_t1h[16] = { 2, 2, 2, 2, 2, 2, 2, 2, 128, 128, 128, 128, 33, 1, 21, 73 };
static const uint8_t sg_utf8_t1l[16] = { 231, 163, 131, 131, 139, 203, 203, 203, 203, 203, 203, 203, 203, 219, 203, 203 };
static const uint8_t sg_utf8_t2h[16] = { 1, 1, 1, 1, 1, 1, 1, 1, 230, 174, 186, 186, 1, 1, 1, 1 };
/* The lead bytes that, last in a vector, still want a continuation: above these values. */
static const uint8_t sg_utf8_last[16] = { 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 239, 223, 191 };
/* The errors of the sixteen bytes `cur`, with `prev` the sixteen before them; none gives zero. */
static inline SG_UTF8_TARGET sg_u8x16 sg_utf8_errors(sg_u8x16 cur, sg_u8x16 prev) {
    sg_u8x16 low = sg_v_splat(0x0F);
    sg_u8x16 prev1 = SG_V_PREV(prev, cur, 1);
    sg_u8x16 found = sg_v_lookup(sg_v_load(sg_utf8_t1h), prev1 >> 4) & sg_v_lookup(sg_v_load(sg_utf8_t1l), prev1 & low)
        & sg_v_lookup(sg_v_load(sg_utf8_t2h), cur >> 4);
    sg_u8x16 third = sg_v_subs(SG_V_PREV(prev, cur, 2), sg_v_splat(0xE0 - 0x80));
    sg_u8x16 fourth = sg_v_subs(SG_V_PREV(prev, cur, 3), sg_v_splat(0xF0 - 0x80));
    return ((third | fourth) & sg_v_splat(0x80)) ^ found;
}
/* All of the bytes when they are UTF-8; otherwise the start of a character from which the
   bytes, read one by one, reach the first that is not. The bytes before `at` are ASCII, and at
   least sixteen follow it. ASCII is passed sixty-four, then sixteen bytes at a time; from the
   first vector past it every vector is checked, with the one before it. The last sixteen bytes
   are a vector too, over bytes already checked if they must be, so no byte is read one by one
   when the bytes are text. Where a vector holds an error, the bytes are read from the start of
   the character that those before it may have left unfinished. */
static SG_UTF8_TARGET int64_t sg_utf8_vector(const uint8_t* b, int64_t len, int64_t at) {
    while (at + 64 <= len && sg_v_ascii(sg_v_load(b + at) | sg_v_load(b + at + 16) | sg_v_load(b + at + 32) | sg_v_load(b + at + 48))) at += 64;
    while (at + 16 <= len && sg_v_ascii(sg_v_load(b + at))) at += 16;
    if (len - at < 16) return sg_v_ascii(sg_v_load(b + len - 16)) ? len : at;
    sg_u8x16 prev = sg_v_splat(0), wanting = sg_v_splat(0), last = sg_v_load(sg_utf8_last);
    bool bad = false;
    while (at + 64 <= len) {
        sg_u8x16 v0 = sg_v_load(b + at), v1 = sg_v_load(b + at + 16), v2 = sg_v_load(b + at + 32), v3 = sg_v_load(b + at + 48);
        if (sg_v_ascii(v0 | v1 | v2 | v3)) {
            if (sg_v_any(wanting)) { bad = true; break; }
        } else {
            sg_u8x16 errors = sg_utf8_errors(v0, prev) | sg_utf8_errors(v1, v0) | sg_utf8_errors(v2, v1) | sg_utf8_errors(v3, v2);
            if (sg_v_any(errors)) { bad = true; break; }
            wanting = sg_v_subs(v3, last);
        }
        prev = v3;
        at += 64;
    }
    while (!bad && at + 16 <= len) {
        sg_u8x16 v = sg_v_load(b + at);
        if (sg_v_any(sg_utf8_errors(v, prev))) { bad = true; break; }
        wanting = sg_v_subs(v, last);
        prev = v;
        at += 16;
    }
    if (!bad && at < len) {
        /* The last sixteen bytes, and the sixteen before them: when these start before the
           bytes, the first bytes moved to their end, with zero in place of what is not there (a
           lookup past 15 gives zero). */
        sg_u8x16 before;
        if (len >= 32) before = sg_v_load(b + len - 32);
        else before = sg_v_lookup(sg_v_load(b), (sg_u8x16){ 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 } + sg_v_splat((uint8_t)(len - 32)));
        sg_u8x16 v = sg_v_load(b + len - 16);
        bad = sg_v_any(sg_utf8_errors(v, before));
        wanting = sg_v_subs(v, last);
    }
    if (!bad && !sg_v_any(wanting)) return len;
    int64_t start = at;
    for (int k = 0; k < 3 && start > 0 && (b[start - 1] & 0xC0) == 0x80; k++) start--;
    if (start > 0 && b[start - 1] >= 0xC0) start--;
    return start;
}
#ifdef SG_UTF8_ASK
#include <cpuid.h>
/* 1 when the processor has SSSE3, 2 when it has not, 0 before it is asked. */
static int sg_utf8_ssse3 = 0;
static int sg_utf8_ask(void) {
    unsigned a = 0, b = 0, c = 0, d = 0;
    int found = __get_cpuid(1, &a, &b, &c, &d) && ((c >> 9) & 1) ? 1 : 2;
    __atomic_store_n(&sg_utf8_ssse3, found, __ATOMIC_RELAXED);
    return found;
}
#endif
#endif

/* `sg_utf8_valid` from `at`, before which the bytes are ASCII: in vectors when at least sixteen
   bytes are left and the processor has the instructions, otherwise one by one. Kept out of line,
   so that the short way of `sg_utf8_valid` stays small where it is called. */
__attribute__((noinline)) static int64_t sg_utf8_rest(const uint8_t* b, int64_t len, int64_t at) {
#ifdef SG_UTF8_VECTOR
    if (len - at >= 16) {
#ifdef SG_UTF8_ASK
        int ssse3 = __atomic_load_n(&sg_utf8_ssse3, __ATOMIC_RELAXED);
        if (!ssse3) ssse3 = sg_utf8_ask();
        if (ssse3 == 1)
#endif
        {
            int64_t start = sg_utf8_vector(b, len, at);
            return start == len ? len : sg_utf8_from(b, len, start);
        }
    }
#endif
    return sg_utf8_from(b, len, at);
}
static inline uint64_t sg_word_at(const uint8_t* p) { uint64_t w; memcpy(&w, p, 8); return w; }
static inline uint64_t sg_words_at(const uint8_t* p) { return sg_word_at(p) | sg_word_at(p + 8) | sg_word_at(p + 16) | sg_word_at(p + 24); }
/* How many of the bytes, from the first, are whole characters of UTF-8 (see `sg_utf8_from`).
   Up to 128 bytes are first looked at as words of eight, the first and the last half of them,
   which may overlap, without a loop: when they are ASCII nothing is called. */
static inline int64_t sg_utf8_valid(const uint8_t* b, int64_t len) {
    uint64_t w;
    if (len > 128) return sg_utf8_rest(b, len, 0);
    if (len >= 64) w = sg_words_at(b) | sg_words_at(b + 32) | sg_words_at(b + len - 64) | sg_words_at(b + len - 32);
    else if (len >= 32) w = sg_words_at(b) | sg_words_at(b + len - 32);
    else if (len >= 16) w = sg_word_at(b) | sg_word_at(b + 8) | sg_word_at(b + len - 16) | sg_word_at(b + len - 8);
    else if (len >= 8) w = sg_word_at(b) | sg_word_at(b + len - 8);
    else {
        int64_t at = 0;
        while (at < len && b[at] < 0x80) at++;
        return at == len ? len : sg_utf8_from(b, len, at);
    }
    return (w & 0x8080808080808080ULL) ? sg_utf8_rest(b, len, 0) : len;
}
/* Where the first byte lies that is not part of valid UTF-8, or -1 when the bytes are text. */
static inline int64_t sg_utf8_bad(const uint8_t* bytes, int64_t len) {
    int64_t valid = sg_utf8_valid(bytes, len);
    return valid == len ? -1 : valid;
}
/* The character at `at` of bytes that may not be UTF-8 and its length, or 0 when the byte there
   starts no character. With `halves`, a half of a pair of UTF-16 alone (U+D800 to U+DFFF, three
   bytes from `ED A0 80`) is a character too, as WTF-8 writes it. */
static inline int sg_utf8_step(const uint8_t* p, int64_t n, int64_t at, uint32_t* out, bool halves) {
    uint8_t b = p[at];
    if (b < 0x80) { *out = b; return 1; }
    int k; uint32_t c, least;
    if (b >= 0xC2 && b <= 0xDF) { k = 2; c = b & 0x1F; least = 0x80; }
    else if (b >= 0xE0 && b <= 0xEF) { k = 3; c = b & 0x0F; least = 0x800; }
    else if (b >= 0xF0 && b <= 0xF4) { k = 4; c = b & 0x07; least = 0x10000; }
    else return 0;
    if (at + k > n) return 0;
    for (int i = 1; i < k; i++) {
        uint8_t t = p[at + i];
        if ((t & 0xC0) != 0x80) return 0;
        c = (c << 6) | (t & 0x3F);
    }
    if (c < least || c > 0x10FFFF || (!halves && c >= 0xD800 && c < 0xE000)) return 0;
    *out = c;
    return k;
}
/* A name of the system as text (choice 1950): a byte that is not part of UTF-8, and each byte of
   a character from U+10FF80 to U+10FFFF, stands as the character U+10FF00 + the byte, which
   `sg_name_unescape` gives back. NULL when the name is text as it is; otherwise a block of its
   own, ended by a zero byte, and its length in `*len`. */
static uint8_t* sg_name_escape(const uint8_t* p, int64_t n, int64_t* len) {
    int64_t extra = 0;
    bool any = false;
    for (int64_t at = 0; at < n;) {
        uint32_t c;
        int k = sg_utf8_step(p, n, at, &c, false);
        if (k == 0) { extra += 3; any = true; at += 1; }
        else if (c >= 0x10FF80) { extra += 12; any = true; at += k; }
        else at += k;
    }
    if (!any) return NULL;
    uint8_t* out = malloc((size_t)(n + extra) + 1);
    if (!out) abort();
    int64_t o = 0;
    for (int64_t at = 0; at < n;) {
        uint32_t c;
        int k = sg_utf8_step(p, n, at, &c, false);
        if (k != 0 && c < 0x10FF80) {
            memcpy(out + o, p + at, (size_t)k);
            o += k;
            at += k;
            continue;
        }
        int m = k == 0 ? 1 : k;
        for (int i = 0; i < m; i++) {
            uint32_t e = 0x10FF00u + p[at + i];
            out[o++] = 0xF4;
            out[o++] = (uint8_t)(0x80 | ((e >> 12) & 0x3F));
            out[o++] = (uint8_t)(0x80 | ((e >> 6) & 0x3F));
            out[o++] = (uint8_t)(0x80 | (e & 0x3F));
        }
        at += m;
    }
    out[o] = 0;
    *len = o;
    return out;
}
/* The bytes the system is given for a name, into `out`, which holds `n`: each character from
   U+10FF80 to U+10FFFF is the byte it stands for, the rest is as it is. */
static int64_t sg_name_unescape(const uint8_t* p, int64_t n, uint8_t* out) {
    int64_t o = 0;
    for (int64_t at = 0; at < n;) {
        if (p[at] == 0xF4 && at + 3 < n && p[at + 1] == 0x8F && (p[at + 2] & 0xFE) == 0xBE) {
            out[o++] = (uint8_t)(0x80 | ((p[at + 2] & 1) << 6) | (p[at + 3] & 0x3F));
            at += 4;
            continue;
        }
        out[o++] = p[at++];
    }
    return o;
}
/* Bytes of the system made a text: the block is kept when it is text as it is, and otherwise
   given back for the escaped one (`sg_name_escape`). The block is `malloc`'s, ended by a zero. */
static void sg_name_own(uint8_t** bytes, int64_t* len) {
    int64_t n;
    uint8_t* escaped = sg_name_escape(*bytes, *len, &n);
    if (!escaped) return;
    free(*bytes);
    *bytes = escaped;
    *len = n;
}
SG_COLD static _Noreturn void sg_panicf(const char* loc, const char* format, ...);
/* Set by the program of tests: there `exit` fails the test, as in the interpreter. */
static bool sg_in_tests = false;
/* `exit(code)`: what was printed goes out, and nothing is freed: the system takes it all. */
static _Noreturn void sg_exit(uint8_t code, const char* loc) {
    if (sg_in_tests) sg_panicf(loc, "`exit(%d)` in a test: a test cannot end the program", (int)code);
    sg_out_flush();
    exit(code);
}
SG_COLD static _Noreturn void sg_panicf(const char* loc, const char* format, ...) {
    va_list args;
    va_start(args, format);
    SG_PANIC_START();
    fputs("panic: ", stderr);
    vfprintf(stderr, format, args);
    va_end(args);
    fputc('\n', stderr);
    sg_die(loc);
}
/* Two borrows of items of one list, array or window that must not share an item (choices
   2011-2015): the first item and the end of each, counted in the place. Where the two ends are
   one value (`xs[..k]` beside `xs[k..]`), the compiler of C sees that nothing is shared and
   leaves the test out. */
SG_COLD static _Noreturn void sg_apart_panic(int64_t first, int64_t end, const char* head, const char* tail, const char* loc) {
    if (end - first == 1) sg_panicf(loc, "%sitem %lld%s", head, (long long)first, tail);
    sg_panicf(loc, "%sitems %lld..%lld%s", head, (long long)first, (long long)end, tail);
}
static inline void sg_apart(int64_t a0, int64_t a1, int64_t b0, int64_t b1, const char* head, const char* tail, const char* loc) {
    int64_t first = a0 > b0 ? a0 : b0, end = a1 < b1 ? a1 : b1;
    if (__builtin_expect(first < end, 0)) sg_apart_panic(first, end, head, tail, loc);
}
/* A value given to a bit field in a debug build: it must fit the bits (a release build keeps
   the lowest of them, as C does). */
static inline int64_t sg_bits_s(int64_t v, int width, const char* loc) {
    int64_t high = (int64_t)(((uint64_t)1 << (width - 1)) - 1), low = -high - 1;
    if (v < low || v > high) sg_panicf(loc, "%lld does not fit in a bit field of %d bit(s), which holds %lld to %lld", (long long)v, width, (long long)low, (long long)high);
    return v;
}
static inline uint64_t sg_bits_u(uint64_t v, int width, const char* loc) {
    uint64_t high = width == 64 ? UINT64_MAX : ((uint64_t)1 << width) - 1;
    if (v > high) sg_panicf(loc, "%llu does not fit in a bit field of %d bit(s), which holds 0 to %llu", (unsigned long long)v, width, (unsigned long long)high);
    return v;
}
/* The random bytes of the system: `arc4random_buf` on macOS and the BSDs, `getrandom` on Linux,
   which waits only until the system has gathered enough at boot and then never fails short of a
   broken system. If it ever did, the program ends rather than go on with bytes someone could
   guess. */
SG_COLD static _Noreturn void sg_no_entropy(const char* loc) {
    SG_PANIC_START();
    fputs("panic: the system gave no random bytes\n", stderr);
    sg_die(loc);
}
static void sg_entropy(uint8_t* p, int64_t n, const char* loc) {
#if SG_FREESTANDING
    /* Without a system there is none to ask; what needs it is refused when it is built. */
    (void)p;
    (void)n;
    sg_no_entropy(loc);
#elif defined(__APPLE__) || defined(__FreeBSD__) || defined(__OpenBSD__) || defined(__NetBSD__)
    (void)loc;
    arc4random_buf(p, (size_t)n);
#elif defined(_WIN32)
    /* `ProcessPrng`, as Rust reads it: its library has no import library in the SDK, so it is
       loaded from the folder of the system, once. It never fails. */
    typedef BOOL (WINAPI *sg_prng_fn)(PUCHAR, SIZE_T);
    static sg_prng_fn prng = NULL;
    sg_prng_fn found = __atomic_load_n(&prng, __ATOMIC_ACQUIRE);
    if (!found) {
        HMODULE lib = LoadLibraryExW(L"bcryptprimitives.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
        found = lib ? (sg_prng_fn)(void (*)(void))GetProcAddress(lib, "ProcessPrng") : NULL;
        if (!found) sg_no_entropy(loc);
        __atomic_store_n(&prng, found, __ATOMIC_RELEASE);
    }
    (void)loc;
    found(p, (SIZE_T)n);
#else
    while (n > 0) {
        ssize_t got = getrandom(p, (size_t)n, 0);
        if (got > 0) {
            p += got;
            n -= got;
        } else if (!(got < 0 && errno == EINTR)) {
            sg_no_entropy(loc);
        }
    }
#endif
}
/* Hash tables. The hash is SipHash-1-3 with a key drawn when the program starts, so that
   nobody who chooses the keys can make them all land in one place. */
static uint64_t sg_seed[2];
static void sg_seed_init(void) {
    sg_entropy((uint8_t*)sg_seed, sizeof sg_seed, "  when the program started\n");
}
#define SG_ROTL(x, b) (((x) << (b)) | ((x) >> (64 - (b))))
#define SG_SIPROUND \
    v0 += v1; v1 = SG_ROTL(v1, 13); v1 ^= v0; v0 = SG_ROTL(v0, 32); \
    v2 += v3; v3 = SG_ROTL(v3, 16); v3 ^= v2; \
    v0 += v3; v3 = SG_ROTL(v3, 21); v3 ^= v0; \
    v2 += v1; v1 = SG_ROTL(v1, 17); v1 ^= v2; v2 = SG_ROTL(v2, 32);
/* `h`: the hash of what came before, for a key made of several parts. */
static uint64_t sg_hash_bytes(uint64_t h, const uint8_t* data, int64_t len) {
    uint64_t k0 = sg_seed[0] ^ h, k1 = sg_seed[1] ^ SG_ROTL(h, 32);
    uint64_t v0 = k0 ^ 0x736f6d6570736575ULL, v1 = k1 ^ 0x646f72616e646f6dULL, v2 = k0 ^ 0x6c7967656e657261ULL, v3 = k1 ^ 0x7465646279746573ULL;
    int64_t whole = len & ~(int64_t)7;
    for (int64_t i = 0; i < whole; i += 8) {
        uint64_t m;
        memcpy(&m, data + i, 8);
        v3 ^= m; SG_SIPROUND v0 ^= m;
    }
    uint64_t last = (uint64_t)len << 56;
    for (int64_t i = whole; i < len; i++) last |= (uint64_t)data[i] << (8 * (i - whole));
    v3 ^= last; SG_SIPROUND v0 ^= last;
    v2 ^= 0xff;
    SG_SIPROUND SG_SIPROUND SG_SIPROUND
    return v0 ^ v1 ^ v2 ^ v3;
}
static inline uint64_t sg_hash_word(uint64_t h, uint64_t word) {
    uint64_t k0 = sg_seed[0] ^ h, k1 = sg_seed[1] ^ SG_ROTL(h, 32);
    uint64_t v0 = k0 ^ 0x736f6d6570736575ULL, v1 = k1 ^ 0x646f72616e646f6dULL, v2 = k0 ^ 0x6c7967656e657261ULL, v3 = k1 ^ 0x7465646279746573ULL;
    v3 ^= word; SG_SIPROUND v0 ^= word;
    uint64_t last = (uint64_t)8 << 56;
    v3 ^= last; SG_SIPROUND v0 ^= last;
    v2 ^= 0xff;
    SG_SIPROUND SG_SIPROUND SG_SIPROUND
    return v0 ^ v1 ^ v2 ^ v3;
}
/* The hash of a key of a fixed size (an integer, a `bool`, a `char`, the variant of an enum that
   carries nothing): the key and the first seed multiplied by the second seed, and the two halves of
   the product folded together, as foldhash, hashbrown's own, and wyhash do (choice 1893). The seeds
   are drawn when the program starts, so the hashes are not known outside it; text and lists keep
   SipHash-1-3. */
static inline uint64_t sg_hash_fixed(uint64_t word) {
    unsigned __int128 product = (unsigned __int128)(word ^ sg_seed[0]) * (sg_seed[1] | 1);
    return (uint64_t)product ^ (uint64_t)(product >> 64);
}
/* The control bytes of a hash table (choice 1882), looked at eight at a time: a byte is the top
   seven bits of a key's hash where an entry is, `SG_EMPTY` where none ever was since the table was
   made, `SG_GONE` where one was taken out. */
#define SG_EMPTY 0xFF
#define SG_GONE 0x80
#define SG_BYTES_LO 0x0101010101010101ULL
#define SG_BYTES_HI 0x8080808080808080ULL
#define SG_BYTES_7F 0x7F7F7F7F7F7F7F7FULL
static inline uint64_t sg_ctrl_at(const uint8_t* ctrl) {
    uint64_t group;
    memcpy(&group, ctrl, 8);
#if defined(__BYTE_ORDER__) && __BYTE_ORDER__ == __ORDER_BIG_ENDIAN__
    group = __builtin_bswap64(group);
#endif
    return group;
}
/* The top bit of each byte that is `tag`, exactly: a byte matched by mistake would send the search
   to a slot that holds no entry. */
static inline uint64_t sg_ctrl_tag(uint64_t group, uint8_t tag) {
    uint64_t x = group ^ (SG_BYTES_LO * tag);
    return ~(((x & SG_BYTES_7F) + SG_BYTES_7F) | x | SG_BYTES_7F);
}
static inline uint64_t sg_ctrl_empty(uint64_t group) { return group & (group << 1) & SG_BYTES_HI; }
static inline uint64_t sg_ctrl_open(uint64_t group) { return group & SG_BYTES_HI; }
static inline int sg_ctrl_first(uint64_t bits) { return __builtin_ctzll(bits) >> 3; }
/* A list that is full gets room for twice as many items. */
/* Items aligned beyond what `malloc` gives are moved to a new block; the others grow in place
   when they can. */
static void* sg_realloc(void* items, int64_t cap, int64_t room, size_t size, size_t align) {
    if (align <= 16) return realloc(items, (size_t)room * size);
    void* grown = sg_alloc((size_t)room * size, align);
    if (grown && items) memcpy(grown, items, (size_t)cap * size);
    if (grown) sg_aligned_free(items);
    return grown;
}
static void* sg_grow(void* items, int64_t* cap, size_t size, size_t align) {
    int64_t room = *cap ? *cap * 2 : 4;
    void* grown = sg_realloc(items, *cap, room, size, align);
    if (!grown) abort();
    *cap = room;
    return grown;
}
/* Room for at least `need` items: twice as many as there was room for, or `need` if that is
   more, so that adding many items one call at a time still grows the block only now and then. */
static void* sg_reserve(void* items, int64_t* cap, int64_t need, size_t size, size_t align) {
    int64_t room = *cap ? *cap * 2 : 4;
    if (room < need) room = need;
    if ((uint64_t)room > PTRDIFF_MAX / size) abort();
    void* grown = sg_realloc(items, *cap, room, size, align);
    if (!grown) abort();
    *cap = room;
    return grown;
}
static sg_string sg_join(sg_str separator, const sg_string* items, int64_t count) {
    int64_t len = 0;
    for (int64_t i = 0; i < count; i++) len += items[i].len + (i ? separator.len : 0);
    if (len == 0) return SG_LIT("", 0);
    uint8_t* bytes = malloc((size_t)len);
    if (!bytes) abort();
    uint8_t* at = bytes;
    for (int64_t i = 0; i < count; i++) {
        if (i && separator.len) { memcpy(at, separator.ptr, (size_t)separator.len); at += separator.len; }
        if (items[i].len) { memcpy(at, items[i].ptr, (size_t)items[i].len); at += items[i].len; }
    }
    return (sg_string){ bytes, len, len };
}
/* Text that is put together piece by piece: what a `Formatter` writes into. Room for `count`
   more bytes: the block doubles (at least 32 bytes), and a text with no block of its own (a
   constant in the program) is copied out first. */
static void sg_room(sg_string* out, int64_t count) {
    if (out->len + count <= out->cap) return;
    int64_t room = out->cap ? out->cap * 2 : 32;
    while (room < out->len + count) room *= 2;
    uint8_t* grown = out->cap ? realloc(out->ptr, (size_t)room) : malloc((size_t)room);
    if (!grown) abort();
    if (!out->cap && out->len) memcpy(grown, out->ptr, (size_t)out->len);
    out->ptr = grown;
    out->cap = room;
}
static void sg_put(sg_string* out, const void* bytes, int64_t count) {
    if (count <= 0) return;
    sg_room(out, count);
    memcpy(out->ptr + out->len, bytes, (size_t)count);
    out->len += count;
}
/* `string.withCapacity(n)`: an empty text with room for `n` bytes; none is taken for 0. */
SG_COLD static _Noreturn void sg_capacity_bad(int64_t n, const char* loc) {
    SG_PANIC_START();
    if (n < 0) fprintf(stderr, "panic: the capacity of a text cannot be negative: %lld\n", (long long)n);
    else fprintf(stderr, "panic: there is no memory for a text of %lld bytes\n", (long long)n);
    sg_die(loc);
}
static sg_string sg_with_capacity(int64_t n, const char* loc) {
    if (__builtin_expect(n < 0, 0)) sg_capacity_bad(n, loc);
    if (n == 0) return (sg_string){ (uint8_t*)"", 0, 0 };
    uint8_t* bytes = malloc((size_t)n);
    if (!bytes) sg_capacity_bad(n, loc);
    return (sg_string){ bytes, 0, n };
}
static void sg_puts(sg_string* out, const char* text) { sg_put(out, text, (int64_t)strlen(text)); }
/* The lines the code SG writes: `print`, `printError`, `panic`, `$"..."`, `f.write(...)`. Their
   formats hold only what that code puts in them: `%lld`, `%llu`, `%llx` and `%llX`, with the
   digits they have at least (`%.4llx`), `%s` (`true`, `false`), `%.*s` (a text: its length as an
   `int64_t`, then its bytes, the byte 0 among them), each with a width (`%8lld`, `%-10.*s`)
   counted in characters, and `%%`. Each piece goes to `put` as bytes
   with their length, where C's `printf` would stop a text at its byte 0 and count in `int`
   (choice 1336). */
typedef void (*sg_sink)(void* to, const char* bytes, int64_t n);
static void sg_repeat_put(sg_sink put, void* to, char c, int64_t n) {
    char run[16];
    memset(run, c, sizeof run);
    for (; n > 0; n -= 16) put(to, run, n < 16 ? n : 16);
}
static void sg_vlines(sg_sink put, void* to, const char* format, va_list args) {
    const char* f = format;
    while (*f) {
        const char* plain = f;
        while (*f && *f != '%') f++;
        if (f > plain) put(to, plain, f - plain);
        if (!*f) break;
        f++;
        if (*f == '%') { put(to, "%", 1); f++; continue; }
        bool left = *f == '-';
        if (left) f++;
        int64_t width = 0, shown = 0, len = 0, least = 0;
        while (*f >= '0' && *f <= '9') width = width * 10 + (*f++ - '0');
        if (f[0] == '.' && f[1] >= '0' && f[1] <= '9') {
            f++;
            while (*f >= '0' && *f <= '9') least = least * 10 + (*f++ - '0');
        }
        char digits[24];
        bool negative = false;
        const char* text = digits;
        if (f[0] == '.' && f[1] == '*' && f[2] == 's') {
            len = va_arg(args, int64_t);
            text = va_arg(args, const char*);
            f += 3;
            if (width) for (int64_t i = 0; i < len; i++) shown += ((unsigned char)text[i] & 0xC0) != 0x80;
        } else if (f[0] == 's') {
            text = va_arg(args, const char*);
            len = shown = (int64_t)strlen(text);
            f++;
        } else if (f[0] == 'l' && f[1] == 'l' && (f[2] == 'd' || f[2] == 'u' || f[2] == 'x' || f[2] == 'X')) {
            unsigned long long u;
            if (f[2] == 'd') {
                long long v = va_arg(args, long long);
                negative = v < 0;
                u = negative ? 0ULL - (unsigned long long)v : (unsigned long long)v;
            } else {
                u = va_arg(args, unsigned long long);
            }
            unsigned base = f[2] == 'x' || f[2] == 'X' ? 16 : 10;
            const char* figures = f[2] == 'X' ? "0123456789ABCDEF" : "0123456789abcdef";
            char* at = digits + sizeof digits;
            do { *--at = figures[u % base]; u /= base; } while (u);
            text = at;
            len = digits + sizeof digits - at;
            least = least > len ? least - len : 0;
            shown = negative + least + len;
            f += 3;
        } else {
            /* Never: the code SG writes puts nothing else in a format. */
            abort();
        }
        if (!left && width > shown) sg_repeat_put(put, to, ' ', width - shown);
        if (negative) put(to, "-", 1);
        sg_repeat_put(put, to, '0', least);
        put(to, text, len);
        if (left && width > shown) sg_repeat_put(put, to, ' ', width - shown);
    }
}
static void sg_sink_count(void* to, const char* bytes, int64_t n) { (void)bytes; *(int64_t*)to += n; }
static void sg_sink_text(void* to, const char* bytes, int64_t n) { sg_put((sg_string*)to, bytes, n); }
/* `f.write($"...")`: the line at the end of the text. */
static void sg_putf(sg_string* out, const char* format, ...) {
    va_list args;
    va_start(args, format);
    sg_vlines(sg_sink_text, out, format, args);
    va_end(args);
}
/* The bytes a line takes, written nowhere: a `$"..."` with a width inside another is measured
   before it is written into the scratch block, so the block grows once, before its values are
   read again (choice 2342). */
static int64_t sg_measuref(const char* format, ...) {
    va_list args;
    va_start(args, format);
    int64_t n = 0;
    sg_vlines(sg_sink_count, &n, format, args);
    va_end(args);
    return n;
}
/* `$"...".toString()`: a new text of the bytes it needs, measured first. */
static sg_string sg_format(const char* format, ...) {
    va_list count, write;
    va_start(count, format);
    va_copy(write, count);
    int64_t n = 0;
    sg_vlines(sg_sink_count, &n, format, count);
    va_end(count);
    if (n == 0) { va_end(write); return SG_LIT("", 0); }
    sg_string text = { malloc((size_t)n), 0, n };
    if (!text.ptr) abort();
    sg_vlines(sg_sink_text, &text, format, write);
    va_end(write);
    return text;
}
/* `$"{a}/{b}".toString()` of texts alone: their bytes copied one after another into a text of
   their length, with no format to read. */
static sg_string sg_concat(int n, const sg_str* parts) {
    int64_t total = 0;
    for (int i = 0; i < n; i++) total += parts[i].len;
    if (total == 0) return SG_LIT("", 0);
    sg_string text = { malloc((size_t)total), 0, total };
    if (!text.ptr) abort();
    for (int i = 0; i < n; i++) {
        if (parts[i].len > 0) memcpy(text.ptr + text.len, parts[i].ptr, (size_t)parts[i].len);
        text.len += parts[i].len;
    }
    return text;
}
/* A line into a stream, gathered whole before it is written (on the stack while it is short), so
   that it is one write of the system: lines that several programs write into one file at once
   (`Log` into an appended file) do not mix. Where several threads run, the stream is held for
   the whole line. With no memory for a long line, it is written as it comes. */
typedef struct { FILE* f; int64_t n, cap; char* p; char b[512]; } sg_file_sink;
static void sg_sink_start(sg_file_sink* s, FILE* f) {
    s->f = f;
    s->n = 0;
    s->cap = (int64_t)sizeof s->b;
    s->p = s->b;
}
static void sg_sink_file(void* to, const char* bytes, int64_t n) {
    sg_file_sink* s = (sg_file_sink*)to;
    if (s->n + n > s->cap) {
        int64_t cap = s->cap;
        while (cap < s->n + n) cap *= 2;
        char* p = s->p == s->b ? malloc((size_t)cap) : realloc(s->p, (size_t)cap);
        if (!p) {
            if (s->n) fwrite(s->p, 1, (size_t)s->n, s->f);
            fwrite(bytes, 1, (size_t)n, s->f);
            s->n = 0;
            return;
        }
        if (s->p == s->b) memcpy(p, s->b, (size_t)s->n);
        s->p = p;
        s->cap = cap;
    }
    memcpy(s->p + s->n, bytes, (size_t)n);
    s->n += n;
}
static void sg_sink_end(sg_file_sink* s) {
    if (s->n) fwrite(s->p, 1, (size_t)s->n, s->f);
    if (s->p != s->b) free(s->p);
}
/* The characters a reader does not see, or that drive the terminal or turn the text around
   them, as ranges (first, last): C0, DEL and C1, the characters of format, the separators of
   lines and paragraphs, the fillers that show nothing. The same numbers as
   `UnicodeHiddenRanges` of `std/unicode.sg` and `HIDDEN` of `plain.rs`, where a test holds the
   lists together. */
static const uint32_t sg_hidden[] = {
    0x0000, 0x001F, 0x007F, 0x009F, 0x00AD, 0x00AD, 0x034F, 0x034F, 0x0600, 0x0605,
    0x061C, 0x061C, 0x06DD, 0x06DD, 0x070F, 0x070F, 0x0890, 0x0891, 0x08E2, 0x08E2,
    0x115F, 0x1160, 0x17B4, 0x17B5, 0x180B, 0x180F, 0x200B, 0x200F, 0x2028, 0x202E,
    0x2060, 0x206F, 0x3164, 0x3164, 0xFEFF, 0xFEFF, 0xFFA0, 0xFFA0, 0xFFF0, 0xFFFB,
    0x110BD, 0x110BD, 0x110CD, 0x110CD, 0x13430, 0x1343F, 0x1BCA0, 0x1BCA3, 0x1D173, 0x1D17A,
    0xE0000, 0xE0FFF
};
static bool sg_hides(uint32_t code) {
    if (code < 0x80) return code < 32 || code == 127;
    size_t low = 0, high = sizeof sg_hidden / sizeof sg_hidden[0] / 2;
    /* Under U+0800, where most alphabets of two bytes lie, the few ranges are gone through in
       order. */
    if (code < 0x800) {
        for (size_t i = 0; i < high; i++) {
            if (code < sg_hidden[2 * i]) return false;
            if (code <= sg_hidden[2 * i + 1]) return true;
        }
        return false;
    }
    /* The ranges are in order and apart: the last that starts at or before `code` is found by
       halving, and holds it or none does. */
    while (high - low > 1) {
        size_t middle = (low + high) / 2;
        if (code < sg_hidden[2 * middle]) high = middle;
        else low = middle;
    }
    return code >= sg_hidden[2 * low] && code <= sg_hidden[2 * low + 1];
}
/* Text of the program's or from outside as the run time writes it for a person (the message of a
   panic, the error `main` ended with, a path an `IoError` names): what `sg_hides` says of is
   written by its code as a text of the language writes it (`\u{1b}`; `\n`, `\r` and `\t` by
   their letter), so that nothing of it clears the screen, names the window or moves back over a
   line already written, as `plain.rs` does it for the interpreter. With `lines`, the ends of
   lines and the tabs stay, since a message may have several lines, and what follows the end of
   a line that a value held is written four spaces in (`plain::DEEP`): deeper than a note or a
   place of the run time's own, so no text put in a message reads as one, or as a line that
   starts where `panic:` and the lines of `Log` start. What is written from the format itself
   (`lit` to `lit_end`; none for a message that is the program's whole) is the run time's own,
   and the end of a line there ends the message. A byte that is not UTF-8, which only unsafe
   code can put in a text, is written `\x9b`. What comes in one call is whole characters. */
typedef struct { sg_sink put; void* to; bool lines; const char* lit; const char* lit_end; bool after_end; } sg_plain_sink;
static void sg_sink_plain(void* to, const char* bytes, int64_t n) {
    sg_plain_sink* s = (sg_plain_sink*)to;
    const uint8_t* b = (const uint8_t*)bytes;
    bool own = s->lit && bytes >= s->lit && bytes < s->lit_end;
    int64_t from = 0, i = 0;
    while (i < n) {
        if (s->after_end && b[i] != '\n') {
            if (i > from) s->put(s->to, bytes + from, i - from);
            s->put(s->to, "    ", 4);
            s->after_end = false;
            from = i;
        }
        if (b[i] >= 0x20 && b[i] < 0x7F) { i++; continue; }
        /* Most of what is written in other alphabets starts with a byte under which no such
           character lies (the ranges of `sg_hidden`): U+00C0 to U+033F and U+0380 to U+05FF,
           U+4000 to U+CFFF and U+E000 to U+EFFF, U+1F000 to U+1FFFF, and U+3000 to U+3FFF but
           for its one filler. Those are passed over
           whole, once the bytes that follow are seen to be of the character. */
        if (((b[i] >= 0xC3 && b[i] <= 0xCC) || (b[i] >= 0xCE && b[i] <= 0xD7)) && i + 1 < n && (b[i + 1] & 0xC0) == 0x80) { i += 2; continue; }
        if (((b[i] >= 0xE4 && b[i] <= 0xEC) || b[i] == 0xEE) && i + 2 < n && (b[i + 1] & 0xC0) == 0x80 && (b[i + 2] & 0xC0) == 0x80) { i += 3; continue; }
        /* U+3000 to U+3FFF holds one, the filler U+3164 (E3 85 A4). */
        if (b[i] == 0xE3 && i + 2 < n && (b[i + 1] & 0xC0) == 0x80 && (b[i + 2] & 0xC0) == 0x80 && !(b[i + 1] == 0x85 && b[i + 2] == 0xA4)) { i += 3; continue; }
        if (b[i] == 0xF0 && i + 3 < n && b[i + 1] == 0x9F && (b[i + 2] & 0xC0) == 0x80 && (b[i + 3] & 0xC0) == 0x80) { i += 4; continue; }
        /* Any other character of two bytes or of three, well formed and not one of them. */
        if (b[i] >= 0xC2 && b[i] <= 0xDF && i + 1 < n && (b[i + 1] & 0xC0) == 0x80) {
            if (!sg_hides(((uint32_t)(b[i] & 0x1F) << 6) | (b[i + 1] & 0x3F))) { i += 2; continue; }
        } else if ((b[i] & 0xF0) == 0xE0 && i + 2 < n && (b[i + 1] & 0xC0) == 0x80 && (b[i + 2] & 0xC0) == 0x80) {
            uint32_t c = ((uint32_t)(b[i] & 0x0F) << 12) | ((uint32_t)(b[i + 1] & 0x3F) << 6) | (b[i + 2] & 0x3F);
            if (c >= 0x800 && !(c >= 0xD800 && c <= 0xDFFF) && !sg_hides(c)) { i += 3; continue; }
        }
        uint32_t code = b[i];
        int len = 1;
        bool whole = code < 0x80;
        if (!whole) {
            int more = code >= 0xF0 && code <= 0xF4 ? 3 : code >= 0xE0 && code < 0xF0 ? 2 : code >= 0xC2 && code < 0xE0 ? 1 : 0;
            uint32_t least = more == 3 ? 0x10000 : more == 2 ? 0x800 : 0x80;
            if (more && i + more < n) {
                uint32_t c = code & (0x3Fu >> more);
                int k = 1;
                while (k <= more && (b[i + k] & 0xC0) == 0x80) { c = (c << 6) | (b[i + k] & 0x3F); k++; }
                if (k > more && c >= least && c <= 0x10FFFF && !(c >= 0xD800 && c <= 0xDFFF)) { code = c; len = more + 1; whole = true; }
            }
        }
        if (s->lines && code == '\n') { s->after_end = !own; i++; continue; }
        if (whole && (!sg_hides(code) || (s->lines && code == '\t'))) { i += len; continue; }
        if (i > from) s->put(s->to, bytes + from, i - from);
        char text[16];
        int k = 2;
        text[0] = '\\';
        if (!whole) k = snprintf(text, sizeof text, "\\x%02x", (unsigned)code);
        else if (code == '\n') text[1] = 'n';
        else if (code == '\r') text[1] = 'r';
        else if (code == '\t') text[1] = 't';
        else k = snprintf(text, sizeof text, "\\u{%x}", (unsigned)code);
        s->put(s->to, text, k);
        i += len;
        from = i;
    }
    if (n > from) s->put(s->to, bytes + from, n - from);
}
/* A text in double quotes as a value shown beside others is written (`print` of a list, the
   sides of an `assert` that failed): a quote and a backslash behind a backslash, `\0`, and what
   `sg_hides` says of by its code. The interpreter writes it the same way (`plain::quoted`). */
static void sg_quoted_to(sg_sink put, void* to, sg_str s) {
    sg_plain_sink shown = { put, to, false, NULL, NULL, false };
    put(to, "\"", 1);
    int64_t from = 0;
    for (int64_t i = 0; i < s.len; i++) {
        uint8_t c = s.ptr[i];
        if (c != '"' && c != '\\' && c != 0) continue;
        if (i > from) sg_sink_plain(&shown, (const char*)s.ptr + from, i - from);
        char text[2] = { '\\', c ? (char)c : '0' };
        put(to, text, 2);
        from = i + 1;
    }
    if (s.len > from) sg_sink_plain(&shown, (const char*)s.ptr + from, s.len - from);
    put(to, "\"", 1);
}
/* `text.write` of a name from outside inside a sentence (the path of an `IoError` as text):
   every such character by its code, the end of a line too. */
static void sg_put_plain(sg_string* out, const char* bytes, int64_t n) {
    sg_plain_sink plain = { sg_sink_text, out, false, NULL, NULL, false };
    sg_sink_plain(&plain, bytes, n);
}
/* A line of `printError`. On Linux and macOS a standard error whose reader is gone ends the
   program by `SIGPIPE`, as `print` does (choice 1601), also where the signal was ignored when the
   program started; on Windows the line is lost and the program goes on. A panic, which has left
   the signal out, is not ended so (choice 1602). The line is one `fwrite`; the lines of threads
   wait for each other on a lock: on macOS an `os_unfair_lock` of the program's own, since the lock
   of C's stream waits in the kernel and four threads writing lines took half as long again
   (choice 1673); elsewhere the lock of the stream. */
#if SG_THREADS && defined(__APPLE__)
#include <os/lock.h>
static os_unfair_lock sg_err_mx = OS_UNFAIR_LOCK_INIT;
#endif
static void sg_vprint(FILE* f, bool plain, const char* format, va_list args) {
    sg_file_sink s;
    sg_plain_sink shown = { sg_sink_file, &s, true, format, format + strlen(format), false };
    sg_sink_start(&s, f);
#if SG_THREADS && defined(_WIN32)
    _lock_file(f);
#elif SG_THREADS && defined(__APPLE__)
    os_unfair_lock_lock(&sg_err_mx);
#elif SG_THREADS
    flockfile(f);
#endif
    if (plain) sg_vlines(sg_sink_plain, &shown, format, args);
    else sg_vlines(sg_sink_file, &s, format, args);
#if !SG_FREESTANDING && !defined(_WIN32)
    int kept = errno;
    errno = 0;
    sg_sink_end(&s);
    if (errno == EPIPE && ferror(f) && !__atomic_load_n(&sg_out_ended, __ATOMIC_ACQUIRE)) {
        signal(SIGPIPE, SIG_DFL);
        raise(SIGPIPE);
    }
    errno = kept;
#else
    sg_sink_end(&s);
#endif
#if SG_THREADS && defined(_WIN32)
    _unlock_file(f);
#elif SG_THREADS && defined(__APPLE__)
    os_unfair_lock_unlock(&sg_err_mx);
#elif SG_THREADS
    funlockfile(f);
#endif
}
/* `print(...)` of a line with widths, into the block of the output (`sg_out_put`), and
   `printError(...)`. A line without widths is written piece by piece where it is printed. */
#if !SG_FREESTANDING
static void sg_sink_out(void* to, const char* bytes, int64_t n) { (void)to; sg_out_put(bytes, n); }
static void sg_print(const char* format, ...) {
    va_list args;
    va_start(args, format);
    sg_out_begin();
    sg_vlines(sg_sink_out, NULL, format, args);
    sg_out_said();
    va_end(args);
}
#endif
static void sg_eprint(const char* format, ...) {
    va_list args;
    va_start(args, format);
    sg_vprint(stderr, false, format, args);
    va_end(args);
}
/* A line of the run time's own that holds text of the program or from outside: the error `main`
   ended with, a text beside a panic. Written as `sg_sink_plain` writes it. */
static void sg_etold(const char* format, ...) {
    va_list args;
    va_start(args, format);
    sg_vprint(stderr, true, format, args);
    va_end(args);
}
/* A panic of the run time's own, whose format is its words: the values in it as
   `sg_sink_plain` writes them. */
SG_COLD static _Noreturn void sg_panic_line(const char* loc, const char* format, ...) {
    va_list args;
    va_start(args, format);
    SG_PANIC_START();
    sg_file_sink s;
    sg_plain_sink shown = { sg_sink_file, &s, true, format, format + strlen(format), false };
    sg_sink_start(&s, stderr);
    sg_sink_file(&s, "panic: ", 7);
    sg_vlines(sg_sink_plain, &shown, format, args);
    va_end(args);
    sg_sink_file(&s, "\n", 1);
    sg_sink_end(&s);
    sg_die(loc);
}
/* `panic(...)`: the message is the program's whole, what it wrote and what it was given, so
   every line of it after the first stands in. */
SG_COLD static _Noreturn void sg_panic_said(const char* loc, const char* format, ...) {
    va_list args;
    va_start(args, format);
    SG_PANIC_START();
    sg_file_sink s;
    sg_plain_sink shown = { sg_sink_file, &s, true, NULL, NULL, false };
    sg_sink_start(&s, stderr);
    sg_sink_file(&s, "panic: ", 7);
    sg_vlines(sg_sink_plain, &shown, format, args);
    va_end(args);
    sg_sink_file(&s, "\n", 1);
    sg_sink_end(&s);
    sg_die(loc);
}
/* How many spaces a value of `n` bytes needs in front of it or after it to take `width`
   characters: `{name,10}`. A character is counted once, however many bytes it has. */
static int64_t sg_pad(int64_t width, const char* p, int64_t n) {
    int64_t count = 0;
    for (int64_t i = 0; i < n && count < width; i++) count += ((unsigned char)p[i] & 0xC0) != 0x80;
    return width > count ? width - count : 0;
}
/* The same for a value just written at the end of a text, from `from` on: the spaces go in
   front of it (`width` > 0) or after it. */
static void sg_pad_from(sg_string* out, int64_t from, int width) {
    int64_t fill = sg_pad(width < 0 ? -(int64_t)width : width, (const char*)out->ptr + from, out->len - from);
    if (!fill) return;
    sg_room(out, fill);
    uint8_t* at = out->ptr + from;
    if (width > 0) { memmove(at + fill, at, (size_t)(out->len - from)); memset(at, ' ', (size_t)fill); }
    else memset(out->ptr + out->len, ' ', (size_t)fill);
    out->len += fill;
}
/* `{x:b8}`: the bits of an integer, with at least `least` digits. `out` has room for 64 or
   for `least`, whichever is more. Gives how many were written. */
static int sg_binary(char* out, unsigned long long v, int least) {
    int n = v ? 64 - __builtin_clzll(v) : 1;
    if (least > n) n = least;
    for (int i = 0; i < n; i++) out[n - 1 - i] = i < 64 && (v >> i & 1) ? '1' : '0';
    return n;
}
/* A tenth of `q`, its last digit in `*digit`, divided in steps of 32 bits: a division of 128 bits
   calls the C compiler's library, which Windows does not link. */
static unsigned __int128 sg_tenth(unsigned __int128 q, int* digit) {
    unsigned __int128 out = 0;
    uint64_t rest = 0;
    for (int i = 3; i >= 0; i--) {
        uint64_t part = rest << 32 | ((uint64_t)(q >> (32 * i)) & 0xffffffffu);
        out |= (unsigned __int128)(part / 10) << (32 * i);
        rest = part % 10;
    }
    *digit = (int)rest;
    return out;
}
/* `{x:F2}`: a fractional number with `digits` digits after the point, rounded on its exact
   value to the nearest (a tie to the even digit), as Rust and `printf` round it; `NaN` and
   the infinities as `print` writes them. The value is `m` times 2 to the power `-k`
   exactly; times ten to the `digits` it is a whole number and a fraction, both held in 128
   bits, so the rounding is exact and no `snprintf` is needed (it reads its format and
   costs a sixth of a line of the table benchmark). A value too large or too small for
   that, or more than 18 digits, goes to `snprintf`. */
// `{x:e3}` and `{x:g6}`: C's `%e` and `%g`, which round the exact value; `NaN` and the
// infinities as `print` writes them, as with `F` (1892).
static int sg_printf_float(char* out, size_t room, double v, int digits, bool single, char conversion) {
    if (!isfinite(v)) return sg_shortest(out, v, single);
    char format[] = { '%', '.', '*', conversion, 0 };
    return snprintf(out, room, format, digits, v);
}

static int sg_fixed(char* out, size_t room, double v, int digits, bool single) {
    if (!isfinite(v)) return sg_shortest(out, v, single);
    if (digits <= 18 && v != 0) {
        int e;
        uint64_t m = (uint64_t)ldexp(frexp(fabs(v), &e), 53);
        int k = 53 - e;
        if (k > 0 && k <= 120) {
            static const uint64_t tens[] = { 1ULL, 10ULL, 100ULL, 1000ULL, 10000ULL, 100000ULL, 1000000ULL,
                10000000ULL, 100000000ULL, 1000000000ULL, 10000000000ULL, 100000000000ULL, 1000000000000ULL,
                10000000000000ULL, 100000000000000ULL, 1000000000000000ULL, 10000000000000000ULL,
                100000000000000000ULL, 1000000000000000000ULL };
            unsigned __int128 n = (unsigned __int128)m * tens[digits];
            unsigned __int128 q = n >> k, rest = n - (q << k), half = (unsigned __int128)1 << (k - 1);
            if (rest > half || (rest == half && (q & 1))) q++;
            char text[48];
            char* at = text + sizeof text;
            int count = 0;
            while (q > UINT64_MAX) { int digit; q = sg_tenth(q, &digit); *--at = (char)('0' + digit); count++; }
            uint64_t low = (uint64_t)q;
            do { *--at = (char)('0' + low % 10); low /= 10; count++; } while (low);
            while (count <= digits) { *--at = '0'; count++; }
            int len = 0;
            if (signbit(v)) out[len++] = '-';
            memcpy(out + len, at, (size_t)(count - digits));
            len += count - digits;
            if (digits) { out[len++] = '.'; memcpy(out + len, at + count - digits, (size_t)digits); len += digits; }
            return len;
        }
    }
    return snprintf(out, room, "%.*f", digits, v);
}
/* As `sg_out_digits`, written in place at the end of the text: the digits counted first, then
   each written once, the zeros before them by the same loop (no `memcpy` or `memset` of a few
   bytes; choice 1673). */
static void sg_put_digits(sg_string* out, unsigned long long left, bool negative, int least) {
    int count = 1;
    for (unsigned long long rest = left; rest >= 10; rest /= 10) count++;
    if (count < least) count = least;
    sg_room(out, count + negative);
    uint8_t* at = out->ptr + out->len + negative + count;
    for (int i = 0; i < count; i++) { *--at = (uint8_t)('0' + left % 10); left /= 10; }
    if (negative) *--at = '-';
    out->len += count + negative;
}
static void sg_put_int(sg_string* out, long long value) {
    sg_put_digits(out, value < 0 ? 0ULL - (unsigned long long)value : (unsigned long long)value, value < 0, 1);
}
static void sg_put_uint(sg_string* out, unsigned long long value) {
    sg_put_digits(out, value, false, 1);
}
static void sg_put_int_least(sg_string* out, long long value, int least) {
    sg_put_digits(out, value < 0 ? 0ULL - (unsigned long long)value : (unsigned long long)value, value < 0, least);
}
static void sg_put_uint_least(sg_string* out, unsigned long long value, int least) {
    sg_put_digits(out, value, false, least);
}
/* `{n:x}`, `{n:X4}`: the hex digits of `value` at the start of `at`, which has room for 20, with
   `least` of them at least (1 to 20); how many. */
static int sg_hex_digits(char* at, unsigned long long value, int least, bool upper) {
    const char* figures = upper ? "0123456789ABCDEF" : "0123456789abcdef";
    int count = 1;
    for (unsigned long long rest = value; rest >= 16; rest >>= 4) count++;
    if (count < least) count = least;
    for (int i = count - 1; i >= 0; i--) { at[i] = figures[value & 15]; value >>= 4; }
    return count;
}
static void sg_put_hex(sg_string* out, unsigned long long value, int least, bool upper) {
    char digits[20];
    sg_put(out, digits, sg_hex_digits(digits, value, least, upper));
}
static void sg_put_double(sg_string* out, double value) {
    char text[40];
    sg_put(out, text, sg_shortest(text, value, false));
}
static void sg_put_float(sg_string* out, float value) {
    char text[40];
    sg_put(out, text, sg_shortest(text, value, true));
}
/* Where a struct, an enum or a collection is written before it is printed. One block for the
   whole program, or for each thread where several run (a task gives its block back when it
   ends, see `sg_task_main`): a statement writes above what is there and gives the room back
   when it is done, so printing allocates only when a line is longer than every line before
   it. A block that one long line made larger than SG_SCRATCH_KEPT is freed as soon as nothing
   is written in it, so the program does not hold that memory until it ends. */
#if SG_THREADS
static _Thread_local sg_string sg_scratch = { (uint8_t*)"", 0, 0 };
#else
static sg_string sg_scratch = { (uint8_t*)"", 0, 0 };
#endif
#define SG_SCRATCH_KEPT 65536
#if SG_COUNT
/* Whether this thread's block is counted as kept. */
#if SG_THREADS
static _Thread_local bool sg_scratch_kept = false;
#else
static bool sg_scratch_kept = false;
#endif
#endif
/* `main` runs on a thread of its own (choice 1821), whose block for printing is let go when it ends,
   as a task's is (`sg_task_main`); on the first thread it was kept until the process ended. */
#if !SG_FREESTANDING
static void sg_main_thread_end(void) {
#if SG_THREADS
    if (sg_scratch.cap > 0) free(sg_scratch.ptr);
    sg_scratch = (sg_string){ (uint8_t*)"", 0, 0 };
#if SG_COUNT
    if (sg_scratch_kept) SG_KEPT(-1);
    sg_scratch_kept = false;
#endif
#endif
}
#endif
static inline void sg_scratch_back(int64_t to) {
    if (sg_scratch.len > to) sg_scratch.len = to;
#if SG_COUNT
    if (sg_scratch.cap > 0 && !sg_scratch_kept) { sg_scratch_kept = true; SG_KEPT(1); }
#endif
    if (__builtin_expect(sg_scratch.cap > SG_SCRATCH_KEPT, 0) && sg_scratch.len == 0) {
        free(sg_scratch.ptr);
        sg_scratch = (sg_string){ (uint8_t*)"", 0, 0 };
#if SG_COUNT
        sg_scratch_kept = false;
        SG_KEPT(-1);
#endif
    }
}
/* Text inside another value is written in quotes, so that the parts can be told apart. */
static void sg_put_quoted(sg_string* out, sg_str s) { sg_quoted_to(sg_sink_text, out, s); }
/* A character as the bytes UTF-8 gives it: one to four, written into `out`. */
static inline int sg_utf8(char* out, uint32_t c) {
    if (c < 0x80) { out[0] = (char)c; return 1; }
    if (c < 0x800) { out[0] = (char)(0xC0 | (c >> 6)); out[1] = (char)(0x80 | (c & 0x3F)); return 2; }
    if (c < 0x10000) { out[0] = (char)(0xE0 | (c >> 12)); out[1] = (char)(0x80 | ((c >> 6) & 0x3F)); out[2] = (char)(0x80 | (c & 0x3F)); return 3; }
    out[0] = (char)(0xF0 | (c >> 18)); out[1] = (char)(0x80 | ((c >> 12) & 0x3F)); out[2] = (char)(0x80 | ((c >> 6) & 0x3F)); out[3] = (char)(0x80 | (c & 0x3F));
    return 4;
}
/* A character inside another value: in single quotes, with the escapes of a character constant. */
static int sg_quote_char(char* out, uint32_t c) {
    out[0] = '\'';
    int n = 1;
    switch (c) {
    case '\'': case '\\': out[n++] = '\\'; out[n++] = (char)c; break;
    case '\n': out[n++] = '\\'; out[n++] = 'n'; break;
    case '\t': out[n++] = '\\'; out[n++] = 't'; break;
    case '\r': out[n++] = '\\'; out[n++] = 'r'; break;
    case 0: out[n++] = '\\'; out[n++] = '0'; break;
    default:
        if (sg_hides(c)) n += snprintf(out + n, 12, "\\u{%x}", (unsigned)c);
        else n += sg_utf8(out + n, c);
    }
    out[n++] = '\'';
    return n;
}
static void sg_put_quoted_char(sg_string* out, uint32_t c) { char b[16]; sg_put(out, b, sg_quote_char(b, c)); }
/* `text.write(c)` of a character: an ASCII one into room the text has is one byte, written here;
   another is written as UTF-8 straight into the room, made first when four bytes are not there. */
static inline void sg_put_char(sg_string* out, uint32_t c) {
    if (__builtin_expect(c < 0x80 && out->len < out->cap, 1)) { out->ptr[out->len++] = (uint8_t)c; return; }
    if (out->len + 4 > out->cap) sg_room(out, 4);
    out->len += sg_utf8((char*)out->ptr + out->len, c);
}
SG_COLD static _Noreturn void sg_assert_fail_c(const char* text, uint32_t l, uint32_t r, const char* loc) {
    char a[16], b[16];
    int an = sg_quote_char(a, l), bn = sg_quote_char(b, r);
    SG_PANIC_START();
    sg_etold("panic: assert failed: %s\n  left:  %.*s\n  right: %.*s\n", text, (int64_t)an, a, (int64_t)bn, b);
    sg_die(loc);
}
SG_COLD static _Noreturn void sg_char_fail(__int128 v, const char* loc) {
    SG_PANIC_START();
    fputs("panic: ", stderr);
    if (v < 0) sg_err_int(v);
    else fprintf(stderr, "0x%llX", (unsigned long long)v);
    fputs(" is not the code of a character\n", stderr);
    sg_die_hint(loc, "`tryToChar()` gives `null` when no character has the code");
}
SG_COLD static _Noreturn void sg_code_fail(uint32_t c, const char* ty, const char* loc) {
    SG_PANIC_START();
    fprintf(stderr, "panic: value %u does not fit in %s\n", (unsigned)c, ty);
    char hint[80];
    snprintf(hint, sizeof hint, "`(int)` in place of `(%s)` holds the code of every character", ty);
    sg_die_hint(loc, hint);
}
/* A text holds characters only, so a code that is not one stops the program in every build. */
static inline bool sg_is_char(__int128 v) { return v >= 0 && v <= 0x10FFFF && !(v >= 0xD800 && v <= 0xDFFF); }
static inline uint32_t sg_to_char(__int128 v, const char* loc) { if (__builtin_expect(!sg_is_char(v), 0)) sg_char_fail(v, loc); return (uint32_t)v; }
/* White space as Unicode has it (the White_Space property): what `trim` takes off. */
static inline bool sg_is_space(uint32_t c) {
    if (c <= 0x20) return c == 0x20 || (c >= 0x09 && c <= 0x0D);
    if (c < 0x85) return false;
    return c == 0x85 || c == 0xA0 || c == 0x1680 || (c >= 0x2000 && c <= 0x200A) || c == 0x2028 || c == 0x2029 || c == 0x202F || c == 0x205F || c == 0x3000;
}
static inline bool sg_ascii_space(uint32_t c) { return c == ' ' || c == '\t' || c == '\n' || c == 0x0C || c == '\r'; }
/* The character that starts at `p`, and how many bytes it takes. The text is valid UTF-8. */
static inline uint32_t sg_decode(const uint8_t* p, int* n) {
    uint32_t c = p[0];
    if (c < 0x80) { *n = 1; return c; }
    if (c < 0xE0) { *n = 2; return ((c & 0x1F) << 6) | (p[1] & 0x3F); }
    if (c < 0xF0) { *n = 3; return ((c & 0x0F) << 12) | ((p[1] & 0x3F) << 6) | (p[2] & 0x3F); }
    *n = 4;
    return ((c & 0x07) << 18) | ((p[1] & 0x3F) << 12) | ((p[2] & 0x3F) << 6) | (p[3] & 0x3F);
}
static inline sg_str sg_char_str(uint8_t* buffer, uint32_t c) { return (sg_str){ buffer, sg_utf8((char*)buffer, c) }; }
/* How common each byte is in text and code, 0 for the rarest and 255 for the commonest: made by
   `tools/byte_rank.py` from the text the repository keeps. Only a guess at what is rare, so any
   table finds the same places, sooner or later. */
static const uint8_t sg_byte_rank[256] = {
    135,   0,   1,   2,   3,   4,   5,   6,   7,  90, 244,  69,  70,   8,   9,  10,
     11,  12,  13,  14,  15,  16,  17,  18,  19,  20,  21,  22,  23,  24,  25,  26,
    255, 186, 246, 169, 162, 161, 203, 187, 237, 236, 204, 183, 238, 214, 234, 221,
    219, 217, 212, 202, 205, 201, 199, 184, 194, 193, 239, 215, 191, 224, 211, 179,
    163, 206, 180, 207, 189, 208, 190, 175, 172, 197, 165, 171, 198, 185, 195, 196,
    182, 167, 200, 210, 213, 176, 177, 181, 166, 164, 168, 242, 174, 192, 170, 222,
    229, 252, 225, 240, 243, 254, 232, 228, 241, 248, 178, 218, 245, 233, 251, 247,
    231, 173, 250, 249, 253, 235, 223, 227, 216, 226, 188, 230, 209, 220, 159,  81,
    152, 113, 149, 116,  91, 119, 120,  97,  92, 104,  27,  28,  71,  93,  29, 105,
     94, 114, 131,  82, 122,  98,  30, 138, 139,  31,  32,  72, 128,  95, 132, 158,
     96,  33,  34, 154,  83, 136,  73, 121,  84, 156, 108, 109, 147, 106,  74, 115,
    145, 143, 117, 102, 107, 123, 129, 111, 133, 130, 124, 125, 144, 134,  35, 150,
     75,  36, 153, 160, 155, 140,  37, 110,  38,  39,  85,  40,  41,  42, 157, 141,
    142, 126,  43,  44,  45,  46,  47,  86,  48, 137,  49,  50,  51,  52,  53,  54,
     76, 118, 151,  77,  99, 112, 148,  55, 100, 103,  87,  56,  57,  78,  58, 127,
    146,  59,  60,  61,  88,  62,  63,  64,  65,  66,  79,  67,  89,  68,  80, 101,
};
/* Two-Way (Crochemore and Perrin, as Rust's `memchr::memmem` and glibc have it): where `n` first
   lies in `h`, or -1, in time that grows with the lengths of the two alone, whatever they hold;
   with `back`, where it last lies, both read from their ends. What the searches below turn to
   when comparing the text at each place its rarest bytes are found costs too much (a long text
   that repeats, in a text that repeats it: choice 1595). */
static inline uint8_t sg_tw_byte(const uint8_t* p, int64_t len, int64_t i, bool back) { return back ? p[len - 1 - i] : p[i]; }
/* Where the greatest suffix of `x` starts, by the order of bytes or (`tilde`) its reverse, less
   one, and its period. */
static int64_t sg_tw_suffix(const uint8_t* x, int64_t m, bool back, bool tilde, int64_t* period) {
    int64_t ms = -1, j = 0, k = 1, p = 1;
    while (j + k < m) {
        uint8_t a = sg_tw_byte(x, m, j + k, back), b = sg_tw_byte(x, m, ms + k, back);
        if (tilde ? a > b : a < b) { j += k; k = 1; p = j - ms; }
        else if (a == b) { if (k != p) k++; else { j += p; k = 1; } }
        else { ms = j; j = ms + 1; k = p = 1; }
    }
    *period = p;
    return ms;
}
static int64_t sg_two_way(sg_str h, sg_str n, bool back) {
    const uint8_t* x = n.ptr;
    const uint8_t* y = h.ptr;
    int64_t m = n.len, len = h.len, p, q;
    if (m == 0) return back ? len : 0;
    int64_t i = sg_tw_suffix(x, m, back, false, &p), j = sg_tw_suffix(x, m, back, true, &q);
    int64_t ell = i > j ? i : j, per = i > j ? p : q;
    /* Is the part before the cut a repetition of the period? Then a shift keeps what matched. */
    bool periodic = true;
    for (int64_t k = 0; k <= ell; k++) {
        if (sg_tw_byte(x, m, k, back) != sg_tw_byte(x, m, k + per, back)) { periodic = false; break; }
    }
    if (!periodic) per = (ell + 1 > m - ell - 1 ? ell + 1 : m - ell - 1) + 1;
    int64_t at = 0, memory = -1;
    while (at <= len - m) {
        int64_t k = (memory > ell ? memory : ell) + 1;
        while (k < m && sg_tw_byte(x, m, k, back) == sg_tw_byte(y, len, k + at, back)) k++;
        if (k < m) { at += k - ell; memory = -1; continue; }
        k = ell;
        while (k > memory && sg_tw_byte(x, m, k, back) == sg_tw_byte(y, len, k + at, back)) k--;
        if (k <= memory) return back ? len - m - at : at;
        at += per;
        if (periodic) memory = m - per - 1;
    }
    return -1;
}
/* What a search may spend comparing the whole text before it turns to Two-Way: sixteen bytes for
   each start passed, and 64 KB more, so a text of up to sixteen bytes never turns. */
#define SG_FIND_BUDGET(passed) (16 * (passed) + 65536)
/* Where `n` first lies in `h` from `from` on, by Two-Way. */
__attribute__((noinline)) static int64_t sg_find_rest(sg_str h, sg_str n, int64_t from) {
    int64_t at = sg_two_way((sg_str){ h.ptr + from, h.len - from }, n, false);
    return at < 0 ? -1 : from + at;
}
/* Where the bytes of `n` at `i1` and `i2` are both found, for the sixteen starts of `h` from `s`,
   each a byte of all ones in `w` (the low eight starts in `w[0]`): the first start of them that
   `n` is found at, or -1; or -2 less the start where comparing went past its budget. */
static inline int64_t sg_find_hits(sg_str h, sg_str n, int64_t s, const uint64_t w[2], int64_t* spent) {
    for (int half = 0; half < 2; half++) {
        uint64_t bits = SG_LE64(w[half]) & 0x0101010101010101ULL;
        while (bits) {
            int64_t at = s + half * 8 + (__builtin_ctzll(bits) >> 3);
            if (*spent > SG_FIND_BUDGET(at)) return -2 - at;
            *spent += n.len;
            if (memcmp(h.ptr + at, n.ptr, (size_t)n.len) == 0) return at;
            bits &= bits - 1;
        }
    }
    return -1;
}
/* Where `n` first lies in `h`, in bytes, or -1. A single byte is looked for by `memchr`; a longer
   text by its two rarest bytes (`sg_byte_rank`), both compared at sixteen starts at a time with
   the processor's vector instructions where there are some (SSE2, NEON), and the text itself
   compared only where the two are found, as Rust's `memchr::memmem` does (choice 1549). A text
   whose first byte is common in `h` is no longer looked for at each place that byte is. The search
   of one byte stays where it is called (`split(',')`); the longer one is a call the C compiler is told
   not to put in its caller, whose loop it would otherwise no longer put in its own (`fields` took 1.2
   times as long). Where the two bytes are found so often that comparing costs more than its budget,
   the rest is searched by Two-Way. */
__attribute__((noinline)) static int64_t sg_find_long(sg_str h, sg_str n) {
    int64_t i1 = 0, i2 = 1;
    if (sg_byte_rank[n.ptr[1]] < sg_byte_rank[n.ptr[0]]) { i1 = 1; i2 = 0; }
    for (int64_t i = 2; i < n.len; i++) {
        uint8_t r = sg_byte_rank[n.ptr[i]];
        if (r < sg_byte_rank[n.ptr[i1]]) { i2 = i1; i1 = i; }
        else if (r < sg_byte_rank[n.ptr[i2]] && n.ptr[i] != n.ptr[i1]) i2 = i;
    }
    uint8_t b1 = n.ptr[i1], b2 = n.ptr[i2];
    int64_t starts = h.len - n.len + 1, s = 0, spent = 0;
#if (defined(__SSE2__) || defined(__ARM_NEON)) && (defined(__GNUC__) || defined(__clang__))
    if (starts >= 16) {
        typedef uint8_t sg_v16 __attribute__((vector_size(16)));
        sg_v16 v1 = (sg_v16){0} + b1, v2 = (sg_v16){0} + b2;
        const uint8_t* p1 = h.ptr + i1;
        const uint8_t* p2 = h.ptr + i2;
        uint64_t w[2];
        for (; s + 32 <= starts; s += 32) {
            sg_v16 x, y, x2, y2;
            memcpy(&x, p1 + s, 16);
            memcpy(&y, p2 + s, 16);
            memcpy(&x2, p1 + s + 16, 16);
            memcpy(&y2, p2 + s + 16, 16);
            sg_v16 m = (x == v1) & (y == v2), m2 = (x2 == v1) & (y2 == v2), any = m | m2;
            memcpy(w, &any, 16);
            if (w[0] | w[1]) {
                memcpy(w, &m, 16);
                int64_t at = sg_find_hits(h, n, s, w, &spent);
                if (at == -1) {
                    memcpy(w, &m2, 16);
                    at = sg_find_hits(h, n, s + 16, w, &spent);
                }
                if (at != -1) return at >= 0 ? at : sg_find_rest(h, n, -2 - at);
            }
        }
        /* The last starts, sixteen at a time, the last sixteen over some already passed. */
        while (s < starts) {
            if (s + 16 > starts) s = starts - 16;
            sg_v16 x, y;
            memcpy(&x, p1 + s, 16);
            memcpy(&y, p2 + s, 16);
            sg_v16 m = (x == v1) & (y == v2);
            memcpy(w, &m, 16);
            if (w[0] | w[1]) {
                int64_t at = sg_find_hits(h, n, s, w, &spent);
                if (at != -1) return at >= 0 ? at : sg_find_rest(h, n, -2 - at);
            }
            s += 16;
        }
        return -1;
    }
#endif
    for (; s < starts; s++) {
        if (h.ptr[s + i1] != b1 || h.ptr[s + i2] != b2) continue;
        if (spent > SG_FIND_BUDGET(s)) return sg_find_rest(h, n, s);
        spent += n.len;
        if (memcmp(h.ptr + s, n.ptr, (size_t)n.len) == 0) return s;
    }
    return -1;
}
static inline int64_t sg_find(sg_str h, sg_str n) {
    if (n.len == 0) return 0;
    if (n.len > h.len) return -1;
    if (n.len == 1) {
        const uint8_t* p = memchr(h.ptr, n.ptr[0], (size_t)h.len);
        return p ? p - h.ptr : -1;
    }
    return sg_find_long(h, n);
}
/* Where `n` last lies in `h`: compared where its first byte is, and by Two-Way, from the end, past
   the budget of that. */
static int64_t sg_find_last(sg_str h, sg_str n) {
    if (n.len == 0) return h.len;
    int64_t spent = 0;
    for (int64_t at = h.len - n.len; at >= 0; at--) {
        if (h.ptr[at] != n.ptr[0]) continue;
        if (spent > SG_FIND_BUDGET(h.len - n.len - at)) return sg_two_way((sg_str){ h.ptr, at + n.len }, n, true);
        spent += n.len;
        if (memcmp(h.ptr + at, n.ptr, (size_t)n.len) == 0) return at;
    }
    return -1;
}
static inline bool sg_starts(sg_str h, sg_str n) { return n.len <= h.len && (n.len == 0 || memcmp(h.ptr, n.ptr, (size_t)n.len) == 0); }
static inline bool sg_ends(sg_str h, sg_str n) { return n.len <= h.len && (n.len == 0 || memcmp(h.ptr + (h.len - n.len), n.ptr, (size_t)n.len) == 0); }
static bool sg_eq_ascii_case(sg_str a, sg_str b) {
    if (a.len != b.len) return false;
    for (int64_t i = 0; i < a.len; i++) {
        uint8_t x = a.ptr[i], y = b.ptr[i];
        if (x != y && ((x | 32) != (y | 32) || (uint8_t)((x | 32) - 'a') >= 26)) return false;
    }
    return true;
}
static sg_str sg_trim_start(sg_str s) {
    int64_t at = 0;
    while (at < s.len) {
        int n;
        if (!sg_is_space(sg_decode(s.ptr + at, &n))) break;
        at += n;
    }
    return (sg_str){ SG_PAST(s.ptr, at), s.len - at };
}
static sg_str sg_trim_end(sg_str s) {
    int64_t end = s.len;
    while (end > 0) {
        int64_t start = end - 1;
        while (start > 0 && (s.ptr[start] & 0xC0) == 0x80) start--;
        int n;
        if (!sg_is_space(sg_decode(s.ptr + start, &n))) break;
        end = start;
    }
    return (sg_str){ s.ptr, end };
}
static inline sg_str sg_trim(sg_str s) { return sg_trim_end(sg_trim_start(s)); }
/* What goes over a text: where it is, and for `split` the separator. A separator that is one
   character is kept inside (`mark`, with `sep.ptr` NULL), so that the iterator can be moved. */
typedef struct { sg_str s; int64_t at; sg_str sep; uint8_t mark[4]; bool done; } sg_iter;
static inline sg_iter sg_iter_of(sg_str s) { return (sg_iter){ s, 0, { NULL, 0 }, { 0 }, false }; }
SG_COLD static _Noreturn void sg_split_empty(const char* loc) {
    SG_PANIC_START();
    fputs("panic: the separator of `split` is empty\n", stderr);
    sg_die_hint(loc, "the characters, one after the other: `text.chars()`");
}
static inline sg_iter sg_split_str(sg_str s, sg_str sep, const char* loc) {
    if (__builtin_expect(sep.len == 0, 0)) sg_split_empty(loc);
    return (sg_iter){ s, 0, sep, { 0 }, false };
}
/* `text.replaceAll(old, new)`: a new text, put together from the pieces between the places
   where `old` lies and a copy of `new` in each of them. */
SG_COLD static _Noreturn void sg_replace_empty(const char* loc) {
    SG_PANIC_START();
    fputs("panic: the text that `replaceAll` looks for is empty\n", stderr);
    sg_die(loc);
}
static sg_string sg_replace_all(sg_str s, sg_str old, sg_str put, const char* loc) {
    if (__builtin_expect(old.len == 0, 0)) sg_replace_empty(loc);
    if (s.len == 0) return SG_LIT("", 0);
    sg_string out = { (uint8_t*)"", 0, 0 };
    sg_room(&out, s.len);
    int64_t at = 0, found;
    while ((found = sg_find((sg_str){ s.ptr + at, s.len - at }, old)) >= 0) {
        sg_put(&out, s.ptr + at, found);
        sg_put(&out, put.ptr, put.len);
        at += found + old.len;
    }
    sg_put(&out, s.ptr + at, s.len - at);
    return out;
}
/* `text.repeat(n)`: one block of the whole size; the bytes written so far are copied after
   themselves, so a text repeated n times takes about log2(n) copies. */
SG_COLD static _Noreturn void sg_repeat_bad(int64_t len, int64_t n, const char* loc) {
    SG_PANIC_START();
    if (n < 0) fprintf(stderr, "panic: a text cannot be repeated %lld times\n", (long long)n);
    else fprintf(stderr, "panic: there is no memory for a text of %lld bytes repeated %lld times\n", (long long)len, (long long)n);
    sg_die(loc);
}
static sg_string sg_repeat(sg_str s, int64_t n, const char* loc) {
    if (__builtin_expect(n < 0, 0)) sg_repeat_bad(s.len, n, loc);
    if (n == 0 || s.len == 0) return SG_LIT("", 0);
    if (__builtin_expect(s.len > PTRDIFF_MAX / n, 0)) sg_repeat_bad(s.len, n, loc);
    int64_t size = s.len * n;
    uint8_t* bytes = malloc((size_t)size);
    if (!bytes) sg_repeat_bad(s.len, n, loc);
    memcpy(bytes, s.ptr, (size_t)s.len);
    for (int64_t done = s.len; done < size; ) {
        int64_t part = done < size - done ? done : size - done;
        memcpy(bytes + done, bytes, (size_t)part);
        done += part;
    }
    return (sg_string){ bytes, size, size };
}
static inline sg_iter sg_split_char(sg_str s, uint32_t c) {
    sg_iter it = sg_iter_of(s);
    it.sep.len = sg_utf8((char*)it.mark, c);
    return it;
}
static inline bool sg_chars_next(sg_iter* it, uint32_t* out) {
    if (it->at >= it->s.len) return false;
    int n;
    *out = sg_decode(it->s.ptr + it->at, &n);
    it->at += n;
    return true;
}
static bool sg_split_next(sg_iter* it, sg_str* out) {
    if (it->done) return false;
    sg_str rest = { SG_PAST(it->s.ptr, it->at), it->s.len - it->at };
    sg_str sep = it->sep.ptr ? it->sep : (sg_str){ it->mark, it->sep.len };
    int64_t end = sg_find(rest, sep);
    if (end < 0) { it->done = true; *out = rest; return true; }
    *out = (sg_str){ rest.ptr, end };
    it->at += end + sep.len;
    return true;
}
static bool sg_words_next(sg_iter* it, sg_str* out) {
    const uint8_t* p = it->s.ptr;
    int64_t at = it->at, len = it->s.len;
    int n;
    while (at < len && sg_is_space(sg_decode(p + at, &n))) at += n;
    int64_t start = at;
    while (at < len && !sg_is_space(sg_decode(p + at, &n))) at += n;
    it->at = at;
    if (start == at) return false;
    *out = (sg_str){ p + start, at - start };
    return true;
}
/* A line ends at `\n`; a `\r` right before it is not part of the line. */
static bool sg_lines_next(sg_iter* it, sg_str* out) {
    if (it->at >= it->s.len) return false;
    sg_str rest = { it->s.ptr + it->at, it->s.len - it->at };
    const uint8_t* nl = memchr(rest.ptr, '\n', (size_t)rest.len);
    if (!nl) { *out = rest; it->at = it->s.len; return true; }
    int64_t end = nl - rest.ptr;
    it->at += end + 1;
    if (end > 0 && rest.ptr[end - 1] == '\r') end--;
    *out = (sg_str){ rest.ptr, end };
    return true;
}
static inline bool sg_ascii_digit(uint32_t c) { return c - '0' < 10u; }
static inline bool sg_ascii_upper_is(uint32_t c) { return c - 'A' < 26u; }
static inline bool sg_ascii_lower_is(uint32_t c) { return c - 'a' < 26u; }
static inline bool sg_ascii_letter(uint32_t c) { return (c | 32u) - 'a' < 26u; }
static inline bool sg_ascii_alnum(uint32_t c) { return sg_ascii_digit(c) || sg_ascii_letter(c); }
static inline uint32_t sg_ascii_upper(uint32_t c) { return c >= 'a' && c <= 'z' ? c - 32 : c; }
static inline uint32_t sg_ascii_lower(uint32_t c) { return c >= 'A' && c <= 'Z' ? c + 32 : c; }
SG_COLD static _Noreturn void sg_assert_fail_t(const char* text, sg_str l, sg_str r, const char* loc) {
    SG_PANIC_START();
    sg_etold("panic: assert failed: %s\n  left:  %.*s\n  right: %.*s\n", text, l.len, (const char*)l.ptr, r.len, (const char*)r.ptr);
    sg_die(loc);
}
/* Puts the items in order and keeps equal items in the order they had: a merge sort of the runs
   the items already make, as Rust's and Python's sorts are. A run in order is taken as it is, one in
   strictly the reverse order is turned round (no two of its items are equal, so none changes
   places with its equal), and a short one is made 32 long by putting each next item in its place;
   then the runs are merged two by two, and two that are already in order are only copied. Items in
   order, or in the reverse order, are read once. `by` is given to `compare` as it is: the
   function of `sortBy` when it is a value, NULL otherwise. */
#define SG_SORT_RUN 32
static void sg_sort(void* items, int64_t count, size_t size, int (*compare)(const void*, const void*, const void*), const void* by) {
    if (count < 2) return;
    uint8_t* from = items;
    /* The size of an item is a multiple of its alignment. */
    size_t align = size & -size;
    if (align > 4096) align = 4096;
    uint8_t* to = sg_alloc((size_t)count * size, align);
    int64_t* bounds = malloc((size_t)(count / SG_SORT_RUN + 2) * sizeof(int64_t));
    if (!to || !bounds) abort();
    /* `to` is free until the merging starts: its first item holds the one being moved. */
    uint8_t* held = to;
    int64_t runs = 0;
    for (int64_t start = 0; start < count;) {
        int64_t end = start + 1;
        if (end < count && compare(from + end * size, from + start * size, by) < 0) {
            while (end < count && compare(from + end * size, from + (end - 1) * size, by) < 0) end++;
            for (int64_t i = start, j = end - 1; i < j; i++, j--) {
                memcpy(held, from + i * size, size);
                memcpy(from + i * size, from + j * size, size);
                memcpy(from + j * size, held, size);
            }
        } else {
            while (end < count && compare(from + end * size, from + (end - 1) * size, by) >= 0) end++;
        }
        int64_t want = start + SG_SORT_RUN < count ? start + SG_SORT_RUN : count;
        for (; end < want; end++) {
            int64_t place = end;
            while (place > start && compare(from + end * size, from + (place - 1) * size, by) < 0) place--;
            if (place == end) continue;
            memcpy(held, from + end * size, size);
            memmove(from + (place + 1) * size, from + place * size, (size_t)(end - place) * size);
            memcpy(from + place * size, held, size);
        }
        bounds[runs++] = start;
        start = end;
    }
    bounds[runs] = count;
    while (runs > 1) {
        int64_t merged = 0;
        for (int64_t r = 0; r < runs; r += 2) {
            int64_t low = bounds[r], middle = bounds[r + 1 < runs ? r + 1 : runs], high = bounds[r + 2 < runs ? r + 2 : runs];
            bounds[merged++] = low;
            if (middle == high || compare(from + middle * size, from + (middle - 1) * size, by) >= 0) {
                memcpy(to + low * size, from + low * size, (size_t)(high - low) * size);
                continue;
            }
            int64_t i = low, j = middle, k = low;
            while (i < middle && j < high) {
                if (compare(from + j * size, from + i * size, by) < 0) { memcpy(to + k * size, from + j * size, size); j++; }
                else { memcpy(to + k * size, from + i * size, size); i++; }
                k++;
            }
            if (i < middle) memcpy(to + k * size, from + i * size, (size_t)(middle - i) * size);
            if (j < high) memcpy(to + k * size, from + j * size, (size_t)(high - j) * size);
        }
        bounds[merged] = count;
        runs = merged;
        uint8_t* swap = from; from = to; to = swap;
    }
    free(bounds);
    if (from != (uint8_t*)items) { memcpy(items, from, (size_t)count * size); to = from; }
    if (align > 16) sg_aligned_free(to);
    else free(to);
}
SG_COLD static _Noreturn void sg_assert_fail_s(const char* text, sg_str l, sg_str r, const char* loc) {
    SG_PANIC_START();
    sg_file_sink s;
    sg_sink_start(&s, stderr);
    sg_sink_file(&s, "panic: assert failed: ", 22);
    sg_sink_file(&s, text, (int64_t)strlen(text));
    sg_sink_file(&s, "\n  left:  ", 10);
    sg_quoted_to(sg_sink_file, &s, l);
    sg_sink_file(&s, "\n  right: ", 10);
    sg_quoted_to(sg_sink_file, &s, r);
    sg_sink_file(&s, "\n", 1);
    sg_sink_end(&s);
    sg_die(loc);
}
