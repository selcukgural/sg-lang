#ifdef __APPLE__
#define SG_C(name) __asm__("_" name)
#else
#define SG_C(name) __asm__(name)
#endif
typedef uint8_t* sg_cstring;
static inline void sg_drop_cstring(sg_cstring* c) { free(*c); *c = NULL; }
static inline sg_cstring sg_move_cstring(sg_cstring* c) { sg_cstring out = *c; *c = NULL; return out; }
