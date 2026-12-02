#if defined(_WIN32)
/* Windows: `QueryPerformanceCounter`, and `GetSystemTimePreciseAsFileTime` in units of 100 ns
   since 1601. */
#define CLOCK_MONOTONIC 1
#define CLOCK_REALTIME 0
static inline int64_t sg_clock(int id) {
    if (id == CLOCK_REALTIME) {
        FILETIME t;
        GetSystemTimePreciseAsFileTime(&t);
        int64_t units = (int64_t)(((uint64_t)t.dwHighDateTime << 32) | t.dwLowDateTime);
        return (units - INT64_C(116444736000000000)) * 100;
    }
    static int64_t frequency = 0;
    if (!frequency) {
        LARGE_INTEGER f;
        QueryPerformanceFrequency(&f);
        __atomic_store_n(&frequency, f.QuadPart, __ATOMIC_RELAXED);
    }
    LARGE_INTEGER count;
    QueryPerformanceCounter(&count);
    int64_t hz = __atomic_load_n(&frequency, __ATOMIC_RELAXED);
    int64_t whole = count.QuadPart / hz, part = count.QuadPart % hz;
    return whole * 1000000000 + part * 1000000000 / hz;
}
static inline int64_t sg_monotonic(void) { return sg_clock(CLOCK_MONOTONIC); }
/* `Clock.wallSeconds()`: `GetSystemTimeAsFileTime` keeps the time of the last tick of the
   system's clock, read for nothing. */
static inline int64_t sg_wall_seconds(void) {
    FILETIME t;
    GetSystemTimeAsFileTime(&t);
    int64_t units = (int64_t)(((uint64_t)t.dwHighDateTime << 32) | t.dwLowDateTime);
    return (units - INT64_C(116444736000000000)) / 10000000;
}
/* `Clock.offsetAt(seconds)`: the seconds the time zone of the system is ahead of UTC then, by the
   rules Windows keeps for that year; 0 when Windows does not say. `TZ` is not read. */
static int32_t sg_local_offset(int64_t seconds) {
    int64_t units = seconds * 10000000 + INT64_C(116444736000000000);
    FILETIME at = { (DWORD)(uint64_t)units, (DWORD)((uint64_t)units >> 32) }, there;
    SYSTEMTIME utc, local;
    DYNAMIC_TIME_ZONE_INFORMATION zone;
    if (units < 0 || !FileTimeToSystemTime(&at, &utc)) return 0;
    if (GetDynamicTimeZoneInformation(&zone) == TIME_ZONE_ID_INVALID) return 0;
    if (!SystemTimeToTzSpecificLocalTimeEx(&zone, &utc, &local) || !SystemTimeToFileTime(&local, &there)) return 0;
    int64_t later = (int64_t)(((uint64_t)there.dwHighDateTime << 32) | there.dwLowDateTime);
    return (int32_t)((later - units) / 10000000);
}
#else
#include <time.h>
static inline int64_t sg_clock(clockid_t id) {
    struct timespec t;
    clock_gettime(id, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}
/* `Clock.monotonic()`: on macOS `CLOCK_UPTIME_RAW`, which stops while the machine sleeps, as
   Linux's `CLOCK_MONOTONIC` and Rust's `Instant`, read in nanoseconds without a `timespec`: 0.105 s
   for 10,000,000 reads where `CLOCK_MONOTONIC` took 0.184 (choice 1674). */
#if defined(__APPLE__)
static inline int64_t sg_monotonic(void) { return (int64_t)clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }
#else
static inline int64_t sg_monotonic(void) { return sg_clock(CLOCK_MONOTONIC); }
#endif
/* `Clock.wallSeconds()`: on Linux the clock the kernel keeps at its last tick, read without the
   counter of the processor, which costs much in a virtual machine (an HTTP server reads it for
   the `Date` of each answer: 2% of its time, choice 1786); `time` elsewhere. */
#if defined(__linux__)
#ifndef CLOCK_REALTIME_COARSE
#define CLOCK_REALTIME_COARSE 5
#endif
static inline int64_t sg_wall_seconds(void) { return sg_clock(CLOCK_REALTIME_COARSE) / 1000000000; }
#else
static inline int64_t sg_wall_seconds(void) { return (int64_t)time(NULL); }
#endif
/* `Clock.offsetAt(seconds)`: the seconds the time zone of the system (`TZ`, `/etc/localtime`) is
   ahead of UTC then; 0 when the C library does not say. The offset is the local date and time
   `localtime_r` gives, counted as seconds since 1970 by the calendar of `std`, less `seconds`:
   `tm_gmtoff` is not POSIX. */
static int32_t sg_local_offset(int64_t seconds) {
    time_t at = (time_t)seconds;
    struct tm local;
    if (!localtime_r(&at, &local)) return 0;
    int64_t month = local.tm_mon + 1, year = (int64_t)local.tm_year + 1900 - (month <= 2);
    int64_t era = (year >= 0 ? year : year - 399) / 400, of_era = year - era * 400;
    int64_t of_year = (153 * (month > 2 ? month - 3 : month + 9) + 2) / 5 + local.tm_mday - 1;
    int64_t days = era * 146097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719468;
    return (int32_t)(days * 86400 + local.tm_hour * 3600 + local.tm_min * 60 + local.tm_sec - seconds);
}
#endif
