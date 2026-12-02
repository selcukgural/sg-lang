/* The slot of the entry whose key has this hash, or -1. The groups of eight slots are visited
   from the hash's place on, each further than the last (0, 8, 24, 48...), which reaches every group
   of a table whose size is a power of two; a group with a slot never used ends the search. Put
   where it is called, as hashbrown's is: a call would keep the next search from starting while
   this one waits on its hash. */
__attribute__((always_inline)) static inline int64_t sg_slot_@N(const sg_@N* m, @P key, uint64_t hash) {
    uint64_t mask = (uint64_t)m->mask, at = hash & mask, step = 0;
    uint8_t tag = (uint8_t)(hash >> 57);
    for (;;) {
        uint64_t group = sg_ctrl_at(m->ctrl + at);
        for (uint64_t hits = sg_ctrl_tag(group, tag); hits; hits &= hits - 1) {
            uint64_t slot = (at + (uint64_t)sg_ctrl_first(hits)) & mask;
            if (sg_keq_@N(&m->entries[m->index[slot]].m_key, key)) return (int64_t)slot;
        }
        if (sg_ctrl_empty(group)) return -1;
        step += 8;
        at = (at + step) & mask;
    }
}
__attribute__((always_inline)) static inline int64_t sg_find_@N(const sg_@N* m, @P key) {
    if (m->len == 0) return -1;
    int64_t slot = sg_slot_@N(m, key, sg_khash_@N(key));
    return slot < 0 ? -1 : (int64_t)m->index[slot];
}
/* A control byte set, and its copy past the end, which lets a group be read at any slot. */
static inline void sg_mark_@N(sg_@N* m, uint64_t slot, uint8_t byte) {
    m->ctrl[slot] = byte;
    m->ctrl[((slot - 8) & (uint64_t)m->mask) + 8] = byte;
}
/* The entry `entry`, whose key has this hash, put in the first slot free on its way. */
static inline void sg_place_@N(sg_@N* m, uint64_t hash, uint32_t entry) {
    uint64_t mask = (uint64_t)m->mask, at = hash & mask, step = 0;
    for (;;) {
        uint64_t free_ = sg_ctrl_open(sg_ctrl_at(m->ctrl + at));
        if (free_) {
            uint64_t slot = (at + (uint64_t)sg_ctrl_first(free_)) & mask;
            if (m->ctrl[slot] == SG_EMPTY) m->room--;
            sg_mark_@N(m, slot, (uint8_t)(hash >> 57));
            m->index[slot] = entry;
            return;
        }
        step += 8;
        at = (at + step) & mask;
    }
}
/* Room for one more entry. The slots are made anew from the entries, which lie one after the
   other, when none is left: twice as many when the entries fill more than half of seven eighths
   of them, as many again (the slots taken out made free) when not. */
static void sg_room_@N(sg_@N* m) {
    if (m->len == m->cap) {
        if (m->len >= 0x7fffffff) abort();
        m->entries = sg_grow(m->entries, &m->cap, sizeof(sg_E_@N), _Alignof(sg_E_@N));
    }
    if (m->ctrl && m->room > 0) return;
    int64_t size = m->ctrl ? m->mask + 1 : 8;
    while ((m->len + 1) * 2 > size / 8 * 7) size *= 2;
    free(m->ctrl);
    free(m->index);
    m->ctrl = malloc((size_t)size + 8);
    m->index = malloc((size_t)size * sizeof(uint32_t));
    if (!m->ctrl || !m->index) abort();
    memset(m->ctrl, SG_EMPTY, (size_t)size + 8);
    m->mask = size - 1;
    m->room = size / 8 * 7;
    for (int64_t i = 0; i < m->len; i++) sg_place_@N(m, sg_khash_@N(sg_kof_@N(&m->entries[i].m_key)), (uint32_t)i);
}
/* A key that is known not to be there yet. */
static inline void sg_put_@N(sg_@N* m, @K key@V{, @W value@V}) {
    sg_room_@N(m);
    m->entries[m->len].m_key = key;@V{
    m->entries[m->len].m_value = value;@V}
    sg_place_@N(m, sg_khash_@N(sg_kof_@N(&m->entries[m->len].m_key)), (uint32_t)m->len);
    m->len++;
}
/* Takes the entry out of the table without freeing what it holds; the last entry takes its room.
   Its slot is marked as never used when no search can have passed it on the way to another (a
   run of eight slots taken, or once taken, around it), as hashbrown does, and as taken out when
   one may have. */
