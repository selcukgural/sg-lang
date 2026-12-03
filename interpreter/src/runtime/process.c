#if defined(_WIN32)
#include <tlhelp32.h>
/* Other programs on Windows (choices 1032 to 1041): `CreateProcessW`, the command line quoted
   as C's library reads it back, a batch file through `cmd.exe` with its arguments escaped as
   Rust escapes them, an environment block of UTF-16, and named pipes whose end here is
   overlapped. A program is kept by its handle (`made[4]`), which names it until it is waited
   for. */

/* `System.executable(path)`: 1 for a file, 0 for none (a folder is none). Windows has no right
   to run a file apart from the right to read it: whether the file runs, `CreateProcessW` says. */
static int64_t sg_proc_executable(sg_str path) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return 0;
    DWORD attributes = GetFileAttributesW(name);
    free(name);
    return attributes != INVALID_FILE_ATTRIBUTES && !(attributes & FILE_ATTRIBUTE_DIRECTORY) ? 1 : 0;
}
/* A text a program is started with, as Windows takes it (`sg_name_wide`, choice 1950), in a block
   of `malloc`. The language's own module has made sure no zero byte is in it; one that came would
   cut the text short without a word, so it ends the program instead (1956). */
static wchar_t* sg_proc_wide(const uint8_t* ptr, int64_t len) {
    if (len > 0 && memchr(ptr, 0, (size_t)len)) abort();
    int64_t n;
    return sg_name_wide(ptr, len, &n);
}
/* An argument as C's library reads it back, as Rust writes it: quoted when it is empty or holds a
   space or a tab; a quote in it after `n` backslashes is written after `2n+1`, and the
   backslashes before the closing quote are doubled. */
static void sg_proc_arg(sg_string* line, const uint8_t* p, int64_t n) {
    bool quote = n == 0;
    for (int64_t i = 0; i < n; i++) quote = quote || p[i] == ' ' || p[i] == '\t';
    if (quote) sg_put(line, (const uint8_t*)"\"", 1);
    int64_t slashes = 0;
    for (int64_t i = 0; i < n; i++) {
        if (p[i] == '\\') {
            slashes++;
        } else {
            if (p[i] == '"') for (int64_t k = 0; k <= slashes; k++) sg_put(line, (const uint8_t*)"\\", 1);
            slashes = 0;
        }
        sg_put(line, p + i, 1);
    }
    if (quote) {
        for (int64_t k = 0; k < slashes; k++) sg_put(line, (const uint8_t*)"\\", 1);
        sg_put(line, (const uint8_t*)"\"", 1);
    }
}
/* An argument of a batch file, escaped for `cmd.exe` as Rust escapes it since CVE-2024-24576:
   quoted unless each character is a letter, a digit, one of `#$*+-./:?@\_` or not ASCII (and
   not a control character); a quote doubled; `%` written `%%cd:~,%`, so that no variable is put
   in its place. A `\r` or a `\n` cannot be passed: ERROR_INVALID_PARAMETER, `InvalidInput`. */
static int sg_proc_bat_arg(sg_string* line, const uint8_t* p, int64_t n) {
    bool quote = n == 0 || p[n - 1] == '\\';
    for (int64_t i = 0; i < n; i++) {
        uint8_t c = p[i];
        if (c == '\r' || c == '\n') return ERROR_INVALID_PARAMETER;
        bool plain = (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c != 0 && strchr("$#*+-./:?@\\_", c));
        if (c < 0x80 && !plain) quote = true;
        /* U+0080 to U+009F, the control characters past ASCII. */
        if (c == 0xC2 && i + 1 < n && p[i + 1] >= 0x80 && p[i + 1] <= 0x9F) quote = true;
    }
    if (quote) sg_put(line, (const uint8_t*)"\"", 1);
    int64_t slashes = 0;
    for (int64_t i = 0; i < n; i++) {
        if (p[i] == '\\') {
            slashes++;
        } else {
            if (p[i] == '"') {
                for (int64_t k = 0; k < slashes; k++) sg_put(line, (const uint8_t*)"\\", 1);
                sg_put(line, (const uint8_t*)"\"", 1);
            } else if (p[i] == '%') {
                sg_put(line, (const uint8_t*)"%%cd:~,", 7);
            }
            slashes = 0;
        }
        sg_put(line, p + i, 1);
    }
    if (quote) {
        for (int64_t k = 0; k < slashes; k++) sg_put(line, (const uint8_t*)"\\", 1);
        sg_put(line, (const uint8_t*)"\"", 1);
    }
    return 0;
}
/* Whether the path, made whole by Windows (a dot or a space at its end dropped, as Windows drops
   them when it runs the file), ends with `.bat` or `.cmd`, in any case. */
static bool sg_proc_batch(const wchar_t* path) {
    DWORD n = GetFullPathNameW(path, 0, NULL, NULL);
    if (n == 0) return false;
    wchar_t* full = malloc((size_t)n * sizeof(wchar_t));
    if (!full) abort();
    DWORD len = GetFullPathNameW(path, n, full, NULL);
    bool batch = len >= 4 && len < n && (_wcsicmp(full + len - 4, L".bat") == 0 || _wcsicmp(full + len - 4, L".cmd") == 0);
    free(full);
    return batch;
}
/* The length of the name of a variable `name=value`; a name may start with `=` (`=C:`, the
   folder a program works in on that drive). */
static size_t sg_env_name(const wchar_t* entry) {
    const wchar_t* equals = entry[0] ? wcschr(entry + 1, L'=') : NULL;
    return equals ? (size_t)(equals - entry) : wcslen(entry);
}
/* Names of variables are compared as Windows compares them, without case. */
static int sg_env_compare(const wchar_t* a, size_t an, const wchar_t* b, size_t bn) {
    return CompareStringOrdinal(a, (int)an, b, (int)bn, TRUE) - CSTR_EQUAL;
}
static int sg_env_order(const void* x, const void* y) {
    const wchar_t* a = *(const wchar_t* const*)x;
    const wchar_t* b = *(const wchar_t* const*)y;
    return sg_env_compare(a, sg_env_name(a), b, sg_env_name(b));
}
/* The block of the environment the program gets, or NULL for this program's: this program's
   variables, unless `clear`, without the names a change was made to, then the last value given
   to each name kept; names without case; sorted, as Windows wants it. A cleared environment gets
   `SystemRoot` back when no change gave it, as Go gives it: without it Winsock does not start in
   the program. */
static wchar_t* sg_proc_env_block(bool clear, const sg_string* names, const sg_string* values, const bool* kept, int64_t changes) {
    if (!clear && changes == 0) return NULL;
    wchar_t* own = clear ? NULL : GetEnvironmentStringsW();
    int64_t own_count = 0;
    for (const wchar_t* e = own; e && *e; e += wcslen(e) + 1) own_count++;
    wchar_t** wide_names = malloc(sizeof(wchar_t*) * (size_t)(changes + 1));
    wchar_t** entries = malloc(sizeof(wchar_t*) * (size_t)(own_count + changes + 2));
    wchar_t** made = malloc(sizeof(wchar_t*) * (size_t)(changes + 2));
    if (!wide_names || !entries || !made) abort();
    for (int64_t j = 0; j < changes; j++) wide_names[j] = sg_proc_wide(names[j].ptr, names[j].len);
    int64_t n = 0, m = 0;
    for (const wchar_t* e = own; e && *e; e += wcslen(e) + 1) {
        size_t len = sg_env_name(e);
        bool changed = false;
        for (int64_t j = 0; j < changes && !changed; j++) changed = sg_env_compare(wide_names[j], wcslen(wide_names[j]), e, len) == 0;
        if (!changed) entries[n++] = (wchar_t*)e;
    }
    bool root = false;
    for (int64_t i = 0; i < n && !root; i++) root = sg_env_compare(entries[i], sg_env_name(entries[i]), L"SystemRoot", 10) == 0;
    for (int64_t j = 0; j < changes; j++) {
        bool last = true;
        for (int64_t k = j + 1; k < changes && last; k++) last = sg_env_compare(wide_names[j], wcslen(wide_names[j]), wide_names[k], wcslen(wide_names[k])) != 0;
        if (!kept[j] || !last) continue;
        root = root || sg_env_compare(wide_names[j], wcslen(wide_names[j]), L"SystemRoot", 10) == 0;
        wchar_t* value = sg_proc_wide(values[j].ptr, values[j].len);
        size_t a = wcslen(wide_names[j]), b = wcslen(value);
        wchar_t* entry = malloc((a + b + 2) * sizeof(wchar_t));
        if (!entry) abort();
        memcpy(entry, wide_names[j], a * sizeof(wchar_t));
        entry[a] = L'=';
        memcpy(entry + a + 1, value, (b + 1) * sizeof(wchar_t));
        free(value);
        entries[n++] = entry;
        made[m++] = entry;
    }
    if (clear && !root) {
        DWORD len = GetEnvironmentVariableW(L"SystemRoot", NULL, 0);
        if (len > 0) {
            wchar_t* entry = malloc((11 + (size_t)len) * sizeof(wchar_t));
            if (!entry) abort();
            memcpy(entry, L"SystemRoot=", 11 * sizeof(wchar_t));
            if (GetEnvironmentVariableW(L"SystemRoot", entry + 11, len) > 0) {
                entries[n++] = entry;
                made[m++] = entry;
            } else {
                free(entry);
            }
        }
    }
    qsort(entries, (size_t)n, sizeof(wchar_t*), sg_env_order);
    size_t total = 1;
    for (int64_t i = 0; i < n; i++) total += wcslen(entries[i]) + 1;
    if (n == 0) total = 2;
    wchar_t* block = malloc(total * sizeof(wchar_t));
    if (!block) abort();
    size_t at = 0;
    for (int64_t i = 0; i < n; i++) {
        size_t len = wcslen(entries[i]) + 1;
        memcpy(block + at, entries[i], len * sizeof(wchar_t));
        at += len;
    }
    if (n == 0) block[at++] = 0;
    block[at] = 0;
    for (int64_t j = 0; j < changes; j++) free(wide_names[j]);
    for (int64_t i = 0; i < m; i++) free(made[i]);
    free(wide_names);
    free(entries);
    free(made);
    if (own) FreeEnvironmentStringsW(own);
    return block;
}
static volatile LONG sg_pipe_count = 0;
/* A pipe for another program: its end there (`theirs`) is synchronous, as a program expects, and
   made to be inherited; the end here is overlapped, inherited by none, and kept with its lowest
   bit set (`SG_LAPPED`). A named pipe, as Rust makes one, since an anonymous pipe cannot be
   overlapped: its name is new (its first instance, or the call fails, so no one who made it
   first is joined) and no other machine may open it. `ours_reads`: the program writes into it. */
static int sg_proc_pipe(bool ours_reads, int* ours, HANDLE* theirs) {
    for (int tries = 0;; tries++) {
        wchar_t name[96];
        LARGE_INTEGER now;
        QueryPerformanceCounter(&now);
        swprintf(name, 96, L"\\\\.\\pipe\\sg-%lu-%ld-%llx", (unsigned long)GetCurrentProcessId(), (long)InterlockedIncrement(&sg_pipe_count), (unsigned long long)now.QuadPart);
        HANDLE mine = CreateNamedPipeW(name, (ours_reads ? PIPE_ACCESS_INBOUND : PIPE_ACCESS_OUTBOUND) | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                                       PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 65536, 65536, 0, NULL);
        if (mine == INVALID_HANDLE_VALUE) {
            DWORD code = GetLastError();
            if (code == ERROR_ACCESS_DENIED && tries < 10) continue;
            return code ? (int)code : ERROR_GEN_FAILURE;
        }
        SECURITY_ATTRIBUTES inherited = { sizeof inherited, NULL, TRUE };
        HANDLE other = CreateFileW(name, ours_reads ? GENERIC_WRITE : GENERIC_READ | FILE_WRITE_ATTRIBUTES, 0, &inherited, OPEN_EXISTING, 0, NULL);
        if (other == INVALID_HANDLE_VALUE) {
            int code = sg_win_error();
            CloseHandle(mine);
            return code;
        }
        *ours = (int)(intptr_t)mine + 1;
        *theirs = other;
        return 0;
    }
}
/* The pseudo console of Windows 10 1809 and later (ConPTY), found when first asked for, so that
   the program starts on a Windows without it too. */
