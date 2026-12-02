#if !defined(_WIN32)
#include <fcntl.h>
#include <spawn.h>
#include <sys/wait.h>
#include <unistd.h>
#ifdef __APPLE__
#include <mach-o/dyld.h>
#endif
extern char** environ;
#endif

typedef struct { const char* name; void (*run)(void); } sg_test;
/* What the program of tests is asked (choice 2233): with no word every test, with `--only N` test
   N alone, N written in digits and one of its tests. Anything else is told, with -2, which ends
   the program with 2; else gives N, or -1 for every test. */
static int sg_test_asked(int count, int argc, char** argv) {
    if (argc <= 1) return -1;
    if (argc == 3 && strcmp(argv[1], "--only") == 0) {
        const char* digits = argv[2];
        long only = 0;
        bool number = *digits != '\0';
        for (const char* d = digits; *d && number; d++) {
            number = *d >= '0' && *d <= '9' && only <= count;
            only = only * 10 + (*d - '0');
        }
        if (number && only < count) return (int)only;
        if (count == 0) fputs("error: `--only` names a test by its number, and this program has none\n", stderr);
        else fprintf(stderr, "error: `--only` takes the number of a test, from 0 to %d\n", count - 1);
        return -2;
    }
    fprintf(stderr, "usage: %s [--only N]   runs every test, or test N alone (0 is the first)\n", argv[0]);
    return -2;
}
static int sg_run_test(const sg_test* test) {
    sg_test_error = 0;
#if SG_COUNT
    int64_t before = sg_blocks_now();
#endif
    test->run();
    sg_out_flush();
#if defined(SG_STATICS) && (defined(SG_LEAKS) || SG_COUNT)
    sg_statics_end();
#endif
#ifdef SG_LEAKS
    if (sg_test_error == 0 && sg_leaks("the test")) return 1;
#endif
#if SG_COUNT
    if (sg_test_error == 0 && sg_blocks_left("the test", before)) return 1;
#endif
#if SG_UNWIND
    /* A task of a group panicked: told where it did, and the test fails (choice 2627). */
    if (sg_test_error == 0 && __atomic_load_n(&sg_some_panicked, __ATOMIC_RELAXED)) return 1;
#endif
    return sg_test_error;
}
#if defined(_WIN32)
/* A copy of a handle of this process that a child may get, or NULL for none. */
static HANDLE sg_inheritable(HANDLE h) {
    HANDLE copy = NULL;
    if (!h || h == INVALID_HANDLE_VALUE) return NULL;
    if (!DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &copy, 0, TRUE, DUPLICATE_SAME_ACCESS)) return NULL;
    return copy;
}
/* Test `number` in a process of its own: this program again, with `--only number`, from the path
   Windows gives. It gets this program's input and output and, for its standard error, a pipe
   whose bytes come back in `*reason`; no other handle reaches it. Gives the exit code of the
   child, or -1 when it could not start (said on the standard error). */
static int64_t sg_spawn_test(int number, char** reason, size_t* len) {
    wchar_t self[32768];
    DWORD n = GetModuleFileNameW(NULL, self, 32768);
    if (n == 0 || n >= 32768) { fputs("the path of the program of tests could not be found\n", stderr); return -1; }
    wchar_t line[32800];
    swprintf(line, sizeof line / sizeof line[0], L"\"%ls\" --only %d", self, number);
    SECURITY_ATTRIBUTES inherit = { sizeof inherit, NULL, TRUE };
    HANDLE read_end, write_end;
    if (!CreatePipe(&read_end, &write_end, &inherit, 0)) { fputs("pipe\n", stderr); return -1; }
    SetHandleInformation(read_end, HANDLE_FLAG_INHERIT, 0);
    HANDLE in = sg_inheritable(GetStdHandle(STD_INPUT_HANDLE));
    HANDLE out = sg_inheritable(GetStdHandle(STD_OUTPUT_HANDLE));
    HANDLE handles[3];
    DWORD count = 0;
    handles[count++] = write_end;
    if (in) handles[count++] = in;
    if (out) handles[count++] = out;
    SIZE_T size = 0;
    InitializeProcThreadAttributeList(NULL, 1, 0, &size);
    LPPROC_THREAD_ATTRIBUTE_LIST attributes = (malloc)(size);
    if (!attributes) abort();
    InitializeProcThreadAttributeList(attributes, 1, 0, &size);
    UpdateProcThreadAttribute(attributes, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles, count * sizeof(HANDLE), NULL, NULL);
    STARTUPINFOEXW start;
    memset(&start, 0, sizeof start);
    start.StartupInfo.cb = sizeof start;
    start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    start.StartupInfo.hStdInput = in;
    start.StartupInfo.hStdOutput = out;
    start.StartupInfo.hStdError = write_end;
    start.lpAttributeList = attributes;
    PROCESS_INFORMATION child;
    BOOL started = CreateProcessW(self, line, NULL, NULL, TRUE, EXTENDED_STARTUPINFO_PRESENT, NULL, NULL, &start.StartupInfo, &child);
    DWORD error = GetLastError();
    DeleteProcThreadAttributeList(attributes);
    (free)(attributes);
    CloseHandle(write_end);
    if (in) CloseHandle(in);
    if (out) CloseHandle(out);
    if (!started) {
        CloseHandle(read_end);
        fprintf(stderr, "the program of tests could not start itself (Windows' error %lu)\n", (unsigned long)error);
        return -1;
    }
    CloseHandle(child.hThread);
    size_t cap = 256;
    *len = 0;
    *reason = malloc(cap);
    if (!*reason) abort();
    for (;;) {
        if (*len == cap) { cap *= 2; *reason = realloc(*reason, cap); if (!*reason) abort(); }
        DWORD got = 0;
        if (!ReadFile(read_end, *reason + *len, (DWORD)(cap - *len), &got, NULL) || got == 0) break;
        *len += got;
    }
    CloseHandle(read_end);
    WaitForSingleObject(child.hProcess, INFINITE);
    DWORD code = 1;
    GetExitCodeProcess(child.hProcess, &code);
    CloseHandle(child.hProcess);
    return (int64_t)code;
}
static int sg_run_tests(const sg_test* tests, int count, int argc, char** argv) {
    sg_in_tests = true;
    int only = sg_test_asked(count, argc, argv);
    if (only == -2) return 2;
    if (only >= 0) return sg_run_test(&tests[only]);
    int failed = 0;
    for (int i = 0; i < count; i++) {
        sg_out_flush();
        fflush(stderr);
        char* reason = NULL;
        size_t len = 0;
        int64_t code = sg_spawn_test(i, &reason, &len);
        if (code < 0) return 2;
        while (len > 0 && (reason[len - 1] == '\n' || reason[len - 1] == '\r' || reason[len - 1] == ' ')) len--;
        if (code == 0) {
            printf("ok    %s\n", tests[i].name);
        } else {
            failed++;
            printf("FAIL  %s\n", tests[i].name);
            if (len > 0) { fwrite(reason, 1, len, stdout); fputc('\n', stdout); }
            else printf("the test ended with code 0x%08lX\n", (unsigned long)code);
        }
        free(reason);
    }
    if (failed == 0) printf("%d test(s) passed\n", count);
    else printf("%d of %d test(s) failed\n", failed, count);
    return failed == 0 ? 0 : 1;
}
#else
/* The path of this program as the system knows it: `argv[0]` is only what started it, which
   may be a name found on `PATH`. */