static void sg_take_@N(sg_@N* m, int64_t entry) {
    uint64_t mask = (uint64_t)m->mask;
    int64_t slot = sg_slot_@N(m, sg_kof_@N(&m->entries[entry].m_key), sg_khash_@N(sg_kof_@N(&m->entries[entry].m_key)));
    uint64_t before = sg_ctrl_empty(sg_ctrl_at(m->ctrl + (((uint64_t)slot - 8) & mask)));
    uint64_t after = sg_ctrl_empty(sg_ctrl_at(m->ctrl + slot));
    int lead = before ? __builtin_clzll(before) >> 3 : 8;
    int trail = after ? __builtin_ctzll(after) >> 3 : 8;
    if (lead + trail >= 8) {
        sg_mark_@N(m, (uint64_t)slot, SG_GONE);
    } else {
        sg_mark_@N(m, (uint64_t)slot, SG_EMPTY);
        m->room++;
    }
    int64_t last = m->len - 1;
    if (entry != last) {
        int64_t moved = sg_slot_@N(m, sg_kof_@N(&m->entries[last].m_key), sg_khash_@N(sg_kof_@N(&m->entries[last].m_key)));
        m->index[moved] = (uint32_t)entry;
        m->entries[entry] = m->entries[last];
    }
    m->len = last;
}
SG_COLD static _Noreturn void sg_fail_@N(@P key, bool missing, const char* loc) {
    sg_string text = SG_LIT("", 0);
    sg_kshow_@N(&text, key);
    if (missing) sg_panic_line(loc, "key %.*s is not in the map\n  `map.get(key)` gives `null` for a missing key; `map.add(key, value)` puts one in", text.len, (const char*)text.ptr);
    sg_panic_line(loc, "key %.*s is already in the map\n  to change what is kept under a key, write `map[key] = value`", text.len, (const char*)text.ptr);
}
static inline bool sg_contains_@N(const sg_@N* m, @P key) { return sg_find_@N(m, key) >= 0; }
static void sg_drop_from_@N(sg_@N* m, int64_t from) {
    for (int64_t i = from; i < m->len; i++) { @DROPE(m->entries[i]) }
    sg_free_as(m->entries, sg_E_@N);
    free(m->ctrl);
    free(m->index);
}
static inline void sg_drop_@N(sg_@N* m) { sg_drop_from_@N(m, 0); }
static inline sg_@N sg_move_@N(sg_@N* m) { sg_@N out = *m; *m = (sg_@N){ 0 }; return out; }
static void sg_clear_@N(sg_@N* m) {
    for (int64_t i = 0; i < m->len; i++) { @DROPE(m->entries[i]) }
    m->len = 0;
    if (m->ctrl) {
        memset(m->ctrl, SG_EMPTY, (size_t)m->mask + 1 + 8);
        m->room = (m->mask + 1) / 8 * 7;
    }
}@V{
static inline void sg_add_@N(sg_@N* m, @K key, @W value, const char* loc) {
    if (__builtin_expect(sg_find_@N(m, sg_kof_@N(&key)) >= 0, 0)) sg_fail_@N(sg_kof_@N(&key), false, loc);
    sg_put_@N(m, key, value);
}
static inline @W* sg_at_@N(const sg_@N* m, @P key, const char* loc) {
    int64_t entry = sg_find_@N(m, key);
    if (__builtin_expect(entry < 0, 0)) sg_fail_@N(key, true, loc);
    return &m->entries[entry].m_value;
}@V}@S{
static inline bool sg_add_@N(sg_@N* m, @K key) {
    if (sg_find_@N(m, sg_kof_@N(&key)) >= 0) { @DROPK(key) return false; }
    sg_put_@N(m, key);
    return true;
}
static inline bool sg_remove_@N(sg_@N* m, @P key) {
    int64_t entry = sg_find_@N(m, key);
    if (entry < 0) return false;
    @K gone = m->entries[entry].m_key;
    sg_take_@N(m, entry);
    @DROPK(gone)
    (void)gone;
    return true;
}@S}