typedef void* sg_hpcon;
#define SG_ATTRIBUTE_PSEUDOCONSOLE ((DWORD_PTR)0x00020016)
typedef HRESULT (WINAPI *sg_pty_create_t)(COORD, HANDLE, HANDLE, DWORD, sg_hpcon*);
typedef HRESULT (WINAPI *sg_pty_resize_t)(sg_hpcon, COORD);
typedef void (WINAPI *sg_pty_close_t)(sg_hpcon);
static sg_pty_create_t sg_pty_create;
static sg_pty_resize_t sg_pty_resize;
static sg_pty_close_t sg_pty_close;
static int sg_pty_calls(void) {
    static INIT_ONCE once = INIT_ONCE_STATIC_INIT;
    BOOL pending = FALSE;
    if (InitOnceBeginInitialize(&once, 0, &pending, NULL) && pending) {
        HMODULE kernel = GetModuleHandleW(L"kernel32.dll");
        if (kernel) {
            sg_pty_create = (sg_pty_create_t)(void*)GetProcAddress(kernel, "CreatePseudoConsole");
            sg_pty_resize = (sg_pty_resize_t)(void*)GetProcAddress(kernel, "ResizePseudoConsole");
            sg_pty_close = (sg_pty_close_t)(void*)GetProcAddress(kernel, "ClosePseudoConsole");
        }
        InitOnceComplete(&once, 0, NULL);
    }
    return sg_pty_create && sg_pty_resize && sg_pty_close ? 0 : ERROR_NOT_SUPPORTED;
}
/* A pseudo console kept for a program: closed by the pool of threads of the system as soon as
   the program ends (`wait`), so that the pipe of what it shows comes to its end then, as a
   terminal of Linux and macOS does, without waiting for `Process.wait`; under `lock`, which
   `resizeTerminal` takes too, so that it never resizes one closed. What names it to the calls of
   `System` is its address. */
typedef struct sg_pty_box { SRWLOCK lock; sg_hpcon console; HANDLE wait; } sg_pty_box;
static void sg_pty_box_close(sg_pty_box* box) {
    AcquireSRWLockExclusive(&box->lock);
    sg_hpcon console = box->console;
    box->console = NULL;
    ReleaseSRWLockExclusive(&box->lock);
    if (console) sg_pty_close(console);
}
static VOID CALLBACK sg_pty_ended(PVOID p, BOOLEAN timed_out) {
    (void)timed_out;
    sg_pty_box_close(p);
}
/* The box of a pseudo console just made for the program `process`; NULL when the system refused
   the wait, and the console is then closed only by `closeTerminal`. */
static sg_pty_box* sg_pty_keep(sg_hpcon console, HANDLE process) {
    sg_pty_box* box = calloc(1, sizeof *box);
    if (!box) abort();
    InitializeSRWLock(&box->lock);
    box->console = console;
    if (!RegisterWaitForSingleObject(&box->wait, process, sg_pty_ended, box, INFINITE, WT_EXECUTEONLYONCE | WT_EXECUTELONGFUNCTION))
        box->wait = NULL;
    return box;
}
/* `System.resizeTerminal` (2048): nothing once the program has ended. */
static int sg_term_resize(int64_t terminal, int32_t rows, int32_t columns) {
    sg_pty_box* box = (sg_pty_box*)(intptr_t)terminal;
    if (sg_pty_calls() || !box) return ERROR_NOT_SUPPORTED;
    COORD size = { (SHORT)columns, (SHORT)rows };
    HRESULT done = S_OK;
    AcquireSRWLockShared(&box->lock);
    if (box->console) done = sg_pty_resize(box->console, size);
    ReleaseSRWLockShared(&box->lock);
    return SUCCEEDED(done) ? 0 : (done & 0xFFFF0000) == 0x80070000 ? (int)(done & 0xFFFF) : ERROR_GEN_FAILURE;
}
/* `System.closeTerminal` (2042): the pseudo console ends, if the end of the program has not
   closed it already, and with it the pipe of what it shows once that has been read. The wait for
   the end is let go of first, its call back finished. */
static void sg_term_close(int64_t terminal) {
    sg_pty_box* box = (sg_pty_box*)(intptr_t)terminal;
    if (terminal == -1 || !box || sg_pty_calls()) return;
    if (box->wait) UnregisterWaitEx(box->wait, INVALID_HANDLE_VALUE);
    sg_pty_box_close(box);
    free(box);
}
/* `System.terminalSize` (2051): the window of the console the output of this program goes to. */
static int sg_term_size(int64_t* size) {
    CONSOLE_SCREEN_BUFFER_INFO info;
    if (!GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &info)) return SG_NOT_A_TERMINAL;
    size[0] = info.srWindow.Bottom - info.srWindow.Top + 1;
    size[1] = info.srWindow.Right - info.srWindow.Left + 1;
    return 0;
}
/* The modes of the console before the first raw mode (input, output, and whether the output is
   a console), put back at the end of the program (2050). */
static DWORD sg_term_first[2];
static bool sg_term_first_out;
static volatile LONG sg_term_kept = 0;
static void sg_term_back(void) {
    if (!sg_term_kept) return;
    SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), sg_term_first[0]);
    if (sg_term_first_out) SetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), sg_term_first[1]);
}
#ifndef ENABLE_VIRTUAL_TERMINAL_INPUT
#define ENABLE_VIRTUAL_TERMINAL_INPUT 0x0200
#endif
#ifndef ENABLE_VIRTUAL_TERMINAL_PROCESSING
#define ENABLE_VIRTUAL_TERMINAL_PROCESSING 0x0004
#endif
#ifndef DISABLE_NEWLINE_AUTO_RETURN
#define DISABLE_NEWLINE_AUTO_RETURN 0x0008
#endif
/* `System.terminalRaw` (2049): the console of the input of this program without line input,
   echo and Ctrl-C as a signal, giving keys as a terminal sends them; its output reads the
   sequences of a terminal and does not go back to the start of the line at `\n`. `saved`: the
   mode of the input, the mode of the output, and 1 when the output is a console. */
static int sg_term_raw(int64_t* saved, int64_t room) {
    if (room < 3) return SG_INVALID_INPUT;
    HANDLE in = GetStdHandle(STD_INPUT_HANDLE), out = GetStdHandle(STD_OUTPUT_HANDLE);
    DWORD in_mode = 0, out_mode = 0;
    if (!GetConsoleMode(in, &in_mode)) return SG_NOT_A_TERMINAL;
    bool console_out = GetConsoleMode(out, &out_mode) != 0;
    saved[0] = in_mode;
    saved[1] = out_mode;
    saved[2] = console_out ? 1 : 0;
    if (InterlockedCompareExchange(&sg_term_kept, 2, 0) == 0) {
        sg_term_first[0] = in_mode;
        sg_term_first[1] = out_mode;
        sg_term_first_out = console_out;
        atexit(sg_term_back);
        InterlockedExchange(&sg_term_kept, 1);
    }
    DWORD raw = (in_mode & ~(DWORD)(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT)) | ENABLE_VIRTUAL_TERMINAL_INPUT;
    if (!SetConsoleMode(in, raw)) return sg_win_error();
    if (console_out) SetConsoleMode(out, out_mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN);
    return 0;
}
/* `System.terminalRestore`: the modes `sg_term_raw` saved. */
static int sg_term_restore(const int64_t* saved, int64_t room) {
    if (room < 3) return SG_INVALID_INPUT;
    if (!SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), (DWORD)saved[0])) return SG_NOT_A_TERMINAL;
    if (saved[2]) SetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), (DWORD)saved[1]);
    return 0;
}
/* A handle of this program as one the program it starts inherits, or NULL for none. */
static HANDLE sg_proc_inherit(HANDLE h) {
    HANDLE copy = NULL;
    if (!h || h == INVALID_HANDLE_VALUE) return NULL;
    return DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &copy, 0, TRUE, DUPLICATE_SAME_ACCESS) ? copy : NULL;
}
/* Starts the program at `path`, its streams where `ways` says (see `SystemCall::Start`): `NUL`
   for nothing, the files of `paths`, the ends of pipes of a `Pipeline` (handles) in `ways[3]` and
   `ways[4]`. `ends` gets the ends of the pipes this program keeps, or -1. What was printed
   goes out first. Only the three streams reach the program (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`),
   inheritable only for the call. A word or a name with a quote in it, which cannot be written,
   and a `\r` or a `\n` for a batch file, are ERROR_INVALID_PARAMETER. */
