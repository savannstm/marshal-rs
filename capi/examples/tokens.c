/* Read a stream token by token and write an edited copy into a fixed buffer. */

#include <marshal-rs/marshal-rs.h>

#include <stdio.h>

int main(void) {
    /* Ruby Marshal.dump([1, 2, true]) */
    const uint8_t input[] = { 0x04, 0x08, '[', 0x08, 'i', 0x06, 'i', 0x07, 'T' };
    uint8_t buffer[32];
    MrsWriter writer = { buffer, sizeof buffer, 0 };
    MrsReader* reader = mrs_reader_new(input, sizeof input, NULL);
    MrsToken token;

    bool ok = reader && mrs_reader_next(reader, &token) && token.kind == MRS_TOKEN_KIND_ARRAY &&
              mrs_write_header(&writer) && mrs_write_array_header(&writer, token.count);
    /* Copy the array, adding one to every integer. */
    for (uint32_t left = ok ? token.count : 0; ok && left; left--) {
        ok = mrs_reader_next(reader, &token);
        if (!ok)
            break;
        switch (token.kind) {
            case MRS_TOKEN_KIND_FIXNUM:
                ok = mrs_write_fixnum(&writer, token.value + 1);
                break;
            case MRS_TOKEN_KIND_TRUE:
            case MRS_TOKEN_KIND_FALSE:
                ok = mrs_write_bool(&writer, token.kind == MRS_TOKEN_KIND_TRUE);
                break;
            case MRS_TOKEN_KIND_NIL:
                ok = mrs_write_nil(&writer);
                break;
            default:
                ok = false;
        }
    }
    mrs_reader_free(reader);

    for (size_t index = 0; ok && index < writer.len; index++)
        printf("%02x ", buffer[index]);
    printf("\n");
    return ok ? 0 : 1;
}
