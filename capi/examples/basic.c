#include <marshal-rs/marshal-rs.h>

#include <stdio.h>

int main(void) {
    // Ruby Marshal.dump([1, 2, 3])
    const uint8_t input[] = { 4, 8, '[', 8, 'i', 6, 'i', 7, 'i', 8 };
    MrsError error;
    MrsArena* arena = mrs_load(input, sizeof input, &error);
    if (!arena) {
        fprintf(stderr, "Load failed: %d\n", (int)error);
        return 1;
    }
    MrsValueId root = mrs_root(arena);
    MrsValueId first = mrs_array_get(arena, root, 0);
    int64_t before;
    if (!mrs_as_i64(arena, first, &before) || !mrs_set_fixnum_value(arena, first, 42)) {
        mrs_arena_free(arena);
        return 1;
    }

    size_t length;
    uint8_t* bytes = mrs_dump(arena, &length);
    mrs_arena_free(arena);
    if (!bytes)
        return 1;
    MrsArena* copy = mrs_load(bytes, length, &error);
    mrs_buffer_free(bytes, length);
    if (!copy)
        return 1;
    int64_t after;
    bool ok = mrs_as_i64(copy, mrs_array_get(copy, mrs_root(copy), 0), &after) && after == 42;
    if (ok)
        printf("First element: %lld -> %lld\n", (long long)before, (long long)after);
    mrs_arena_free(copy);
    return ok ? 0 : 1;
}