static int sg_proc_spawn(sg_str path, const sg_string* words, int64_t count, sg_str folder, bool clear,
                         const sg_string* names, const sg_string* values, const bool* kept, int64_t changes,
                         const int64_t* ways, const sg_string* paths, HANDLE* process, DWORD* pid, int ends[3],
                         int64_t* tty) {
    for (int i = 0; i < 3; i++) ends[i] = -1;
    if (tty) tty[0] = tty[1] = tty[2] = -1;
    int code = 0;
    wchar_t* app = sg_wide(path, &code);
    if (!app) return code;
    sg_string line = SG_LIT("", 0);
    if (sg_proc_batch(app)) {
        /* `cmd.exe` from the folder of the system, never from `PATH`. */
        UINT n = GetSystemDirectoryW(NULL, 0);
        free(app);
        app = malloc(((size_t)n + 9) * sizeof(wchar_t));
        if (!app) abort();
        UINT len = GetSystemDirectoryW(app, n);
        memcpy(app + len, L"\\cmd.exe", 9 * sizeof(wchar_t));
        if ((path.len > 0 && memchr(path.ptr, '"', (size_t)path.len)) || (path.len > 0 && path.ptr[path.len - 1] == '\\')) code = ERROR_INVALID_PARAMETER;
        sg_put(&line, (const uint8_t*)"cmd.exe /e:ON /v:OFF /d /c \"\"", 29);
        sg_put(&line, path.ptr, path.len);
        sg_put(&line, (const uint8_t*)"\"", 1);
        for (int64_t i = 1; i < count && !code; i++) {
            sg_put(&line, (const uint8_t*)" ", 1);
            code = sg_proc_bat_arg(&line, words[i].ptr, words[i].len);
        }
        sg_put(&line, (const uint8_t*)"\"", 1);
    } else {
        /* The name is quoted and not escaped, as Rust writes it: a quote cannot be in it. */
        if (words[0].len > 0 && memchr(words[0].ptr, '"', (size_t)words[0].len)) code = ERROR_INVALID_PARAMETER;
        sg_put(&line, (const uint8_t*)"\"", 1);
        sg_put(&line, words[0].ptr, words[0].len);
        sg_put(&line, (const uint8_t*)"\"", 1);
        for (int64_t i = 1; i < count; i++) {
            sg_put(&line, (const uint8_t*)" ", 1);
            sg_proc_arg(&line, words[i].ptr, words[i].len);
        }
    }
    wchar_t* dir = NULL;
    if (!code && folder.len > 0) dir = sg_wide(folder, &code);
    /* A folder that is not there is `NotFound` and a file `NotDirectory`, as on Linux and macOS;
       Windows would say ERROR_DIRECTORY of both. */
    if (dir) {
        DWORD attributes = GetFileAttributesW(dir);
        if (attributes == INVALID_FILE_ATTRIBUTES) code = sg_win_error();
        else if (!(attributes & FILE_ATTRIBUTE_DIRECTORY)) code = ERROR_DIRECTORY;
    }
    if (code) {
        free(app);
        free(dir);
        sg_drop_string(&line);
        return code;
    }
    wchar_t* wline = sg_proc_wide(line.ptr, line.len);
    sg_drop_string(&line);
    wchar_t* env = sg_proc_env_block(clear, names, values, kept, changes);
    HANDLE given[3] = { NULL, NULL, NULL };
    SECURITY_ATTRIBUTES inherited = { sizeof inherited, NULL, TRUE };
    /* A pseudo console made for it (2043): the program has it as its console, and its three
       streams with it; its keys are written into one pipe and what it shows read from another,
       whose ends here are kept. */
    sg_hpcon console = NULL;
    sg_pty_box* kept_console = NULL;
    int keys = -1, screen = -1;
    HANDLE their_keys = NULL, their_screen = NULL;
    if (ways[8] != 0) {
        code = sg_pty_calls();
        if (!code) code = sg_proc_pipe(false, &keys, &their_keys);
        if (!code) code = sg_proc_pipe(true, &screen, &their_screen);
        if (!code) {
            COORD size = { (SHORT)ways[9], (SHORT)ways[8] };
            HRESULT made = sg_pty_create(size, their_keys, their_screen, 0, &console);
            if (FAILED(made)) code = (made & 0xFFFF0000) == 0x80070000 ? (int)(made & 0xFFFF) : ERROR_GEN_FAILURE;
        }
    }
    for (int i = 0; i < 3 && !code; i++) {
        int64_t way = ways[i];
        if (way == 7) {
            /* The pseudo console gives it. */
        } else if (way == 0) {
            given[i] = sg_proc_inherit(GetStdHandle(i == 0 ? STD_INPUT_HANDLE : i == 1 ? STD_OUTPUT_HANDLE : STD_ERROR_HANDLE));
        } else if ((i == 0 && (way == 2 || way == 3)) || (i > 0 && way == 1)) {
            code = sg_proc_pipe(i > 0, &ends[i], &given[i]);
        } else if ((i == 0 && way == 1) || (i > 0 && way == 2)) {
            given[i] = CreateFileW(L"NUL", i == 0 ? GENERIC_READ : GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &inherited, OPEN_EXISTING, 0, NULL);
            if (given[i] == INVALID_HANDLE_VALUE) { given[i] = NULL; code = sg_win_error(); }
        } else if ((i == 0 && way == 4) || (i > 0 && (way == 3 || way == 4))) {
            /* The file is opened here, before the program starts: one that cannot be is the error
               of the call. One written at its end has only the right to append, so that every
               write goes to the end. */
            wchar_t* name = sg_wide((sg_str){ paths[i].ptr, paths[i].len }, &code);
            if (name) {
                DWORD access = i == 0 ? GENERIC_READ : way == 3 ? GENERIC_WRITE : FILE_APPEND_DATA | SYNCHRONIZE;
                DWORD disposition = i == 0 ? OPEN_EXISTING : way == 3 ? CREATE_ALWAYS : OPEN_ALWAYS;
                given[i] = CreateFileW(name, access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, &inherited, disposition, FILE_ATTRIBUTE_NORMAL, NULL);
                if (given[i] == INVALID_HANDLE_VALUE) { given[i] = NULL; code = sg_win_error(); }
                free(name);
            }
        } else if (way == 5) {
            given[i] = sg_proc_inherit((HANDLE)(intptr_t)ways[i == 0 ? 3 : 4]);
            if (!given[i]) code = sg_win_error();
        } else if (i == 2 && way == 6) {
            /* `2>&1`: the standard error where the output goes. */
            given[2] = sg_proc_inherit(given[1]);
        }
    }
    if (!code) {
        HANDLE list[3];
        int listed = 0;
        for (int i = 0; i < 3; i++) if (given[i]) list[listed++] = given[i];
        int count_of = (listed ? 1 : 0) + (console ? 1 : 0);
        STARTUPINFOEXW start;
        memset(&start, 0, sizeof start);
        start.StartupInfo.cb = count_of ? sizeof start : sizeof start.StartupInfo;
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        start.StartupInfo.hStdInput = given[0];
        start.StartupInfo.hStdOutput = given[1];
        start.StartupInfo.hStdError = given[2];
        /* At a pseudo console the streams are its own. Handles that name none are given, or
           the program would get those of this one where they were sent elsewhere, and write
           there rather than to its console. */
        if (console) start.StartupInfo.hStdInput = start.StartupInfo.hStdOutput = start.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        void* attributes = NULL;
        if (count_of) {
            SIZE_T size = 0;
            InitializeProcThreadAttributeList(NULL, (DWORD)count_of, 0, &size);
            attributes = malloc(size);
            if (!attributes) abort();
            start.lpAttributeList = attributes;
            if (!InitializeProcThreadAttributeList(start.lpAttributeList, (DWORD)count_of, 0, &size))
                code = sg_win_error();
            if (!code && listed &&
                !UpdateProcThreadAttribute(start.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, list, (SIZE_T)listed * sizeof(HANDLE), NULL, NULL))
                code = sg_win_error();
            if (!code && console &&
                !UpdateProcThreadAttribute(start.lpAttributeList, 0, SG_ATTRIBUTE_PSEUDOCONSOLE, console, sizeof console, NULL, NULL))
                code = sg_win_error();
        }
        if (!code) {
            sg_out_flush();
            fflush(stderr);
            PROCESS_INFORMATION child;
            /* A group of its own (2023), or no console (`newSession`, 2024). */
            DWORD flags = CREATE_UNICODE_ENVIRONMENT | (count_of ? EXTENDED_STARTUPINFO_PRESENT : 0)
                        | (ways[5] != 0 ? CREATE_NEW_PROCESS_GROUP : 0) | (ways[6] ? DETACHED_PROCESS : 0);
            if (CreateProcessW(app, wline, NULL, NULL, listed > 0, flags, env, dir, &start.StartupInfo, &child)) {
                CloseHandle(child.hThread);
                *process = child.hProcess;
                *pid = child.dwProcessId;
                if (console) {
                    kept_console = sg_pty_keep(console, child.hProcess);
                }
            } else {
                code = sg_win_error();
            }
        }
        if (attributes) {
            DeleteProcThreadAttributeList(start.lpAttributeList);
            free(attributes);
        }
    }
    for (int i = 0; i < 3; i++) if (given[i]) CloseHandle(given[i]);
    /* The pseudo console holds its own of the ends it was given. */
    if (their_keys) CloseHandle(their_keys);
    if (their_screen) CloseHandle(their_screen);
    if (code) {
        for (int i = 0; i < 3; i++) if (ends[i] >= 0) { sg_sys_close(ends[i]); ends[i] = -1; }
        if (console) sg_pty_close(console);
        if (keys >= 0) sg_sys_close(keys);
        if (screen >= 0) sg_sys_close(screen);
    } else if (console) {
        if (tty) {
            tty[0] = screen;
            tty[1] = keys;
            tty[2] = (int64_t)(intptr_t)kept_console;
        } else {
            sg_term_close((int64_t)(intptr_t)kept_console);
            sg_sys_close(keys);
            sg_sys_close(screen);
        }
    }
    free(app);
    free(wline);
    free(env);
    free(dir);
    return code;
}
/* Writes `text` to the input of the program while what it writes to its output is read into
   `kept`, so that neither waits for the other: a call out on each end at once, overlapped,
   waited for together. A program that stops reading its input ends the writing, without an
   error. */
static int sg_proc_pump(int in, sg_str text, int out, sg_string* kept) {
    int code = 0;
    int64_t sent = 0;
    if (in >= 0 && text.len == 0) { sg_sys_close(in); in = -1; }
    OVERLAPPED wo, ro;
    memset(&wo, 0, sizeof wo);
    memset(&ro, 0, sizeof ro);
    wo.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
    ro.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!wo.hEvent || !ro.hEvent) abort();
    bool writing = false, reading = false;
    while (in >= 0 || out >= 0) {
        if (in >= 0 && !writing) {
            ResetEvent(wo.hEvent);
            int64_t left = text.len - sent;
            if (WriteFile(sg_handle(in), text.ptr + sent, left > 0x40000000 ? 0x40000000 : (DWORD)left, NULL, &wo) || GetLastError() == ERROR_IO_PENDING) writing = true;
            else { sg_sys_close(in); in = -1; }
        }
        if (out >= 0 && !reading) {
            sg_room(kept, 65536);
            ResetEvent(ro.hEvent);
            int64_t room = kept->cap - kept->len;
            if (ReadFile(sg_handle(out), kept->ptr + kept->len, room > 0x40000000 ? 0x40000000 : (DWORD)room, NULL, &ro) || GetLastError() == ERROR_IO_PENDING) {
                reading = true;
            } else {
                DWORD e = GetLastError();
                if (e != ERROR_BROKEN_PIPE && e != ERROR_HANDLE_EOF) code = e ? (int)e : ERROR_GEN_FAILURE;
                sg_sys_close(out);
                out = -1;
            }
        }
        HANDLE events[2];
        DWORD n = 0;
        if (writing) events[n++] = wo.hEvent;
        if (reading) events[n++] = ro.hEvent;
        if (n == 0) continue;
        WaitForMultipleObjects(n, events, FALSE, INFINITE);
        DWORD moved = 0;
        if (writing && WaitForSingleObject(wo.hEvent, 0) == WAIT_OBJECT_0) {
            writing = false;
            if (GetOverlappedResult(sg_handle(in), &wo, &moved, FALSE)) sent += moved;
            if (sent >= text.len || moved == 0) { sg_sys_close(in); in = -1; }
        }
        if (reading && WaitForSingleObject(ro.hEvent, 0) == WAIT_OBJECT_0) {
            reading = false;
            if (GetOverlappedResult(sg_handle(out), &ro, &moved, FALSE)) {
                kept->len += moved;
            } else {
                DWORD e = GetLastError();
                if (e != ERROR_BROKEN_PIPE && e != ERROR_HANDLE_EOF) code = e ? (int)e : ERROR_GEN_FAILURE;
                sg_sys_close(out);
                out = -1;
            }
        }
    }
    CloseHandle(wo.hEvent);
    CloseHandle(ro.hEvent);
    return code;
}
/* Waits for the program to end and lets go of its handle: `ended` gets 0 and its code, of 32
   bits; Windows ends a program with no signal. */
static int sg_proc_reap(int64_t child, int64_t* ended) {
    HANDLE h = (HANDLE)(intptr_t)child;
    WaitForSingleObject(h, INFINITE);
    DWORD code = 0;
    int failed = GetExitCodeProcess(h, &code) ? 0 : sg_win_error();
    CloseHandle(h);
    ended[0] = 0;
    ended[1] = (int32_t)code;
    return failed;
}
/* Whether a signal (by its number on Linux) leaves a running program as it is on Windows: those
   whose default on Linux and macOS does nothing to one (`WindowChange` 28, `Child` 17, `Continue`
   18) and those that pause it (`SIGSTOP` 19 and the three of a terminal, 20 to 22), since Windows
   pauses no program. */
static bool sg_proc_inert(int32_t number) {
    return number == 28 || (number >= 17 && number <= 22);
}
/* `System.signal`: Windows has no polite stop to send another program, so every signal but those
   `sg_proc_inert` names ends it with the code 1, as Rust's `kill` does. Once it has ended,
   nothing. */
static void sg_proc_signal(int64_t child, int32_t number) {
    if (sg_proc_inert(number)) return;
    TerminateProcess((HANDLE)(intptr_t)child, 1);
}
/* `System.tryWait`: 1 with `ended` as `sg_proc_reap` gives it, and the handle let go of, when the
   program has ended; 0 while it runs. */
