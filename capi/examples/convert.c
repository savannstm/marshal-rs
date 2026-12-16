/* Rewrite a Ruby 1.8 file into what Ruby 4.0 writes.
 *
 * convert <ruby-1.8-file> <output> <text encoding> */

#include "files.h"

#include <marshal-rs/marshal-rs.h>

#include <string.h>

int main(int argc, char** argv) {
    if (argc != 4) {
        fprintf(stderr, "Usage: convert <ruby-1.8-file> <output> <text encoding>\n");
        return 2;
    }
    size_t size = 0;
    uint8_t* input = read_file(argv[1], &size);
    MrsLoadError error;
    MrsArena* arena = input ? mrs_load_as(input, size, MRS_RUBY_VERSION_V1_8_7, &error) : NULL;

    /* Nothing is transcoded: the encoding names what the old strings already are, e.g. Shift_JIS. */
    MrsValueId refused;
    const uint8_t* reason = NULL;
    size_t reason_len = 0;
    bool ok = arena && mrs_convert_to(
                           arena,
                           MRS_RUBY_VERSION_V4_0,
                           (const uint8_t*)argv[3],
                           strlen(argv[3]),
                           &refused,
                           &reason,
                           &reason_len
                       );
    size_t length = 0;
    uint8_t* output = ok ? mrs_dump(arena, &length) : NULL;
    ok = output && save_new(argv[2], output, length);
    if (!ok)
        fprintf(stderr, "Cannot convert: %.*s\n", (int)reason_len, reason ? (const char*)reason : "");

    mrs_buffer_free(output, length);
    mrs_arena_free(arena);
    free(input);
    return ok ? 0 : 1;
}
