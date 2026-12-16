/* Build an object with a string and a bignum, serialize it and read its members back. */

#include <marshal-rs/marshal-rs.h>

#include <stdio.h>

#define TEXT(literal) (const uint8_t*)(literal), sizeof(literal) - 1

int main(void) {
    MrsArena* arena = mrs_arena_new();
    /* 2^64, little-endian. */
    const uint8_t magnitude[9] = { 0, 0, 0, 0, 0, 0, 0, 0, 1 };
    const MrsMember members[] = {
        { TEXT("@name"), mrs_push_string(arena, TEXT("Alice")) },
        { TEXT("@gold"), mrs_push_bignum(arena, false, magnitude, sizeof magnitude) },
    };
    size_t length = 0;
    uint8_t* bytes = NULL;
    if (mrs_set_root(arena, mrs_push_object(arena, TEXT("Actor"), members, 2)))
        bytes = mrs_dump(arena, &length);
    mrs_arena_free(arena);

    MrsError error;
    MrsArena* loaded = bytes ? mrs_load(bytes, length, &error) : NULL;
    mrs_buffer_free(bytes, length);
    if (!loaded)
        return 1;

    MrsValueId root = mrs_root(loaded);
    for (uint32_t index = 0; index < mrs_members_len(loaded, root); index++) {
        const uint8_t* name = NULL;
        size_t name_len = 0;
        mrs_member_name_at(loaded, root, index, &name, &name_len);
        MrsValueId value = mrs_member_value_at(loaded, root, index);
        printf("%.*s: kind %u\n", (int)name_len, (const char*)name, (unsigned)mrs_kind(loaded, value));
    }
    mrs_arena_free(loaded);
    return 0;
}