static int sg_proc_try_reap(int64_t child, int64_t* ended, int* code) {
    DWORD state = WaitForSingleObject((HANDLE)(intptr_t)child, 0);
    if (state == WAIT_TIMEOUT) return 0;
    if (state != WAIT_OBJECT_0) { *code = sg_win_error(); return 0; }
    *code = sg_proc_reap(child, ended);
    return *code ? 0 : 1;
}
/* `System.detach`: the handle is let go of; Windows keeps nothing of a program that has ended
   once no handle names it. */
static void sg_proc_detach(int64_t child) {
    CloseHandle((HANDLE)(intptr_t)child);
}
/* `System.pipeEnds`: an anonymous pipe, neither end inherited until a start gives one. */
static int sg_proc_pipe_ends(int64_t* ends) {
    HANDLE r = NULL, w = NULL;
    if (!CreatePipe(&r, &w, NULL, 0)) return sg_win_error();
    ends[0] = (int64_t)(intptr_t)r;
    ends[1] = (int64_t)(intptr_t)w;
    return 0;
}
static void sg_proc_close_end(int64_t end) {
    if (end >= 0) CloseHandle((HANDLE)(intptr_t)end);
}
/* `System.processId`: this program (0), or the one that started it (1), from a snapshot of the
   programs of the system; 0 when it is not found. */
static int64_t sg_proc_id(int32_t which) {
    DWORD me = GetCurrentProcessId();
    if (which == 0) return me;
    HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snapshot == INVALID_HANDLE_VALUE) return 0;
    PROCESSENTRY32W entry;
    entry.dwSize = sizeof entry;
    int64_t parent = 0;
    for (BOOL more = Process32FirstW(snapshot, &entry); more; more = Process32NextW(snapshot, &entry)) {
        if (entry.th32ProcessID == me) { parent = entry.th32ParentProcessID; break; }
    }
    CloseHandle(snapshot);
    return parent;
}
/* `System.signalId`: as `sg_proc_signal`, to a program this one need not have started. None of
   that number is `NotFound`; one that has ended but is still known takes it as done. */
static int sg_proc_signal_id(int64_t id, int32_t number) {
    if (id <= 0 || id > 0xFFFFFFFFLL) return ERROR_FILE_NOT_FOUND;
    HANDLE h = OpenProcess(sg_proc_inert(number) ? SYNCHRONIZE : PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, (DWORD)id);
    if (!h) {
        DWORD e = GetLastError();
        return e == ERROR_INVALID_PARAMETER ? ERROR_FILE_NOT_FOUND : (int)e;
    }
    int code = 0;
    if (!sg_proc_inert(number) && !TerminateProcess(h, 1)) {
        code = sg_win_error();
        DWORD left = 0;
        if (GetExitCodeProcess(h, &left) && left != STILL_ACTIVE) code = 0;
    }
    CloseHandle(h);
    return code;
}
/* `System.signalGroup`: `Interrupt` (2) is Ctrl-Break to the group, the one event Windows sends
   a group made by `CREATE_NEW_PROCESS_GROUP`; another signal goes to the first program only, as
   `sg_proc_signal` sends it, until the slice of job objects. */
static void sg_proc_signal_group(int64_t child, int64_t group, int32_t number) {
    if (number == 2) (void)GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, (DWORD)group);
    else sg_proc_signal(child, number);
}
/* `System.waitChange`: Windows pauses no program, so the only change is its end. */
static int sg_proc_wait_change(int64_t child, bool block, int64_t* ended, int* code) {
    if (!block) return sg_proc_try_reap(child, ended, code);
    *code = sg_proc_reap(child, ended);
    return *code ? 0 : 1;
}
/* `System.terminalFront`: a console of Windows has no group in front; nothing. */
static int sg_term_front(int64_t group) {
    (void)group;
    return 0;
}
/* `System.run`: starts the program and waits for it to end. Its input is this program's (`input`
   0), nothing (1) or `text` (2); its output is a pipe read into `output` when it is given,
   otherwise this program's; its standard error is this program's. */
static int sg_proc_run(sg_str path, const sg_string* words, int64_t count, sg_str folder, bool clear,
                       const sg_string* names, const sg_string* values, const bool* kept, int64_t changes,
                       const int64_t* ways, sg_str text, const sg_string* paths, sg_string* output, int64_t* ended) {
    HANDLE child = NULL;
    DWORD pid = 0;
    int ends[3];
    int code = sg_proc_spawn(path, words, count, folder, clear, names, values, kept, changes, ways, paths, &child, &pid, ends, NULL);
    if (code) return code;
    int pumped = (ends[0] >= 0 || ends[1] >= 0) ? sg_proc_pump(ends[0], text, ends[1], output) : 0;
    code = sg_proc_reap((int64_t)(intptr_t)child, ended);
    return code ? code : pumped;
}
/* The text `input` gave a program that `start` started, written into its input by a thread of
   its own while the program runs, which then closes the pipe. A program that ends before it read
   all of it is no error. */
typedef struct { int fd; uint8_t* text; int64_t len; } sg_proc_feed;
static SG_THREAD_MAIN(sg_proc_feed_main, p) {
    sg_proc_feed* f = p;
    (void)sg_write_pipe(f->fd, f->text, f->len);
    sg_sys_close(f->fd);
    free(f->text);
    free(f);
    return SG_THREAD_END;
}
/* `System.start`: starts the program and goes on. Its input is this program's (`input` 0),
   nothing (1), `text` (2) or a pipe kept here (3); its output and its standard error are pipes kept
   here when `out` and `err` say so. `made` gets the number of the program, the ends kept here (the
   input, the output, the standard error, or -1) and its handle. */
static int sg_proc_start(sg_str path, const sg_string* words, int64_t count, sg_str folder, bool clear,
                         const sg_string* names, const sg_string* values, const bool* kept, int64_t changes,
                         const int64_t* ways, sg_str text, const sg_string* paths, int64_t* made) {
    HANDLE child = NULL;
    DWORD pid = 0;
    int ends[3];
    int64_t tty[3];
    int code = sg_proc_spawn(path, words, count, folder, clear, names, values, kept, changes, ways, paths, &child, &pid, ends, tty);
    if (code) return code;
    if (ways[0] == 2) {
        sg_proc_feed* f = malloc(sizeof *f);
        uint8_t* copy = malloc((size_t)text.len + 1);
        if (!f || !copy) abort();
        if (text.len > 0) memcpy(copy, text.ptr, (size_t)text.len);
        *f = (sg_proc_feed){ ends[0], copy, text.len };
        sg_thread thread;
        if (sg_thread_start(&thread, sg_proc_feed_main, f, true) != 0) {
            fprintf(stderr, "the system refused a thread to write the input of a program\n");
            abort();
        }
        ends[0] = -1;
    }
    made[0] = pid;
    for (int i = 0; i < 3; i++) made[i + 1] = ends[i];
    made[4] = (int64_t)(intptr_t)child;
    for (int i = 0; i < 3; i++) made[i + 5] = tty[i];
    return 0;
}
/* The writer of the input of a program that `start` started. */
static sg_writer sg_proc_writer(int64_t fd) {
    return (sg_writer){ (int)fd, 0, 0, { (uint8_t*)"", 0, 0 }, 1, 0, 0 };
}
#else
#include <limits.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
#include <sys/wait.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <dirent.h>
#if defined(__linux__)
#include <sys/epoll.h>
#include <sys/syscall.h>
#else
#include <sys/event.h>
#endif
#if defined(__APPLE__)
#include <libproc.h>
#endif
extern char** environ;

/* `System.executable(path)`: 1 for a file this program may run, 2 for a file that is there and
   may not be run, 0 for no file (a folder is none). A link is followed. */
static int64_t sg_proc_executable(sg_str path) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return 0;
    struct stat info;
    int64_t found = 0;
    if (stat(name, &info) == 0 && S_ISREG(info.st_mode)) found = access(name, X_OK) == 0 ? 1 : 2;
    free(name);
    return found;
}
/* A text as the system takes it, the bytes it stands for (`sg_name_unescape`, choice 1950). The
   language's own module has made sure no zero byte is in it; one that came would cut the text
   short without a word, so it ends the program instead (1956). */
static char* sg_proc_text(const uint8_t* ptr, int64_t len) {
    if (len > 0 && memchr(ptr, 0, (size_t)len)) abort();
    char* text = malloc((size_t)len + 1);
    if (!text) abort();
    int64_t n = sg_name_unescape(ptr, len, (uint8_t*)text);
    text[n] = 0;
    return text;
}
/* Whether the change at `at` is the last one of its name. */
static bool sg_proc_last(const sg_string* names, int64_t changes, int64_t at) {
    for (int64_t j = at + 1; j < changes; j++)
        if (names[j].len == names[at].len && memcmp(names[j].ptr, names[at].ptr, (size_t)names[at].len) == 0) return false;
    return true;
}
/* The environment the program gets: this program's, unless `clear`, without the names a change
   was made to, then the last value given to each name kept. Ended by NULL; the texts of this
   program's environment are not copied. */
static char** sg_proc_environment(bool clear, const sg_string* names, const sg_string* values, const bool* kept, int64_t changes, char*** made, int64_t* count) {
    int64_t own = 0;
    if (!clear) while (environ[own]) own++;
    char** table = malloc(sizeof(char*) * (size_t)(own + changes + 1));
    char** fresh = malloc(sizeof(char*) * (size_t)(changes + 1));
    if (!table || !fresh) abort();
    int64_t n = 0, m = 0;
    /* The names as the system writes them (choice 1950). */
    char** plain = malloc(sizeof(char*) * (size_t)(changes + 1));
    if (!plain) abort();
    for (int64_t j = 0; j < changes; j++) plain[j] = sg_proc_text(names[j].ptr, names[j].len);
    for (int64_t i = 0; i < own; i++) {
        const char* entry = environ[i];
        const char* equals = strchr(entry, '=');
        size_t len = equals ? (size_t)(equals - entry) : strlen(entry);
        bool changed = false;
        for (int64_t j = 0; j < changes && !changed; j++) changed = strlen(plain[j]) == len && memcmp(plain[j], entry, len) == 0;
        if (!changed) table[n++] = environ[i];
    }
    for (int64_t j = 0; j < changes; j++) {
        if (!kept[j] || !sg_proc_last(names, changes, j)) continue;
        char* value = sg_proc_text(values[j].ptr, values[j].len);
        size_t name_len = strlen(plain[j]), value_len = strlen(value);
        char* entry = malloc(name_len + value_len + 2);
        if (!entry) abort();
        memcpy(entry, plain[j], name_len);
        entry[name_len] = '=';
        memcpy(entry + name_len + 1, value, value_len + 1);
        free(value);
        table[n++] = entry;
        fresh[m++] = entry;
    }
    for (int64_t j = 0; j < changes; j++) free(plain[j]);
    free(plain);
    table[n] = NULL;
    *made = fresh;
    *count = m;
    return table;
}
/* A pipe whose ends are not handed to the programs this one starts. */
static int sg_proc_pipe(int ends[2]) {
#if defined(__linux__)
    return pipe2(ends, O_CLOEXEC) == 0 ? 0 : sg_os_error();
#else
    if (pipe(ends) != 0) return sg_os_error();
    fcntl(ends[0], F_SETFD, FD_CLOEXEC);
    fcntl(ends[1], F_SETFD, FD_CLOEXEC);
    return 0;
#endif
}
/* Writes `text` to the input of the program while what it writes to its output is read into
   `kept`, so that neither waits for the other. A program that stops reading its
   input ends the writing without an error: a pipe nobody reads gives EPIPE, not the signal,
   which macOS leaves out for the pipe and Linux holds back on this thread and takes away. */
