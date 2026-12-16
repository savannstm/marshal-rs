/* File helpers shared by the examples. */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

/* The whole file, or NULL if it cannot be read or is empty. Release it with free(). */
static inline uint8_t* read_file(const char* path, size_t* size) {
    FILE* file = fopen(path, "rb");
    if (!file)
        return NULL;
    long length = fseek(file, 0, SEEK_END) == 0 ? ftell(file) : -1;
    uint8_t* bytes = NULL;
    if (length > 0 && fseek(file, 0, SEEK_SET) == 0) {
        *size = (size_t)length;
        bytes = malloc(*size);
        if (bytes && fread(bytes, 1, *size, file) != *size) {
            free(bytes);
            bytes = NULL;
        }
    }
    fclose(file);
    return bytes;
}

/* Writes a new file, never replacing one. */
static inline bool save_new(const char* path, const uint8_t* bytes, size_t size) {
    FILE* file = fopen(path, "wbx");
    if (!file)
        return false;
    bool ok = !size || fwrite(bytes, 1, size, file) == size;
    return fclose(file) == 0 && ok;
}
