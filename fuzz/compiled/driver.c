// libFuzzer's way into a program of SG built as a library (choice 2679). The program `export`s
// `sgFuzz(length)`, makes a list of `length` bytes and calls `sgFuzzInput` with where its items are,
// which copies the input there: the program takes the bytes with what the language has, a function
// of C given `bytes.pointer()`, and nothing of SG changes for the fuzzing. A panic of the program
// ends the process, which libFuzzer counts as a crash, as it counts a report of a sanitizer.
#include <stddef.h>
#include <stdint.h>
#include <string.h>

int sgFuzz(ptrdiff_t length);

static const uint8_t *input;
static size_t input_length;

void sgFuzzInput(uint8_t *target) {
    if (input_length > 0) {
        memcpy(target, input, input_length);
    }
}

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    input = data;
    input_length = size;
    sgFuzz((ptrdiff_t)size);
    return 0;
}