static int sg_proc_pump(int in, sg_str text, int out, sg_string* kept) {
    int code = 0;
    int64_t sent = 0;
    if (in >= 0) {
        fcntl(in, F_SETFL, fcntl(in, F_GETFL) | O_NONBLOCK);
#ifdef F_SETNOSIGPIPE
        fcntl(in, F_SETNOSIGPIPE, 1);
#endif
        if (text.len == 0) { close(in); in = -1; }
    }
#ifndef F_SETNOSIGPIPE
    sigset_t pipe_signal, before, pending;
    sigemptyset(&pipe_signal);
    sigaddset(&pipe_signal, SIGPIPE);
    pthread_sigmask(SIG_BLOCK, &pipe_signal, &before);
    sigpending(&pending);
    bool held = sigismember(&pending, SIGPIPE);
#endif
    while (in >= 0 || out >= 0) {
        struct pollfd waits[2];
        int n = 0;
        if (in >= 0) waits[n++] = (struct pollfd){ in, POLLOUT, 0 };
        if (out >= 0) waits[n++] = (struct pollfd){ out, POLLIN, 0 };
        if (poll(waits, (nfds_t)n, -1) < 0) {
            if (errno == EINTR) continue;
            code = sg_os_error();
            break;
        }
        for (int i = 0; i < n; i++) {
            if (!waits[i].revents) continue;
            if (waits[i].fd == in) {
                ssize_t put = write(in, text.ptr + sent, sg_call_most(text.len - sent));
                if (put < 0 && (errno == EINTR || errno == EAGAIN)) continue;
                if (put > 0) sent += put;
                if (put < 0 || sent == text.len) { close(in); in = -1; }
            } else {
                sg_room(kept, 65536);
                ssize_t got = read(out, kept->ptr + kept->len, sg_call_most(kept->cap - kept->len));
                if (got < 0 && errno == EINTR) continue;
                if (got < 0) { code = sg_os_error(); close(out); out = -1; }
                else if (got == 0) { close(out); out = -1; }
                else kept->len += got;
            }
        }
    }
    if (in >= 0) close(in);
    if (out >= 0) close(out);
#ifndef F_SETNOSIGPIPE
    if (!held) {
        sigpending(&pending);
        if (sigismember(&pending, SIGPIPE)) {
            int taken;
            sigwait(&pipe_signal, &taken);
        }
    }
    pthread_sigmask(SIG_SETMASK, &before, NULL);
#endif
    return code;
}
#if defined(__linux__) && !(defined(__GLIBC__) && (__GLIBC__ > 2 || (__GLIBC__ == 2 && __GLIBC_MINOR__ >= 34))) && !SG_LIBRARY
#include <dirent.h>
#include <limits.h>
#include <sys/syscall.h>
/* A C library that cannot close them in the spawned program (musl, glibc before 2.34): what this
   program was handed open, or C code of its own opened without close-on-exec, is marked
   close-on-exec before each start (choice 1932). Linux 5.11 does it in one call; before, each
   descriptor in /proc/self/fd is marked, and without /proc each number up to the limit of open
   files. A library leaves the descriptors of the program it is in as they are: they are not its. */
static void sg_proc_close_on_exec(void) {
    if (syscall(436 /* close_range, the same number on every machine */, 3u, ~0u, 4u /* CLOSE_RANGE_CLOEXEC */) == 0) return;
    DIR* d = opendir("/proc/self/fd");
    if (d) {
        int self = dirfd(d);
        struct dirent* e;
        while ((e = readdir(d))) {
            char* end;
            long fd = strtol(e->d_name, &end, 10);
            if (end == e->d_name || *end || fd < 3 || fd > INT_MAX || fd == self) continue;
            int flags = fcntl((int)fd, F_GETFD);
            if (flags >= 0 && !(flags & FD_CLOEXEC)) fcntl((int)fd, F_SETFD, flags | FD_CLOEXEC);
        }
        closedir(d);
        return;
    }
    long most = sysconf(_SC_OPEN_MAX);
    if (most < 0 || most > 1048576) most = 1048576;
    for (int fd = 3; fd < (int)most; fd++) {
        int flags = fcntl(fd, F_GETFD);
        if (flags >= 0 && !(flags & FD_CLOEXEC)) fcntl(fd, F_SETFD, flags | FD_CLOEXEC);
    }
}
#define SG_PROC_CLOSE_ON_EXEC 1
#endif
/* A descriptor above the three streams, so that `posix_spawn` moves it onto one of them: a dup2
   of a descriptor onto itself would leave its close-on-exec mark on. One made here is put into
   `made`, to be closed after the start. */
static int sg_proc_high(int fd, int* made) {
    if (fd < 0 || fd > 2) return fd;
    int high = fcntl(fd, F_DUPFD_CLOEXEC, 3);
    if (high >= 0) *made = high;
    return high;
}
/* The file a stream of a program is sent to or read from (`ways` 4 for the input, 3 and 4 for the
   output and the standard error), opened here before the program starts, so that one that cannot
   be is the error of the call. */
static int sg_proc_open(int64_t way, bool input, sg_string path, int* fd) {
    int flags = input ? O_RDONLY : O_WRONLY | O_CREAT | (way == 3 ? O_TRUNC : O_APPEND);
    if ((input && way != 4) || (!input && way != 3 && way != 4)) return 0;
    int code = 0;
    char* name = sg_path((sg_str){ path.ptr, path.len }, &code);
    if (!name) return code;
    do { *fd = open(name, flags | O_CLOEXEC | O_NOCTTY, 0666); } while (*fd < 0 && errno == EINTR);
    free(name);
    return *fd < 0 ? sg_os_error() : 0;
}
/* The descriptors this program has open from 3 up, for a child made by `fork` to mark
   close-on-exec before it runs the program, which may not read a folder there: on Linux from
   /proc/self/fd (the child first tries `close_range`, which needs no list). NULL with `*count`
   -1 when none could be read: the child then marks every number up to the limit of open files.
   On macOS the child asks the system itself (`sg_proc_child`), and this only gives it the room
   for the answer, `*room_bytes` long: a list made here would not hold what another thread opens
   between the list and the `fork`, a socket still without its close-on-exec mark among them. */
/* Whether `close_range` marks descriptors close-on-exec here (Linux 5.11 and later, and not
   refused by a filter of system calls), asked once on a range no descriptor is in: the child of
   `sg_proc_fork` then needs no list of the open ones, which reading `/proc/self/fd` before each
   `fork` would cost. */
static bool sg_proc_close_range_works(void) {
#if defined(__linux__)
    static int works = -1;
    int known = __atomic_load_n(&works, __ATOMIC_RELAXED);
    if (known < 0) {
        known = syscall(436 /* close_range */, (unsigned)INT_MAX - 1, (unsigned)INT_MAX - 1, 4u /* CLOSE_RANGE_CLOEXEC */) == 0;
        __atomic_store_n(&works, known, __ATOMIC_RELAXED);
    }
    return known == 1;
#else
    return false;
#endif
}
static void* sg_proc_open_fds(int64_t* count, int* room_bytes) {
    *count = -1;
    *room_bytes = 0;
#if defined(__APPLE__)
    int bytes = proc_pidinfo(getpid(), PROC_PIDLISTFDS, 0, NULL, 0);
    if (bytes <= 0) return NULL;
    /* Room for some opened meanwhile, and for one more than the child finds, so that it sees
       its list was whole. */
    bytes += 65 * (int)sizeof(struct proc_fdinfo);
    void* room = malloc((size_t)bytes);
    if (!room) abort();
    *room_bytes = bytes;
    return room;
#else
    DIR* d = opendir("/proc/self/fd");
    if (!d) return NULL;
    int64_t m = 0, room = 64;
    int* fds = malloc(sizeof(int) * (size_t)room);
    if (!fds) abort();
    int self = dirfd(d);
    struct dirent* e;
    while ((e = readdir(d))) {
        char* end;
        long fd = strtol(e->d_name, &end, 10);
        if (end == e->d_name || *end || fd < 3 || fd > INT_MAX || fd == self) continue;
        if (m == room) {
            room *= 2;
            fds = realloc(fds, sizeof(int) * (size_t)room);
            if (!fds) abort();
        }
        fds[m++] = (int)fd;
    }
    closedir(d);
    *count = m;
    return fds;
#endif
}
#if defined(__APPLE__)
/* What a program at a terminal made for it wrote is kept until it is read (2675). macOS throws
   away what is left unread in a terminal once no one holds the end the program got, and a program
   that leads its session does not end before what it wrote has been read: so this program keeps a
   copy of that end (`held`), and a thread of its own (`sg_pty_relay_main`) reads the end kept here
   (`from`) as soon as there is something and writes it into a pipe, whose other end is the reader
   the program is given. The thread waits on both the terminal and the end of the program, in one
   kqueue. When the program has ended, what is left is read and the copy let go of; the terminal
   then comes to its end once no other program holds it, and so does the pipe. Should the reader
   be let go of first, what comes is read and dropped, so that the program is never held up. On
   Linux the terminal keeps what was not read, and the reader is the end kept here. */
typedef struct { int from, held, out, kq; bool ended; } sg_pty_relay;
static void sg_pty_forward(sg_pty_relay* r, const uint8_t* bytes, ssize_t len) {
    for (ssize_t done = 0; done < len && r->out >= 0;) {
        ssize_t wrote = write(r->out, bytes + done, (size_t)(len - done));
        if (wrote > 0) done += wrote;
        else if (wrote < 0 && errno == EINTR) continue;
        else { close(r->out); r->out = -1; }
    }
}
static void* sg_pty_relay_main(void* arg) {
    sg_pty_relay* r = arg;
    uint8_t block[16384];
    /* Once the program has ended, what is left is read without waiting, and when nothing is, the
       copy is let go of. The kqueue says what is left: `FIONREAD` on this end says 0. */
    const struct timespec now = { 0, 0 };
    for (;;) {
        bool leaving = r->ended && r->held >= 0;
        struct kevent seen;
        int n = kevent(r->kq, NULL, 0, &seen, 1, leaving ? &now : NULL);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) break;
        if (n == 0) {
            if (leaving) { close(r->held); r->held = -1; }
            continue;
        }
        if (seen.filter == EVFILT_PROC) { r->ended = true; continue; }
        ssize_t got = read(r->from, block, sizeof block);
        if (got < 0 && errno == EINTR) continue;
        /* The end, or EIO: no program holds the end it got any more. */
        if (got <= 0) break;
        sg_pty_forward(r, block, got);
    }
    if (r->held >= 0) close(r->held);
    if (r->out >= 0) close(r->out);
    close(r->from);
    close(r->kq);
    (free)(r);
    return NULL;
}
/* The reader of the terminal of the program `child`: the end of a pipe its thread writes into,
   which takes `from` and `held`; or, when the system refused a pipe, a kqueue or a thread, `from`
   itself, `held` let go of, as before 2675. */
static int sg_pty_relay_start(int from, int held, pid_t child) {
    int ends[2] = { -1, -1 };
    int kq = -1;
    sg_pty_relay* r = NULL;
    if (sg_proc_pipe(ends) == 0 && (kq = kqueue()) >= 0) {
        fcntl(kq, F_SETFD, FD_CLOEXEC);
        fcntl(ends[1], F_SETNOSIGPIPE, 1);
        struct kevent change;
        EV_SET(&change, from, EVFILT_READ, EV_ADD, 0, 0, NULL);
        if (kevent(kq, &change, 1, NULL, 0, NULL) == 0) {
            /* The thread may outlive the run, which counts only what the program took. */
            r = (malloc)(sizeof *r);
            if (!r) abort();
            /* A program that has ended already cannot be watched (ESRCH): it is taken as ended. */
            EV_SET(&change, child, EVFILT_PROC, EV_ADD | EV_ONESHOT, NOTE_EXIT, 0, NULL);
            bool ended = kevent(kq, &change, 1, NULL, 0, NULL) != 0;
            *r = (sg_pty_relay){ from, held, ends[1], kq, ended };
            sg_thread thread;
            if (sg_thread_start(&thread, sg_pty_relay_main, r, true) == 0) return ends[0];
            (free)(r);
        }
    }
    if (kq >= 0) close(kq);
    if (ends[0] >= 0) { close(ends[0]); close(ends[1]); }
    close(held);
    return from;
}
#endif
/* A pseudo terminal of `rows` and `columns` (2043): the end kept here (`master`) and the end a
   program gets (`slave`), both close-on-exec, neither the terminal of this program; `name` (128
   bytes) gets the path of the end a program gets. */
