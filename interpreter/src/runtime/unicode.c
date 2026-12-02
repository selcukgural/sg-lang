#define SG_UNI_LETTER 1
#define SG_UNI_NUMERIC 2
#define SG_UNI_UPPER 4
#define SG_UNI_LOWER 8
#define SG_UNI_CONTROL 16
#define SG_UNI_CASED 32
#define SG_UNI_IGNORABLE 64
#define SG_UNI_SPECIAL_UPPER 128
#define SG_UNI_SPECIAL_LOWER 256
#define SG_UNI_SPECIAL_FOLD 512
static inline const sg_uni_record* sg_uni(uint32_t c) {
    uint32_t mid = (uint32_t)sg_uni_top[c >> SG_UNI_TOP_SHIFT] << SG_UNI_MID_BITS;
    uint32_t leaf = (uint32_t)sg_uni_mid[mid | ((c >> SG_UNI_LEAF_BITS) & ((1u << SG_UNI_MID_BITS) - 1))] << SG_UNI_LEAF_BITS;
    return &sg_uni_records[sg_uni_leaf[leaf | (c & ((1u << SG_UNI_LEAF_BITS) - 1))]];
}
static inline bool sg_uni_is(uint32_t c, int bits) { return (sg_uni(c)->bits & bits) != 0; }
static inline int32_t sg_uni_category(uint32_t c) { return (int32_t)(sg_uni(c)->bits >> SG_UNI_CATEGORY_SHIFT); }
static inline uint32_t sg_uni_upper1(uint32_t c) { return (uint32_t)((int32_t)c + sg_uni(c)->up); }
static inline uint32_t sg_uni_lower1(uint32_t c) { return (uint32_t)((int32_t)c + sg_uni(c)->low); }
static inline uint32_t sg_uni_fold1(uint32_t c) { return (uint32_t)((int32_t)c + sg_uni(c)->fold); }
/* The full mapping of `c` (0 upper, 1 lower, 2 fold): one to three characters into `out`. */
static int sg_uni_map(uint32_t c, int which, uint32_t out[3]) {
    const sg_uni_record* r = sg_uni(c);
    static const int bit[3] = { SG_UNI_SPECIAL_UPPER, SG_UNI_SPECIAL_LOWER, SG_UNI_SPECIAL_FOLD };
    if (!(r->bits & bit[which])) {
        out[0] = (uint32_t)((int32_t)c + (which == 0 ? r->up : which == 1 ? r->low : r->fold));
        return 1;
    }
    const sg_uni_special* table = which == 0 ? sg_uni_upper : which == 1 ? sg_uni_lower : sg_uni_fold;
    int low = 0, high = (which == 0 ? SG_UNI_UPPER_COUNT : which == 1 ? SG_UNI_LOWER_COUNT : SG_UNI_FOLD_COUNT) - 1;
    while (low < high) {
        int mid = (low + high) / 2;
        if (table[mid].code < c) low = mid + 1; else high = mid;
    }
    int n = 0;
    while (n < 3 && table[low].to[n]) { out[n] = table[low].to[n]; n++; }
    return n;
}
/* Final_Sigma: whether, going back from `at` (or on from it), the first character that is not
   case-ignorable is cased. */
static bool sg_uni_cased_before(const uint8_t* p, int64_t at) {
    while (at > 0) {
        int64_t start = at - 1;
        while (start > 0 && (p[start] & 0xC0) == 0x80) start--;
        int n;
        uint32_t c = sg_decode(p + start, &n);
        if (!sg_uni_is(c, SG_UNI_IGNORABLE)) return sg_uni_is(c, SG_UNI_CASED);
        at = start;
    }
    return false;
}
static bool sg_uni_cased_after(const uint8_t* p, int64_t at, int64_t len) {
    while (at < len) {
        int n;
        uint32_t c = sg_decode(p + at, &n);
        if (!sg_uni_is(c, SG_UNI_IGNORABLE)) return sg_uni_is(c, SG_UNI_CASED);
        at += n;
    }
    return false;
}
/* `text.toUpper()`, `toLower()`, `foldCase()`: a new text. An ASCII byte maps to one byte, so the
   room taken for the whole text at the start holds them; a character past ASCII takes up to
   three characters of four bytes, for which room is made before it is written. */
static sg_string sg_uni_text(sg_str s, int which) {
    if (s.len == 0) return SG_LIT("", 0);
    sg_string out = { (uint8_t*)"", 0, 0 };
    sg_room(&out, s.len);
    const uint8_t* p = s.ptr;
    for (int64_t at = 0; at < s.len; ) {
        uint8_t b = p[at];
        if (b < 0x80) {
            if (which == 0) b = (uint8_t)(b - (((unsigned)(b - 'a') < 26u) << 5));
            else b = (uint8_t)(b + (((unsigned)(b - 'A') < 26u) << 5));
            out.ptr[out.len++] = b;
            at++;
            continue;
        }
        int n;
        uint32_t c = sg_decode(p + at, &n), to[3];
        int count;
        if (which == 1 && c == 0x3A3) {
            bool last = sg_uni_cased_before(p, at) && !sg_uni_cased_after(p, at + n, s.len);
            to[0] = last ? 0x3C2 : 0x3C3;
            count = 1;
        } else {
            count = sg_uni_map(c, which, to);
        }
        at += n;
        sg_room(&out, 12 + (s.len - at));
        for (int i = 0; i < count; i++) out.len += sg_utf8((char*)out.ptr + out.len, to[i]);
    }
    return out;
}
/* The next folded character of `s` from `*at`, through a queue of the up to three a character
   folds to. */
typedef struct { sg_str s; int64_t at; uint32_t queue[3]; int head, count; } sg_uni_folder;
static inline bool sg_uni_fold_next(sg_uni_folder* f, uint32_t* out) {
    if (f->head < f->count) { *out = f->queue[f->head++]; return true; }
    if (f->at >= f->s.len) return false;
    uint8_t b = f->s.ptr[f->at];
    if (b < 0x80) {
        f->at++;
        *out = (uint32_t)(b + (((unsigned)(b - 'A') < 26u) << 5));
        return true;
    }
    int n;
    uint32_t c = sg_decode(f->s.ptr + f->at, &n);
    f->at += n;
    f->count = sg_uni_map(c, 2, f->queue);
    f->head = 1;
    *out = f->queue[0];
    return true;
}
/* `a.equalsIgnoreCase(b)`: the two folded one character after the other, nothing allocated. */
static bool sg_eq_case(sg_str a, sg_str b) {
    if (a.len == b.len && (a.len == 0 || memcmp(a.ptr, b.ptr, (size_t)a.len) == 0)) return true;
    sg_uni_folder x = { a, 0, { 0 }, 0, 0 }, y = { b, 0, { 0 }, 0, 0 };
    for (;;) {
        uint32_t c, d;
        bool more = sg_uni_fold_next(&x, &c), other = sg_uni_fold_next(&y, &d);
        if (more != other) return false;
        if (!more) return true;
        if (c != d) return false;
    }
}
