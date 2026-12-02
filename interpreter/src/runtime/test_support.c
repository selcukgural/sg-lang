static int sg_test_error = 0;
/* A `try` in a test met an error: it is written, and the test has failed. */
static void sg_test_failed(sg_str text) {
    sg_out_flush();
    sg_eprint("error: %.*s\n", text.len, (const char*)text.ptr);
    sg_test_error = 1;
}
