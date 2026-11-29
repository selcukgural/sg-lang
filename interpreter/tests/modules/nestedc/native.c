// The C side of the `nestedc` program: an array of arrays laid out as C lays out its own.
#include <stdint.h>

typedef struct { int32_t tag; int32_t cells[2][3]; } grid;

static int64_t sumGrid(const void* p) {
    const grid* g = p;
    int64_t sum = g->tag * 100;
    for (int i = 0; i < 2; i++)
        for (int j = 0; j < 3; j++) sum += g->cells[i][j];
    return sum;
}

static void bumpGrid(void* p) {
    grid* g = p;
    g->cells[1][2] += 10;
}

static int64_t sumRows(void* p, int64_t count) {
    int32_t (*rows)[3] = p;
    int64_t sum = 0;
    for (int64_t i = 0; i < count; i++)
        for (int j = 0; j < 3; j++) sum += rows[i][j] * (j + 1);
    return sum;
}