static int sg_proc_pty(int64_t rows, int64_t columns, int* master, int* slave, char* name) {
    /* macOS under load has refused a new terminal with a code that is no code of the system
       (-6, once in some two thousand starts): tried again, at most three times in all (2676). A
       code of the system is the error at once. */
    int m;
    for (int tries = 1;; tries++) {
        m = posix_openpt(O_RDWR | O_NOCTTY);
        if (m >= 0 || errno > 0 || tries == 3) break;
    }
    if (m < 0) return sg_os_error();
    fcntl(m, F_SETFD, FD_CLOEXEC);
    int code = 0;
    if (grantpt(m) != 0 || unlockpt(m) != 0) code = sg_os_error();
#if defined(__linux__)
    if (!code) code = ptsname_r(m, name, 128);
#else
    if (!code && ioctl(m, TIOCPTYGNAME, name) != 0) code = sg_os_error();
#endif
    int s = -1;
    if (!code) {
        do { s = open(name, O_RDWR | O_NOCTTY | O_CLOEXEC); } while (s < 0 && errno == EINTR);
        if (s < 0) code = sg_os_error();
    }
    struct winsize size = { (unsigned short)rows, (unsigned short)columns, 0, 0 };
    if (!code && ioctl(m, TIOCSWINSZ, &size) != 0) code = sg_os_error();
    if (code) {
        if (s >= 0) close(s);
        close(m);
        return code;
    }
    *master = m;
    *slave = s;
    return 0;
}
/* `System.resizeTerminal` (2048): the program at it gets `SIGWINCH`. */
static int sg_term_resize(int64_t terminal, int32_t rows, int32_t columns) {
    struct winsize size = { (unsigned short)rows, (unsigned short)columns, 0, 0 };
    return ioctl((int)terminal, TIOCSWINSZ, &size) == 0 ? 0 : sg_os_error();
}
/* `System.closeTerminal`: the end kept to resize it. */
static void sg_term_close(int64_t terminal) {
    if (terminal >= 0) close((int)terminal);
}
/* `System.terminalSize` (2051): of the output of this program; ENOTTY when it is no terminal. */
static int sg_term_size(int64_t* size) {
    struct winsize got;
    if (ioctl(1, TIOCGWINSZ, &got) != 0) return ENOTTY;
    size[0] = got.ws_row;
    size[1] = got.ws_col;
    return 0;
}
/* The settings of the terminal before the first raw mode, which the end of the program (a panic
   too, which ends with `exit`) and an ending signal with no listener put back (2050). */
static struct termios sg_term_first;
static volatile sig_atomic_t sg_term_kept = 0;
static void sg_term_back(void) {
    if (sg_term_kept) tcsetattr(0, TCSANOW, &sg_term_first);
}
/* An ending signal while the terminal is raw: the settings go back, then the signal does what
   it does by default. `tcsetattr`, `signal` and `raise` are safe in a handler. */
static void sg_term_ending(int number) {
    int saved = errno;
    sg_term_back();
    signal(number, SIG_DFL);
    raise(number);
    errno = saved;
}
/* `System.terminalRaw` (2049): the terminal of the input of this program made raw, as
   `cfmakeraw` makes it; its settings before go into `saved` (a `struct termios` fits in 128
   bytes on Linux and macOS). ENOTTY when the input is no terminal. */
static int sg_term_raw(int64_t* saved, int64_t room) {
    struct termios before;
    if ((size_t)room * sizeof(int64_t) < sizeof before) return EINVAL;
    if (tcgetattr(0, &before) != 0) return ENOTTY;
    memcpy(saved, &before, sizeof before);
    if (!sg_term_kept) {
        sg_term_first = before;
        sg_term_kept = 1;
        atexit(sg_term_back);
        /* Only the signals that would end the program as they are, with no listener. */
        int ending[] = { SIGHUP, SIGINT, SIGQUIT, SIGTERM };
        for (int i = 0; i < 4; i++) {
            struct sigaction now;
            if (sigaction(ending[i], NULL, &now) == 0 && now.sa_handler == SIG_DFL && !(now.sa_flags & SA_SIGINFO)) {
                struct sigaction put;
                memset(&put, 0, sizeof put);
                put.sa_handler = sg_term_ending;
                sigemptyset(&put.sa_mask);
                sigaction(ending[i], &put, NULL);
            }
        }
    }
    struct termios raw = before;
    cfmakeraw(&raw);
    return tcsetattr(0, TCSANOW, &raw) == 0 ? 0 : sg_os_error();
}
/* `System.terminalRestore`: the settings `sg_term_raw` saved. */
static int sg_term_restore(const int64_t* saved, int64_t room) {
    struct termios before;
    if ((size_t)room * sizeof(int64_t) < sizeof before) return EINVAL;
    memcpy(&before, saved, sizeof before);
    return tcsetattr(0, TCSANOW, &before) == 0 ? 0 : ENOTTY;
}
/* The child of `sg_proc_fork` (2034): only calls a child of a program with threads may make
   between `fork` and `exec`. Every signal is held off until the program runs, so no handler of
   this program runs here. It goes into its group (or session), puts that group in front at the
   terminal `tty` while `SIGTTOU` is held, gives the three signals of a terminal back their
   default so that Ctrl-Z pauses it, moves its streams into place, goes to its folder, marks the
   other descriptors close-on-exec and runs the program. What fails is written into `report`
   (close-on-exec, so the parent reads nothing once the program runs). `listed` is what
   `sg_proc_open_fds` gave: the descriptors on Linux (`fd_count` of them), on macOS the room
   (`room_bytes`) for the list the child asks for here, where no other thread opens one. */
static void sg_proc_child(const char* program, char** argv, char** envp, const char* dir, const int onto[3],
                          bool error_to_output, const int64_t* ways, int tty, int own_tty, int report, void* listed,
                          int64_t fd_count, int room_bytes, int most) {
    int failed = 0;
    if (ways[6]) {
        if (setsid() < 0) failed = errno;
    } else if (ways[5] != 0 && setpgid(0, ways[5] < 0 ? 0 : (pid_t)ways[5]) != 0) {
        failed = errno;
    }
    /* A terminal made for it (2044) is the controlling one of the session it made. */
    if (!failed && own_tty >= 0 && ioctl(own_tty, TIOCSCTTY, 0) != 0) failed = errno;
    if (!failed && tty >= 0 && tcsetpgrp(tty, getpgrp()) != 0) failed = errno;
    if (!failed) {
        struct sigaction plain;
        memset(&plain, 0, sizeof plain);
        plain.sa_handler = SIG_DFL;
        sigemptyset(&plain.sa_mask);
        int defaults[] = { SIGPIPE, SIGTSTP, SIGTTIN, SIGTTOU };
        for (int i = 0; i < 4; i++) sigaction(defaults[i], &plain, NULL);
    }
    for (int i = 0; i < 3 && !failed; i++) {
        int fd = onto[i];
        if (fd == -2) {
            do { fd = open("/dev/null", i == 0 ? O_RDONLY : O_WRONLY); } while (fd < 0 && errno == EINTR);
            if (fd < 0) { failed = errno; break; }
            if (fd != i) {
                if (dup2(fd, i) < 0) failed = errno;
                close(fd);
            }
        } else if (fd >= 0) {
            if (dup2(fd, i) < 0) failed = errno;
        } else if (i == 2 && error_to_output) {
            if (dup2(1, 2) < 0) failed = errno;
        }
    }
    if (!failed && dir && chdir(dir) != 0) failed = errno;
    if (!failed) {
#if defined(__linux__)
        bool marked = syscall(436 /* close_range */, 3u, ~0u, 4u /* CLOSE_RANGE_CLOEXEC */) == 0;
        (void)room_bytes;
#elif defined(__APPLE__)
        /* One call of the system into room made before the `fork`. A list that fills the room
           may have been cut short: every number is marked then. */
        bool marked = false;
        int bytes = listed ? proc_pidinfo(getpid(), PROC_PIDLISTFDS, 0, listed, room_bytes) : 0;
        if (bytes > 0 && bytes < room_bytes) {
            const struct proc_fdinfo* seen = listed;
            for (int i = 0; i < bytes / (int)sizeof(struct proc_fdinfo); i++) {
                if (seen[i].proc_fd > 2 && seen[i].proc_fd != report) fcntl(seen[i].proc_fd, F_SETFD, FD_CLOEXEC);
            }
            marked = true;
        }
#else
        bool marked = false;
        (void)room_bytes;
#endif
        if (!marked && fd_count >= 0) {
            const int* fds = listed;
            for (int64_t i = 0; i < fd_count; i++) if (fds[i] != report) fcntl(fds[i], F_SETFD, FD_CLOEXEC);
        } else if (!marked) {
            for (int fd = 3; fd < most; fd++) if (fd != report) fcntl(fd, F_SETFD, FD_CLOEXEC);
        }
        sigset_t none;
        sigemptyset(&none);
        sigprocmask(SIG_SETMASK, &none, NULL);
        execve(program, argv, envp);
        failed = errno;
    }
    ssize_t written;
    do { written = write(report, &failed, sizeof failed); } while (written < 0 && errno == EINTR);
    _exit(127);
}
/* Starts the program with `fork` and `exec` rather than `posix_spawn`, for a program to be put in
   front at the terminal of this one (`Command.foreground`, 2034): `posix_spawn` cannot do that
   before the program runs, and one that read the terminal first would be paused. The group is
   in front before the program runs a single step. So is one at a terminal made for it on macOS
   (`own_tty`, 2045), which `posix_spawn` cannot make its controlling terminal there. What the
   child could not do is the error of the call; the child is then taken away. */
