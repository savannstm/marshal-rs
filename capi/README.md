# marshal-rs-capi

C bindings for [`marshal-rs`](../README.md).

## Installation

```bash
cargo install cargo-c # or binstall
cargo cinstall --release --manifest-path capi/Cargo.toml --prefix=/usr/local
```

Installs `libmarshal_rs` (shared and static), the header as `<marshal-rs/marshal.h>`, and a `pkg-config` file (`marshal-rs`). The header documents every function.

Prebuilt archives (`-O2 -g`, Linux x86_64 and Windows x86_64 MSVC) are attached to each [GitHub release](https://github.com/savannstm/marshal-rs/releases/latest). Linking the static library needs the system libraries Rust's `std` uses; `rustc --print native-static-libs` lists them.

## Usage

```c
#include <marshal-rs/marshal.h>
#include <stdio.h>

int main(void) {
    const uint8_t bytes[] = {0x04, 0x08, 0x5b, 0x07, 0x69, 0x06, 0x69, 0x07};
    MrsError error;
    MrsArena *arena = mrs_load(bytes, sizeof bytes, &error);
    if (!arena) {
        fprintf(stderr, "load failed: %d\n", (int)error);
        return 1;
    }

    MrsValueId root = mrs_root(arena);
    if (mrs_kind(arena, root) == MRS_KIND_ARRAY) {
        for (uint32_t i = 0; i < mrs_array_len(arena, root); i++) {
            int64_t number;
            if (mrs_as_i64(arena, mrs_array_get(arena, root, i), &number)) {
                printf("%lld\n", (long long)number);
            }
        }
    }

    size_t out_len;
    uint8_t *out = mrs_dump(arena, &out_len);
    /* ... */
    mrs_buffer_free(out, out_len);
    mrs_arena_free(arena);
    return 0;
}
```

## Examples

Building an arena and dumping it:

```c
#include <marshal-rs/marshal.h>

int build(void) {
    MrsArena *arena = mrs_arena_new_as(MRS_RUBY_VERSION_V4_0);
    if (!arena) {
        return 1;
    }

    MrsValueId items[] = {
        mrs_push_string(arena, (const uint8_t *)"hi", 2),
        mrs_push_fixnum(arena, 42),
    };
    mrs_set_root(arena, mrs_push_array(arena, items, 2));

    size_t out_len;
    uint8_t *out = mrs_dump(arena, &out_len);
    /* ... */
    mrs_buffer_free(out, out_len);
    mrs_arena_free(arena);
    return 0;
}
```

[`examples/dump_to_json.c`](examples/dump_to_json.c) loads a Marshal file and writes it out as JSON with yyjson; its build steps are in [`examples/README.md`](examples/README.md).

## Conventions

- **Borrowed pointers** (`mrs_as_bytes`, `mrs_class_name`, `mrs_as_path`, `mrs_as_regexp`, `mrs_encoding_name`, the name functions) stay valid until `mrs_arena_free`, including across later `mrs_push_*` and `mrs_set_*` calls.
- **Owned buffers** from `mrs_dump` and `mrs_as_bignum_decimal` are released with `mrs_buffer_free(buf, len)`. `mrs_dump` returns `NULL` if `out_len` is `NULL`, since the buffer could not be freed.
- **Out-parameters** may be `NULL`: the function then only answers whether the value is of that kind. A byte buffer may be `NULL` when its length is `0`.
- **Refusals** return `MRS_VALUE_ID_NONE` or `false` and change nothing. A foreign or stale id is harmless: `mrs_kind` returns `MRS_KIND_INVALID`, and the other functions answer as for a value of the wrong kind.
- **Lengths** above `i32::MAX` are refused, since Marshal cannot store them.
- **Versions**: functions that take a Ruby `version` take an `MRS_RUBY_VERSION_*` value as a `uint32_t`; an unknown value is refused.
- **`mrs_load`** copies the input once, so the buffer can be freed right after the call.
- **Threads**: an arena may be read from several threads at once, as long as none of them changes it. Each arena of an `MrsArenaList` may go to its own thread.
- **Out of memory** aborts the process; no function reports it.

## API

Every symbol below is in `marshal.h`; the signatures are copied from it.

### Types and constants

- `MrsArena`, `MrsArenaList`: opaque handles, released with `mrs_arena_free` and `mrs_arena_list_free`.
- `MrsValueId` (`uint32_t`): an index into an arena. `MRS_VALUE_ID_NONE` (`UINT32_MAX`) means "no value".
- `MrsKind`, `MrsError`, `MrsRubyVersion`: enums (`uint32_t` before C23).
- `MrsLoadError`: `{ MrsError code; size_t offset; }`, the error from `mrs_load_ex` and its siblings.
- `MrsMember`: `{ const uint8_t *name; size_t name_len; MrsValueId value; }`, for `mrs_push_object` and `mrs_push_struct`.
- `MrsAllocFn`, `MrsFreeFn`: allocator hooks for `mrs_set_allocator`.
- `MRS_KIND_*`: `NIL`, `TRUE`, `FALSE`, `FIXNUM`, `BIGNUM`, `FLOAT`, `BYTES`, `STR`, `SYMBOL`, `REGEXP`, `ARRAY`, `HASH`, `STRUCT`, `OBJECT`, `CLASS`, `MODULE`, `INVALID`.
- `MRS_ERROR_*`: `OK`, `UNEXPECTED_EOF`, `INVALID_HEADER`, `INVALID_TAG`, `SYMBOL_TABLE_FULL`, `UNKNOWN_SYMBOL_LINK`, `UNKNOWN_OBJECT_LINK`, `LENGTH_OVERFLOW`, `UNSUPPORTED`, `TRAILING_DATA`, `EMPTY_NAME`, `NEGATIVE_LENGTH`.
- `MRS_RUBY_VERSION_*`: `V1_8_1`, `V1_8_7`, `V1_9_2`, `V1_9_3`, `V2_7`, `V3_3`, `V3_4`, `V4_0`.
- `MRS_FLAG_*` (bits of `mrs_flags`): `USER_CLASS` (1), `DATA` (2), `USER_MARSHAL` (4), `USER_DEFINED` (8), `OLD_MODULE` (16), `IDENTITY` (32).
- `MRS_ENCODING_*` (ids from `mrs_encoding_id`): `ASCII_8BIT` (0), `US_ASCII` (66), `UTF_8` (74), `CUSTOM` (255, look the name up with `mrs_encoding_name`).
- `MRS_REGEXP_*` (option bits): `IGNORE_CASE` (1), `EXTENDED` (2), `MULTILINE` (4).
- `MRS_MANTISSA_*` (modes of `mrs_set_mantissa_bytes`): `KEEP` (0, the default), `NEVER` (1), `ALWAYS` (2).

### Allocator and version

```c
void mrs_set_allocator(MrsAllocFn alloc, MrsFreeFn free);
const char *mrs_version(void);
```

`mrs_set_allocator` is for `no_std` builds only; see [`no_std`](#no_std).

### Loading

```c
MrsArena *mrs_load(const uint8_t *buf, size_t len, MrsError *out_error);
MrsArena *mrs_load_ex(const uint8_t *buf, size_t len, MrsLoadError *out_error);
MrsArena *mrs_load_as(const uint8_t *buf, size_t len, uint32_t version, MrsLoadError *out_error);
MrsArenaList *mrs_load_many(const uint8_t *buf, size_t len, MrsLoadError *out_error);
MrsArenaList *mrs_load_many_as(const uint8_t *buf, size_t len, uint32_t version, MrsLoadError *out_error);
size_t mrs_arena_list_len(const MrsArenaList *list);
MrsArena *mrs_arena_list_take(MrsArenaList *list, size_t index);
void mrs_arena_list_free(MrsArenaList *list);
```

- `mrs_load_ex` also reports the byte offset of the error. `mrs_load_as` and `mrs_load_many_as` read as the given Ruby does (see the [root README](../README.md#ruby-versions)).
- `mrs_load_many` loads concatenated streams, such as an RPG Maker save. Take each arena out with `mrs_arena_list_take` (it is then yours to free with `mrs_arena_free`); `mrs_arena_list_free` releases the rest.

### Dumping and freeing

```c
void mrs_arena_free(MrsArena *arena);
uint8_t *mrs_dump(const MrsArena *arena, size_t *out_len);
void mrs_buffer_free(uint8_t *buf, size_t len);
```

`mrs_dump` returns a new buffer of Marshal bytes; free it with `mrs_buffer_free`. `mrs_arena_free(NULL)` and `mrs_buffer_free(NULL, _)` do nothing.

### Reading scalars

```c
MrsValueId mrs_root(const MrsArena *arena);
MrsKind mrs_kind(const MrsArena *arena, MrsValueId id);
bool mrs_as_bool(const MrsArena *arena, MrsValueId id, bool *out);
bool mrs_as_i64(const MrsArena *arena, MrsValueId id, int64_t *out);
bool mrs_as_f64(const MrsArena *arena, MrsValueId id, double *out);
bool mrs_as_bytes(const MrsArena *arena, MrsValueId id, const uint8_t **out_ptr, size_t *out_len);
bool mrs_class_name(const MrsArena *arena, MrsValueId id, const uint8_t **out_ptr, size_t *out_len);
bool mrs_as_path(const MrsArena *arena, MrsValueId id, const uint8_t **out_ptr, size_t *out_len);
bool mrs_as_regexp(const MrsArena *arena, MrsValueId id, const uint8_t **out_ptr, size_t *out_len, uint8_t *out_options);
bool mrs_encoding_id(const MrsArena *arena, MrsValueId id, uint8_t *out);
bool mrs_encoding_name(const MrsArena *arena, MrsValueId id, const uint8_t **out_ptr, size_t *out_len);
bool mrs_as_bignum_decimal(const MrsArena *arena, MrsValueId id, uint8_t **out_ptr, size_t *out_len);
bool mrs_as_bignum_bytes(const MrsArena *arena, MrsValueId id, bool *out_negative, const uint8_t **out_ptr, size_t *out_len);
```

- `mrs_as_bytes` works for strings, bytes and symbols. `mrs_as_i64` also accepts a bignum that fits.
- `mrs_class_name` is the value's declared class; `mrs_as_path` is a `Class`/`Module` value's own path.
- `mrs_as_regexp` writes the source and the `MRS_REGEXP_*` option bits.
- `mrs_as_bignum_decimal` returns a buffer to free with `mrs_buffer_free`; `mrs_as_bignum_bytes` returns the sign and little-endian magnitude, with no size limit.

### Containers

```c
uint32_t mrs_array_len(const MrsArena *arena, MrsValueId id);
MrsValueId mrs_array_get(const MrsArena *arena, MrsValueId id, uint32_t index);
uint32_t mrs_hash_len(const MrsArena *arena, MrsValueId id);
MrsValueId mrs_hash_key_at(const MrsArena *arena, MrsValueId id, uint32_t index);
MrsValueId mrs_hash_value_at(const MrsArena *arena, MrsValueId id, uint32_t index);
MrsValueId mrs_hash_default(const MrsArena *arena, MrsValueId id);
MrsValueId mrs_hash_get_symbol(const MrsArena *arena, MrsValueId id, const uint8_t *name, size_t name_len);
uint32_t mrs_members_len(const MrsArena *arena, MrsValueId id);
bool mrs_member_name_at(const MrsArena *arena, MrsValueId id, uint32_t index, const uint8_t **out_ptr, size_t *out_len);
MrsValueId mrs_member_value_at(const MrsArena *arena, MrsValueId id, uint32_t index);
MrsValueId mrs_member_get(const MrsArena *arena, MrsValueId id, const uint8_t *name, size_t name_len);
```

- The `*_len` functions return `0` for any other kind. Functions that return a value id give `MRS_VALUE_ID_NONE` when out of range or not found; the `*_name_at` and `*_extension_at` functions return `false` instead.
- `mrs_hash_get_symbol` and `mrs_member_get` scan linearly. For many lookups in one big hash, walk it once with `mrs_hash_key_at`.
- `mrs_member_get` takes an instance variable name with or without its `@`.

### Wrappers and extras

```c
MrsValueId mrs_body(const MrsArena *arena, MrsValueId id);
uint8_t mrs_flags(const MrsArena *arena, MrsValueId id);
uint32_t mrs_extension_count(const MrsArena *arena, MrsValueId id);
bool mrs_extension_at(const MrsArena *arena, MrsValueId id, uint32_t index, const uint8_t **out_ptr, size_t *out_len);
uint32_t mrs_extra_ivar_count(const MrsArena *arena, MrsValueId id);
bool mrs_extra_ivar_name_at(const MrsArena *arena, MrsValueId id, uint32_t index, const uint8_t **out_ptr, size_t *out_len);
MrsValueId mrs_extra_ivar_value_at(const MrsArena *arena, MrsValueId id, uint32_t index);
```

- Every function except `mrs_body` already reads through a `marshal_dump` or `_dump_data` wrapper to its body. `mrs_body` steps to the body itself, and `mrs_class_name`, `mrs_flags`, `mrs_extension_*` and `mrs_extra_ivar_*` describe the wrapper.
- `mrs_flags` returns a mask of `MRS_FLAG_*`.
- `mrs_extension_*` lists the modules the value was `extend`ed with, in stream order. `mrs_extra_ivar_*` lists instance variables other than its encoding.

### Building

```c
MrsArena *mrs_arena_new(void);
MrsArena *mrs_arena_new_as(uint32_t version);
bool mrs_set_root(MrsArena *arena, MrsValueId id);
MrsValueId mrs_push_nil(MrsArena *arena);
MrsValueId mrs_push_bool(MrsArena *arena, bool value);
MrsValueId mrs_push_fixnum(MrsArena *arena, int32_t value);
MrsValueId mrs_push_f64(MrsArena *arena, double value);
MrsValueId mrs_push_float_text(MrsArena *arena, const uint8_t *text, size_t len);
MrsValueId mrs_push_bignum(MrsArena *arena, bool negative, const uint8_t *magnitude, size_t len);
MrsValueId mrs_push_bytes(MrsArena *arena, const uint8_t *bytes, size_t len);
MrsValueId mrs_push_string(MrsArena *arena, const uint8_t *text, size_t len);
MrsValueId mrs_push_string_with_encoding(MrsArena *arena, const uint8_t *bytes, size_t len, const uint8_t *encoding, size_t encoding_len);
MrsValueId mrs_push_symbol(MrsArena *arena, const uint8_t *name, size_t len);
MrsValueId mrs_push_symbol_with_encoding(MrsArena *arena, const uint8_t *name, size_t len, const uint8_t *encoding, size_t encoding_len);
MrsValueId mrs_push_regexp(MrsArena *arena, const uint8_t *source, size_t len, uint8_t options, const uint8_t *encoding, size_t encoding_len);
MrsValueId mrs_push_class(MrsArena *arena, const uint8_t *path, size_t len);
MrsValueId mrs_push_module(MrsArena *arena, const uint8_t *path, size_t len, bool old);
MrsValueId mrs_push_array(MrsArena *arena, const MrsValueId *items, size_t count);
MrsValueId mrs_push_hash(MrsArena *arena, const MrsValueId *keys, const MrsValueId *values, size_t count, MrsValueId default_value);
MrsValueId mrs_push_object(MrsArena *arena, const uint8_t *class_, size_t class_len, const MrsMember *members, size_t count);
MrsValueId mrs_push_struct(MrsArena *arena, const uint8_t *class_, size_t class_len, const MrsMember *members, size_t count);
MrsValueId mrs_push_user_marshal(MrsArena *arena, const uint8_t *class_, size_t class_len, MrsValueId body);
MrsValueId mrs_push_data(MrsArena *arena, const uint8_t *class_, size_t class_len, MrsValueId body);
bool mrs_push_extension(MrsArena *arena, MrsValueId id, const uint8_t *module, size_t len);
bool mrs_push_extra_ivar(MrsArena *arena, MrsValueId id, const uint8_t *name, size_t name_len, MrsValueId value);
```

- `mrs_arena_new_as` builds as the given Ruby writes (see [`mrs_convert_to`](#converting)); it returns `NULL` for an unknown version. `mrs_arena_new` builds an arena that holds only `nil`.
- `mrs_push_string` requires valid UTF-8. `mrs_push_bytes` pushes a binary string.
- `mrs_push_symbol` picks the default tag; `mrs_push_symbol_with_encoding` chooses one.
- `mrs_push_float_text` takes the text Ruby writes; `mrs_push_f64` writes its value as the arena's Ruby does (4.0 without one).
- `mrs_push_regexp` and the `*_with_encoding` functions take `NULL, 0` for no encoding.
- `mrs_push_hash` takes `MRS_VALUE_ID_NONE` as `default_value` for no default.
- `mrs_push_object` and `mrs_push_struct` take member names with their `@` (for objects) and the struct's member names.
- `mrs_push_module`'s `old` writes the legacy module tag.

### Editing

```c
bool mrs_set_user_class(MrsArena *arena, MrsValueId id, const uint8_t *class_, size_t len);
bool mrs_clear_user_class(MrsArena *arena, MrsValueId id);
bool mrs_set_compare_by_identity(MrsArena *arena, MrsValueId id);
bool mrs_set_user_defined(MrsArena *arena, MrsValueId id, const uint8_t *class_, size_t len);
bool mrs_set_array_value(MrsArena *arena, MrsValueId id, uint32_t index, MrsValueId new_value);
bool mrs_set_hash_key(MrsArena *arena, MrsValueId id, uint32_t index, MrsValueId new_key);
bool mrs_set_hash_value(MrsArena *arena, MrsValueId id, uint32_t index, MrsValueId new_value);
bool mrs_set_hash_default(MrsArena *arena, MrsValueId id, MrsValueId new_default);
bool mrs_set_member_value(MrsArena *arena, MrsValueId id, const uint8_t *name, size_t name_len, MrsValueId new_value);
bool mrs_set_fixnum_value(MrsArena *arena, MrsValueId id, int32_t value);
bool mrs_set_string_text(MrsArena *arena, MrsValueId id, const uint8_t *text, size_t len);
bool mrs_set_string_content(MrsArena *arena, MrsValueId id, const uint8_t *bytes, size_t len);
bool mrs_set_bytes_content(MrsArena *arena, MrsValueId id, const uint8_t *bytes, size_t len);
bool mrs_set_string_with_encoding(MrsArena *arena, MrsValueId id, const uint8_t *bytes, size_t len, const uint8_t *encoding, size_t encoding_len);
bool mrs_set_encoding(MrsArena *arena, MrsValueId id, uint8_t encoding_id);
bool mrs_set_encoding_name(MrsArena *arena, MrsValueId id, const uint8_t *encoding, size_t len);
bool mrs_set_mantissa_bytes(MrsArena *arena, uint8_t mode);
```

The setters behave as their Rust counterparts: see [In-place mutation](../README.md#in-place-mutation) and [String encoding](../README.md#string-encoding).

- Slot setters: `mrs_set_array_value`, `mrs_set_hash_*`, `mrs_set_member_value`. They never add an entry.
- Content setters: `mrs_set_fixnum_value`, `mrs_set_string_*`, `mrs_set_bytes_content`, `mrs_set_encoding*`.
- `mrs_set_mantissa_bytes` takes an `MRS_MANTISSA_*` mode (see [Ruby versions](../README.md#ruby-versions)).

### Converting

```c
bool mrs_convert_to(MrsArena *arena, uint32_t version, const uint8_t *encoding, size_t encoding_len, MrsValueId *out_value, const uint8_t **out_reason, size_t *out_reason_len);
```

Rewrites the arena to what the Ruby `version` writes (see [Ruby versions](../README.md#ruby-versions)). `encoding` names the encoding given to untagged strings and non-ASCII names for 1.9 and later; pass `NULL, 0` to leave them binary. On `false` the arena is unchanged: `out_value` gets the value the target cannot load (or `MRS_VALUE_ID_NONE` for a bad version or encoding), and `out_reason` gets a UTF-8 explanation that stays valid for the life of the program.

## `no_std`

Built with `--no-default-features`, the library has no allocator of its own: register one with `mrs_set_allocator` before any other allocating call (every build exports it; with `std` it does nothing).

```c
typedef uint8_t* (*MrsAllocFn)(size_t size, size_t align);
typedef void (*MrsFreeFn)(uint8_t* ptr, size_t size, size_t align);
void mrs_set_allocator(MrsAllocFn alloc, MrsFreeFn free);
```

`alloc` returns at least `size` bytes aligned to `align` (a power of two), or `NULL`; `free` gets back exactly the `(ptr, size, align)` that `alloc` produced. Only the first call to `mrs_set_allocator` takes effect; later ones are ignored, since switching allocators while memory is outstanding would free it through the wrong one.

A failed allocation has no error return. If `alloc` returns `NULL`, or none was registered, the library's panic handler runs and calls C `abort()`, which the host must provide when linking (libc's will do). See [`examples/README.md`](examples/README.md) for a worked example.

## License

Licensed under [WTFPL](https://www.wtfpl.net/).