static char* sg_self_path(void) {
#ifdef __APPLE__
    uint32_t size = 0;
    _NSGetExecutablePath(NULL, &size);
    char* path = malloc(size);
    if (!path || _NSGetExecutablePath(path, &size) != 0) abort();
    return path;
#else
    for (size_t cap = 256;; cap *= 2) {
        char* path = malloc(cap);
        if (!path) abort();
        ssize_t n = readlink("/proc/self/exe", path, cap);
        if (n < 0) { perror("the path of the program of tests"); exit(2); }
        if ((size_t)n < cap) { path[n] = '\0'; return path; }
        free(path);
    }
#endif
}
static int sg_run_tests(const sg_test* tests, int count, int argc, char** argv) {
    sg_in_tests = true;
    int only = sg_test_asked(count, argc, argv);
    if (only == -2) return 2;
    if (only >= 0) return sg_run_test(&tests[only]);
    char* self = sg_self_path();
    int failed = 0;
    for (int i = 0; i < count; i++) {
        int ends[2];
        sg_out_flush();
        fflush(stderr);
        /* Both ends are closed in the child as it starts; it writes to its copy of one. */
        if (pipe(ends) != 0) { perror("pipe"); return 2; }
        fcntl(ends[0], F_SETFD, FD_CLOEXEC);
        fcntl(ends[1], F_SETFD, FD_CLOEXEC);
        char number[24];
        snprintf(number, sizeof number, "%d", i);
        char* child_argv[] = { self, "--only", number, NULL };
        posix_spawn_file_actions_t actions;
        posix_spawn_file_actions_init(&actions);
        posix_spawn_file_actions_adddup2(&actions, ends[1], 2);
        pid_t child;
        int code = posix_spawn(&child, self, &actions, NULL, child_argv, environ);
        posix_spawn_file_actions_destroy(&actions);
        close(ends[1]);
        if (code != 0) { errno = code; perror("the program of tests could not start itself"); return 2; }
        size_t len = 0, cap = 256;
        char* reason = malloc(cap);
        if (!reason) abort();
        for (;;) {
            if (len == cap) { cap *= 2; reason = realloc(reason, cap); if (!reason) abort(); }
            ssize_t got = read(ends[0], reason + len, cap - len);
            if (got < 0 && errno == EINTR) continue;
            if (got <= 0) break;
            len += (size_t)got;
        }
        close(ends[0]);
        int status = 0;
        while (waitpid(child, &status, 0) < 0 && errno == EINTR) {}
        while (len > 0 && (reason[len - 1] == '\n' || reason[len - 1] == ' ')) len--;
        if (WIFEXITED(status) && WEXITSTATUS(status) == 0) {
            printf("ok    %s\n", tests[i].name);
        } else {
            failed++;
            printf("FAIL  %s\n", tests[i].name);
            if (len > 0) { fwrite(reason, 1, len, stdout); fputc('\n', stdout); }
            else if (WIFSIGNALED(status)) printf("the test was stopped by signal %d\n", WTERMSIG(status));
        }
        free(reason);
    }
    free(self);
    if (failed == 0) printf("%d test(s) passed\n", count);
    else printf("%d of %d test(s) failed\n", failed, count);
    return failed == 0 ? 0 : 1;
}
#endif