static int sg_proc_fork(const char* program, char** argv, char** envp, const char* dir, const int onto[3],
                        bool error_to_output, const int64_t* ways, int own_tty, pid_t* child) {
    int tty = -1;
    if (ways[7]) {
        do { tty = open("/dev/tty", O_RDWR | O_NOCTTY | O_CLOEXEC); } while (tty < 0 && errno == EINTR);
        if (tty < 0) return ENOTTY;
    }
    int report[2];
    int code = sg_proc_pipe(report);
    if (code) { if (tty >= 0) close(tty); return code; }
    /* No list (-1) where `close_range` works: should it fail in the child all the same, every
       number up to the limit is marked. */
    int64_t fd_count = -1;
    int room_bytes = 0;
    void* fds = sg_proc_close_range_works() ? NULL : sg_proc_open_fds(&fd_count, &room_bytes);
    long most = sysconf(_SC_OPEN_MAX);
    if (most < 0 || most > 1048576) most = 1048576;
    sigset_t all, before;
    sigfillset(&all);
    pthread_sigmask(SIG_SETMASK, &all, &before);
    sg_out_flush();
    fflush(stderr);
    pid_t pid = fork();
    if (pid == 0) sg_proc_child(program, argv, envp, dir, onto, error_to_output, ways, tty, own_tty, report[1], fds, fd_count, room_bytes, (int)most);
    int forked = errno;
    pthread_sigmask(SIG_SETMASK, &before, NULL);
    close(report[1]);
    if (tty >= 0) close(tty);
    free(fds);
    if (pid < 0) {
        close(report[0]);
        return forked;
    }
    int failed = 0;
    ssize_t got;
    do { got = read(report[0], &failed, sizeof failed); } while (got < 0 && errno == EINTR);
    close(report[0]);
    if (got == (ssize_t)sizeof failed) {
        int status;
        while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {}
        return failed ? failed : EIO;
    }
    *child = pid;
    return 0;
}
/* Starts the program at `path` with `posix_spawn`, its streams where `ways` says (see
   `SystemCall::Start`): `paths` names the files, `ways[3]` and `ways[4]` the ends of pipes of a
   `Pipeline`. `ways[5]` puts it into a new group of its own (-1) or the group of that number,
   `ways[6]` into a session of its own (2023, 2024), and `ways[7]` in front at the terminal of
   this program, which `sg_proc_fork` does. `ways[8]` and `ways[9]` are the rows and the columns
   of a pseudo terminal made for it (2043), which the streams of way 7 go to, started by
   `sg_proc_fork` on macOS (2045) and by `posix_spawn` on Linux (2054). `ends` gets the ends of the pipes this program keeps (the input, the output,
   the standard error), or -1; `tty` (when given) the end of its terminal read here, the one
   written and the one kept to resize it, or -1. What was printed goes out first. Only 0, 1 and
   2 reach the program: every other descriptor of the runtime is opened close-on-exec, and on
   macOS the spawn closes every descriptor it is not told to keep, with glibc 2.34 the spawn
   closes those above 2, and with another C library on Linux they are marked close-on-exec
   first. */
static int sg_proc_spawn(sg_str path, const sg_string* words, int64_t count, sg_str folder, bool clear,
                         const sg_string* names, const sg_string* values, const bool* kept, int64_t changes,
                         const int64_t* ways, const sg_string* paths, pid_t* child, int ends[3], int64_t* tty) {
    char* program = sg_proc_text(path.ptr, path.len);
    char** argv = malloc(sizeof(char*) * (size_t)(count + 1));
    if (!argv) abort();
    for (int64_t i = 0; i < count; i++) argv[i] = sg_proc_text(words[i].ptr, words[i].len);
    argv[count] = NULL;
    char* dir = folder.len > 0 ? sg_proc_text(folder.ptr, folder.len) : NULL;
    char** made = NULL;
    int64_t fresh = 0;
    char** envp = sg_proc_environment(clear, names, values, kept, changes, &made, &fresh);
    int pipes[3][2] = { { -1, -1 }, { -1, -1 }, { -1, -1 } };
    bool asked[3] = { ways[0] == 2 || ways[0] == 3, ways[1] == 1, ways[2] == 1 };
    int files[3] = { -1, -1, -1 };
    /* Descriptors made here only to be moved onto a stream: closed once the program has started. */
    int temps[6] = { -1, -1, -1, -1, -1, -1 };
    int code = 0;
    for (int i = 0; i < 3 && !code; i++)
        if (asked[i]) code = sg_proc_pipe(pipes[i]);
    for (int i = 0; i < 3 && !code; i++) code = sg_proc_open(ways[i], i == 0, paths[i], &files[i]);
    /* A pseudo terminal made for it: the end kept here and the end it gets. */
    int master = -1, slave = -1;
    char slave_name[128] = { 0 };
    if (!code && ways[8] != 0) code = sg_proc_pty(ways[8], ways[9], &master, &slave, slave_name);
    /* What goes onto each stream: a descriptor above 2, the null device (-2), or this program's
       own (-1). */
    int onto[3] = { -1, -1, -1 };
    if (!code) {
        if (ways[0] == 1) onto[0] = -2;
        else if (asked[0]) onto[0] = pipes[0][0];
        else if (ways[0] == 4) onto[0] = files[0];
        else if (ways[0] == 5) onto[0] = (int)ways[3];
        else if (ways[0] == 7) onto[0] = slave;
        for (int i = 1; i < 3; i++) {
            if (ways[i] == 2) onto[i] = -2;
            else if (asked[i]) onto[i] = pipes[i][1];
            else if (ways[i] == 3 || ways[i] == 4) onto[i] = files[i];
            else if (i == 1 && ways[i] == 5) onto[i] = (int)ways[4];
            else if (ways[i] == 7) onto[i] = slave;
        }
        for (int i = 0; i < 3 && !code; i++) {
            if (onto[i] >= 0) {
                onto[i] = sg_proc_high(onto[i], &temps[i]);
                if (onto[i] < 0) code = sg_os_error();
            }
        }
    }
    bool fork_path = ways[7] != 0 || ways[8] != 0;
#if !defined(POSIX_SPAWN_SETSID)
    /* A C library without the flag (glibc before 2.26): the session is made by the child of a
       `fork`. */
    fork_path = fork_path || ways[6] != 0;
#elif defined(__linux__)
    /* On Linux a terminal made for it is started by `posix_spawn` as well (2054): the session is
       made first, and the end of the terminal opened by its path in it without `O_NOCTTY` becomes
       its controlling terminal, as `TIOCSCTTY` makes it. */
    fork_path = ways[7] != 0;
#endif
    if (!code && fork_path) {
        code = sg_proc_fork(program, argv, envp, dir, onto, ways[2] == 6, ways, slave, child);
    } else if (!code) {
        posix_spawn_file_actions_t actions;
        posix_spawnattr_t attr;
        posix_spawn_file_actions_init(&actions);
        posix_spawnattr_init(&attr);
        sigset_t none, plain;
        sigemptyset(&none);
        sigemptyset(&plain);
        sigaddset(&plain, SIGPIPE);
        short flags = POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF;
#ifdef POSIX_SPAWN_CLOEXEC_DEFAULT
        flags |= POSIX_SPAWN_CLOEXEC_DEFAULT;
        for (int fd = 0; fd < 3; fd++) posix_spawn_file_actions_addinherit_np(&actions, fd);
#endif
        /* A session of its own makes a group of its own too; a group may not be set after. */
#ifdef POSIX_SPAWN_SETSID
        if (ways[6]) flags |= POSIX_SPAWN_SETSID;
        else
#endif
        if (ways[5] != 0) {
            flags |= POSIX_SPAWN_SETPGROUP;
            posix_spawnattr_setpgroup(&attr, ways[5] < 0 ? 0 : (pid_t)ways[5]);
        }
        posix_spawnattr_setflags(&attr, flags);
        posix_spawnattr_setsigmask(&attr, &none);
        /* At a terminal of its own Ctrl-Z pauses it, as the child of `sg_proc_fork` sets. */
        if (slave >= 0) {
            sigaddset(&plain, SIGTSTP);
            sigaddset(&plain, SIGTTIN);
            sigaddset(&plain, SIGTTOU);
        }
        posix_spawnattr_setsigdefault(&attr, &plain);
        /* The first stream at the terminal made for it opens it by its path, in the session the
           spawn made: so it becomes the controlling terminal; the others are copies of that one. */
        int at_terminal = -1;
        for (int i = 0; i < 3; i++) {
            if (slave >= 0 && ways[i] == 7 && at_terminal >= 0) {
                posix_spawn_file_actions_adddup2(&actions, at_terminal, i);
            } else if (slave >= 0 && ways[i] == 7) {
                posix_spawn_file_actions_addopen(&actions, i, slave_name, O_RDWR, 0);
                at_terminal = i;
            } else if (onto[i] == -2) {
                posix_spawn_file_actions_addopen(&actions, i, "/dev/null", i == 0 ? O_RDONLY : O_WRONLY, 0);
            } else if (onto[i] >= 0) {
                posix_spawn_file_actions_adddup2(&actions, onto[i], i);
            } else if (i == 2 && ways[2] == 6) {
                /* `2>&1`: the standard error where the output went, as the step before set it. */
                posix_spawn_file_actions_adddup2(&actions, 1, 2);
            }
        }
        /* POSIX named it without `_np` in 2024; macOS 26 has only that name left undeprecated. */
#if defined(__MAC_OS_X_VERSION_MIN_REQUIRED) && __MAC_OS_X_VERSION_MIN_REQUIRED >= 260000
        if (dir) posix_spawn_file_actions_addchdir(&actions, dir);
#else
        if (dir) posix_spawn_file_actions_addchdir_np(&actions, dir);
#endif
        /* What this program was handed open and not marked close-on-exec does not reach the
           program either: on macOS `POSIX_SPAWN_CLOEXEC_DEFAULT` does it, with glibc 2.34 this. */
#if defined(__GLIBC__) && (__GLIBC__ > 2 || (__GLIBC__ == 2 && __GLIBC_MINOR__ >= 34))
        posix_spawn_file_actions_addclosefrom_np(&actions, 3);
#elif defined(SG_PROC_CLOSE_ON_EXEC)
        sg_proc_close_on_exec();
#endif
        sg_out_flush();
        fflush(stderr);
        code = posix_spawn(child, program, &actions, &attr, argv, envp);
        posix_spawn_file_actions_destroy(&actions);
        posix_spawnattr_destroy(&attr);
    }
    /* The ends the program has are closed here; the others are kept, or closed when it did not start. */
    if (pipes[0][0] >= 0) close(pipes[0][0]);
    if (pipes[1][1] >= 0) close(pipes[1][1]);
    if (pipes[2][1] >= 0) close(pipes[2][1]);
    for (int i = 0; i < 3; i++) if (files[i] >= 0) close(files[i]);
    for (int i = 0; i < 6; i++) if (temps[i] >= 0) close(temps[i]);
    /* The end of the terminal it got is closed here, so that a reader of the end kept sees the
       end once no program holds it; the end kept here is read, written and resized through
       descriptors of their own. On macOS a copy is kept while the program runs (2675). */
#if defined(__APPLE__)
    int held = slave;
#else
    if (slave >= 0) close(slave);
#endif
    if (tty) tty[0] = tty[1] = tty[2] = -1;
    if (master >= 0 && !code && tty) {
        int reader = fcntl(master, F_DUPFD_CLOEXEC, 3);
        int writer = reader >= 0 ? fcntl(master, F_DUPFD_CLOEXEC, 3) : -1;
        if (writer < 0) {
            /* No descriptor is left: the program is stopped, as one that did not start. */
            code = sg_os_error();
            if (reader >= 0) close(reader);
            close(master);
            kill(*child, SIGKILL);
            int status;
            while (waitpid(*child, &status, 0) < 0 && errno == EINTR) {}
        } else {
#if defined(__APPLE__)
            reader = sg_pty_relay_start(reader, held, *child);
            held = -1;
#endif
            tty[0] = reader;
            tty[1] = writer;
            tty[2] = master;
        }
    } else if (master >= 0) {
        close(master);
    }
#if defined(__APPLE__)
    if (held >= 0) close(held);
#endif
    int kept_ends[3] = { pipes[0][1], pipes[1][0], pipes[2][0] };
    for (int i = 0; i < 3; i++) {
        if (code && kept_ends[i] >= 0) close(kept_ends[i]);
        ends[i] = code ? -1 : kept_ends[i];
    }
    free(program);
    for (int64_t i = 0; i < count; i++) free(argv[i]);
    free(argv);
    free(dir);
    for (int64_t i = 0; i < fresh; i++) free(made[i]);
    free(made);
    free(envp);
    return code;
}
/* Waits for the program to end and takes it away: `ended` gets 0 and the code, or 1 and the signal
   that stopped it. */
static int sg_proc_reap(int64_t child, int64_t* ended) {
    int status = 0;
    while (waitpid((pid_t)child, &status, 0) < 0) {
        if (errno != EINTR) return sg_os_error();
    }
    ended[0] = WIFSIGNALED(status) ? 1 : 0;
    ended[1] = WIFSIGNALED(status) ? WTERMSIG(status) : WEXITSTATUS(status);
    return 0;
}
/* `System.signal`: the program is not taken away before it is waited for, so its number is still
   its own. */
