/* Load each file, dump it back and report whether the bytes match.
 *
 * fixture_check <file>... */

#include "files.h"

#include <marshal-rs/marshal-rs.h>

#include <string.h>

int main(int argc, char** argv) {
    if (argc < 2) {
        fprintf(stderr, "Usage: fixture_check <file>...\n");
        return 2;
    }
    int exact = 0, differs = 0, failed = 0;
    for (int index = 1; index < argc; index++) {
        size_t size = 0, length = 0;
        uint8_t* input = read_file(argv[index], &size);
        MrsError error;
        MrsArena* arena = input ? mrs_load(input, size, &error) : NULL;
        uint8_t* output = arena ? mrs_dump(arena, &length) : NULL;
        if (!output) {
            failed++;
            printf("ERROR   %s\n", argv[index]);
        } else if (length == size && memcmp(output, input, size) == 0) {
            exact++;
            printf("EXACT   %s\n", argv[index]);
        } else {
            differs++;
            printf("DIFFERS %s (%zu -> %zu bytes)\n", argv[index], size, length);
        }
        mrs_buffer_free(output, length);
        mrs_arena_free(arena);
        free(input);
    }
    printf("\n%d exact, %d differ, %d failed\n", exact, differs, failed);
    return failed ? 1 : 0;
}
