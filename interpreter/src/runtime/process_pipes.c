#if defined(_WIN32)
/* On Windows the end here is overlapped (`SG_LAPPED`): read as a file is, and an async read on a
   thread of input and output that a cancel ends (`sg_lap_wait`). */
static sg_reader sg_proc_reader(int64_t fd) {
    uint8_t* block = malloc(65536);
    if (!block) abort();
    return (sg_reader){ .block = block, .cap = 65536, .limit = INT64_MAX, .fd = (int)fd };
}
#else
static sg_reader sg_proc_reader(int64_t fd) {
    sg_socket* s = malloc(sizeof *s);
    uint8_t* block = malloc(65536);
    if (!s || !block) abort();
    *s = (sg_socket){ (int)fd, false };
    return (sg_reader){ .block = block, .sock = s, .cap = 65536, .limit = INT64_MAX, .fd = (int)fd, .own = true };
}
#endif
