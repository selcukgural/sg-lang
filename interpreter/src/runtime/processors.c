#if defined(_WIN32)
static intptr_t sg_processor_count(void) {
    DWORD_PTR mine = 0, system = 0;
    if (GetProcessAffinityMask(GetCurrentProcess(), &mine, &system) && mine != 0 && mine != system) {
        intptr_t n = 0;
        for (; mine; mine &= mine - 1) n++;
        return n;
    }
    DWORD all = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    return all > 0 ? (intptr_t)all : 1;
}
#elif defined(__linux__)
#include <sched.h>
/* The quota of the cgroup, in whole processors: the least of `cpu.max` on the way from the
   program's own cgroup up to the root; SIZE_MAX without one. */
static size_t sg_cgroup_quota(void) {
    size_t quota = SIZE_MAX;
    FILE* f = fopen("/proc/self/cgroup", "r");
    if (!f) return quota;
    char line[4096], path[4200];
    char* group = NULL;
    while (fgets(line, sizeof line, f)) {
        if (strncmp(line, "0::", 3) == 0) {
            group = line + 3;
            group[strcspn(group, "\n")] = 0;
            break;
        }
    }
    fclose(f);
    if (!group || group[0] != '/') return quota;
    for (;;) {
        snprintf(path, sizeof path, "/sys/fs/cgroup%s%scpu.max", group, group[strlen(group) - 1] == '/' ? "" : "/");
        FILE* m = fopen(path, "r");
        if (m) {
            char text[64] = { 0 };
            unsigned long long max = 0, period = 0;
            if (fgets(text, sizeof text, m) && strncmp(text, "max", 3) != 0 && sscanf(text, "%llu %llu", &max, &period) == 2 && period > 0) {
                size_t whole = (size_t)(max / period);
                if (whole < quota) quota = whole;
            }
            fclose(m);
        }
        char* slash = strrchr(group, '/');
        if (!slash || slash == group) {
            if (group[1] == 0) break;
            group[1] = 0;
            continue;
        }
        *slash = 0;
    }
    return quota;
}
static intptr_t sg_processor_count(void) {
    size_t quota = sg_cgroup_quota();
    if (quota == 0) quota = 1;
    cpu_set_t set;
    CPU_ZERO(&set);
    size_t count = 0;
    if (sched_getaffinity(0, sizeof set, &set) == 0) count = (size_t)CPU_COUNT(&set);
    if (count == 0) {
        long online = sysconf(_SC_NPROCESSORS_ONLN);
        count = online > 0 ? (size_t)online : 1;
    }
    return (intptr_t)(count < quota ? count : quota);
}
#else
static intptr_t sg_processor_count(void) {
    long online = sysconf(_SC_NPROCESSORS_ONLN);
    return online > 0 ? (intptr_t)online : 1;
}
#endif