static void sg_proc_signal(int64_t child, int32_t number) {
    (void)kill((pid_t)child, number);
}
/* `System.tryWait`: 1 with `ended` as `sg_proc_reap` gives it when the program has ended and has
   been taken away; 0 while it runs. */
static int sg_proc_try_reap(int64_t child, int64_t* ended, int* code) {
    int status = 0;
    pid_t got;
    while ((got = waitpid((pid_t)child, &status, WNOHANG)) < 0 && errno == EINTR) {}
    if (got < 0) { *code = sg_os_error(); return 0; }
    if (got == 0) return 0;
    ended[0] = WIFSIGNALED(status) ? 1 : 0;
    ended[1] = WIFSIGNALED(status) ? WTERMSIG(status) : WEXITSTATUS(status);
    return 1;
}
/* The keeper of the programs let go of (`detach`, 2021): one thread, started by the first, waits on
   a queue of the system for their ends (a `pidfd` each on Linux, `EVFILT_PROC` on macOS) and takes
   each away as it ends, so that none stays as a program that has ended and was never asked how. */
static sg_mtx sg_reaper_lock = SG_MTX_INIT;
static int sg_reaper_fd = -1;
static void sg_reap_now(pid_t pid) {
    int status;
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {}
}
static SG_THREAD_MAIN(sg_reaper_main, p) {
    int fd = (int)(intptr_t)p;
    for (;;) {
#if defined(__linux__)
        struct epoll_event events[16];
        int n = epoll_wait(fd, events, 16, -1);
        for (int i = 0; i < n; i++) {
            int pidfd = (int)(uint32_t)events[i].data.u64;
            pid_t pid = (pid_t)(events[i].data.u64 >> 32);
            epoll_ctl(fd, EPOLL_CTL_DEL, pidfd, NULL);
            close(pidfd);
            sg_reap_now(pid);
        }
#else
        struct kevent events[16];
        int n = kevent(fd, NULL, 0, events, 16, NULL);
        for (int i = 0; i < n; i++) sg_reap_now((pid_t)events[i].ident);
#endif
    }
    return SG_THREAD_END;
}
/* A program waited for by a thread of its own, where there is no queue to wait on. */
static SG_THREAD_MAIN(sg_reaper_one, p) {
    sg_reap_now((pid_t)(intptr_t)p);
    return SG_THREAD_END;
}
static void sg_proc_detach(int64_t child) {
    pid_t pid = (pid_t)child;
    sg_mtx_lock(&sg_reaper_lock);
    if (sg_reaper_fd < 0) {
#if defined(__linux__)
        int fd = epoll_create1(EPOLL_CLOEXEC);
#else
        int fd = kqueue();
        if (fd >= 0) fcntl(fd, F_SETFD, FD_CLOEXEC);
#endif
        sg_thread thread;
        if (fd >= 0 && sg_thread_start(&thread, sg_reaper_main, (void*)(intptr_t)fd, true) == 0) sg_reaper_fd = fd;
        else if (fd >= 0) close(fd);
    }
    int queue = sg_reaper_fd;
    sg_mtx_unlock(&sg_reaper_lock);
    bool queued = false;
    if (queue >= 0) {
#if defined(__linux__) && defined(SYS_pidfd_open)
        int pidfd = (int)syscall(SYS_pidfd_open, pid, 0);
        if (pidfd >= 0) {
            fcntl(pidfd, F_SETFD, FD_CLOEXEC);
            struct epoll_event e = { .events = EPOLLIN, .data.u64 = ((uint64_t)(uint32_t)pid << 32) | (uint32_t)pidfd };
            if (epoll_ctl(queue, EPOLL_CTL_ADD, pidfd, &e) == 0) queued = true;
            else close(pidfd);
        }
#elif !defined(__linux__)
        struct kevent k;
        EV_SET(&k, (uintptr_t)pid, EVFILT_PROC, EV_ADD | EV_ONESHOT, NOTE_EXIT, 0, NULL);
        if (kevent(queue, &k, 1, NULL, 0, NULL) == 0) queued = true;
        /* macOS says ESRCH of a program that has ended already: it is taken away now. */
        else if (errno == ESRCH) { sg_reap_now(pid); return; }
#endif
    }
    if (!queued) {
        sg_thread thread;
        if (sg_thread_start(&thread, sg_reaper_one, (void*)(intptr_t)pid, true) != 0) {
            fprintf(stderr, "the system refused a thread to wait for a program let go of\n");
            abort();
        }
    }
}
/* `System.pipeEnds`: a pipe, both ends close-on-exec until a start moves one onto a stream. */
static int sg_proc_pipe_ends(int64_t* ends) {
    int fds[2];
    int code = sg_proc_pipe(fds);
    if (code) return code;
    ends[0] = fds[0];
    ends[1] = fds[1];
    return 0;
}
static void sg_proc_close_end(int64_t end) {
    if (end >= 0) close((int)end);
}
/* `System.processId`: this program (0), or the one that started it (1). */
static int64_t sg_proc_id(int32_t which) {
    return which == 0 ? (int64_t)getpid() : (int64_t)getppid();
}
/* `System.signalId`: `kill` to one program (`id` above 0); none of that number is `NotFound`. */
static int sg_proc_signal_id(int64_t id, int32_t number) {
    if (id <= 0 || id > 0x7FFFFFFF) return ENOENT;
    if (kill((pid_t)id, number) == 0) return 0;
    return errno == ESRCH ? ENOENT : sg_os_error();
}
/* `System.signalGroup`: `killpg` to the group, which may hold programs after its first has
   ended; a group with none left takes it as done. */
static void sg_proc_signal_group(int64_t child, int64_t group, int32_t number) {
    (void)child;
    if (group > 0 && group <= 0x7FFFFFFF) (void)killpg((pid_t)group, number);
}
/* `System.waitChange` (2036): the next change of the program, as `waitpid` with `WUNTRACED` and
   `WCONTINUED` sees it, waited for when `block`: 1 with `ended` 0 and the code or 1 and the
   signal when it ended and was taken away, 2 and the signal that paused it, 3 when it went on;
   0 when nothing changed. */
static int sg_proc_wait_change(int64_t child, bool block, int64_t* ended, int* code) {
    int status = 0;
    pid_t got;
    while ((got = waitpid((pid_t)child, &status, WUNTRACED | WCONTINUED | (block ? 0 : WNOHANG))) < 0 && errno == EINTR) {}
    if (got < 0) { *code = sg_os_error(); return 0; }
    if (got == 0) return 0;
    if (WIFCONTINUED(status)) { ended[0] = 3; ended[1] = 0; }
    else if (WIFSTOPPED(status)) { ended[0] = 2; ended[1] = WSTOPSIG(status); }
    else if (WIFSIGNALED(status)) { ended[0] = 1; ended[1] = WTERMSIG(status); }
    else { ended[0] = 0; ended[1] = WEXITSTATUS(status); }
    return 1;
}
/* `System.terminalFront` (2031, 2032): the group (this program's own for 0) is put in front at
   the terminal of this program, `/dev/tty`, while `SIGTTOU` is held off on this thread, so that a
   program not in front itself is not paused by asking. No terminal is ENOTTY. */
static int sg_term_front(int64_t group) {
    int tty;
    do { tty = open("/dev/tty", O_RDWR | O_NOCTTY | O_CLOEXEC); } while (tty < 0 && errno == EINTR);
    if (tty < 0) return ENOTTY;
    sigset_t output, before;
    sigemptyset(&output);
    sigaddset(&output, SIGTTOU);
    pthread_sigmask(SIG_BLOCK, &output, &before);
    int code = tcsetpgrp(tty, group > 0 ? (pid_t)group : getpgrp()) == 0 ? 0 : sg_os_error();
    pthread_sigmask(SIG_SETMASK, &before, NULL);
    close(tty);
    /* No program of the group is in the session of the terminal, or left at all: EPERM on Linux,
       EINVAL on macOS, ESRCH as well. */
    return code == EPERM || code == EINVAL || code == ESRCH ? ENOENT : code;
}
/* `System.run`: starts the program and waits for it to end. Its input is this program's (`input`
   0), nothing (1) or `text` (2); its output is a pipe read into `output` when it is given,
   otherwise this program's; its standard error is this program's. */
static int sg_proc_run(sg_str path, const sg_string* words, int64_t count, sg_str folder, bool clear,
                       const sg_string* names, const sg_string* values, const bool* kept, int64_t changes,
                       const int64_t* ways, sg_str text, const sg_string* paths, sg_string* output, int64_t* ended) {
    pid_t child = 0;
    int ends[3];
    int code = sg_proc_spawn(path, words, count, folder, clear, names, values, kept, changes, ways, paths, &child, ends, NULL);
    if (code) return code;
    int pumped = (ends[0] >= 0 || ends[1] >= 0) ? sg_proc_pump(ends[0], text, ends[1], output) : 0;
    code = sg_proc_reap(child, ended);
    return code ? code : pumped;
}
/* The text `input` gave a program that `start` started, written into its input by a thread of
   its own while the program runs, which then closes the pipe. A program that ends before it read
   all of it is no error. */
typedef struct { int fd; uint8_t* text; int64_t len; } sg_proc_feed;
static SG_THREAD_MAIN(sg_proc_feed_main, p) {
    sg_proc_feed* f = p;
    (void)sg_write_pipe(f->fd, f->text, f->len);
    close(f->fd);
    free(f->text);
    free(f);
    return SG_THREAD_END;
}
/* `System.start`: starts the program and goes on. Its input is this program's (`input` 0),
   nothing (1), `text` (2) or a pipe kept here (3); its output and its standard error are pipes kept
   here when `out` and `err` say so. `made` gets the number of the program, the ends kept here
   (the input, the output, the standard error, or -1) and the number again, which is what names
   the program on Linux and macOS (its handle on Windows). */
static int sg_proc_start(sg_str path, const sg_string* words, int64_t count, sg_str folder, bool clear,
                         const sg_string* names, const sg_string* values, const bool* kept, int64_t changes,
                         const int64_t* ways, sg_str text, const sg_string* paths, int64_t* made) {
    pid_t child = 0;
    int ends[3];
    int64_t tty[3];
    int code = sg_proc_spawn(path, words, count, folder, clear, names, values, kept, changes, ways, paths, &child, ends, tty);
    if (code) return code;
    if (ways[0] == 2) {
#ifdef F_SETNOSIGPIPE
        fcntl(ends[0], F_SETNOSIGPIPE, 1);
#endif
        sg_proc_feed* f = malloc(sizeof *f);
        uint8_t* copy = malloc((size_t)text.len + 1);
        if (!f || !copy) abort();
        if (text.len > 0) memcpy(copy, text.ptr, (size_t)text.len);
        *f = (sg_proc_feed){ ends[0], copy, text.len };
        sg_thread thread;
        if (sg_thread_start(&thread, sg_proc_feed_main, f, true) != 0) {
            fprintf(stderr, "the system refused a thread to write the input of a program\n");
            abort();
        }
        ends[0] = -1;
    }
    made[0] = child;
    for (int i = 0; i < 3; i++) made[i + 1] = ends[i];
    made[4] = child;
    for (int i = 0; i < 3; i++) made[i + 5] = tty[i];
    return 0;
}
/* The writer of the input of a program that `start` started. */
static sg_writer sg_proc_writer(int64_t fd) {
#ifdef F_SETNOSIGPIPE
    fcntl((int)fd, F_SETNOSIGPIPE, 1);
#endif
    return (sg_writer){ (int)fd, 0, 0, { (uint8_t*)"", 0, 0 }, 1, 0, 0 };
}
#endif
