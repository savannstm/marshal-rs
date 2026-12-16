/* Tag bytes as Shift_JIS and read the tag back. */

#include <marshal-rs/marshal-rs.h>

#include <stdio.h>

int main(void) {
    /* Three katakana in Shift_JIS. */
    const uint8_t text[] = { 0x83, 0x65, 0x83, 0x58, 0x83, 0x67 };
    MrsArena* arena = mrs_arena_new();
    MrsValueId id = mrs_push_bytes(arena, text, sizeof text);
    /* Tagging never touches the bytes. */
    mrs_set_encoding_name(arena, id, (const uint8_t*)"Shift_JIS", 9);
    mrs_set_root(arena, id);

    size_t length = 0;
    uint8_t* bytes = mrs_dump(arena, &length);
    mrs_arena_free(arena);
    MrsError error;
    MrsArena* loaded = bytes ? mrs_load(bytes, length, &error) : NULL;
    mrs_buffer_free(bytes, length);
    if (!loaded)
        return 1;

    const uint8_t *name = NULL, *content = NULL;
    size_t name_len = 0, content_len = 0;
    bool ok = mrs_encoding_name(loaded, mrs_root(loaded), &name, &name_len) &&
              mrs_as_bytes(loaded, mrs_root(loaded), &content, &content_len);
    if (ok)
        printf("%.*s, %zu bytes\n", (int)name_len, (const char*)name, content_len);
    mrs_arena_free(loaded);
    return ok ? 0 : 1;
}
