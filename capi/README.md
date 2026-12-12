# marshal-rs-capi

C bindings for [`marshal-rs`](..).

## Installation

Download the `std` or `nostd` archive for your platform (`marshal-rs-<target>-<std|nostd>.tar.gz`) from [Releases](https://github.com/savannstm/marshal-rs/releases/latest), or install from the repository root with [cargo-c](https://github.com/lu-zero/cargo-c).

```sh
cargo cinstall --release -p marshal-rs-capi --prefix=/usr/local
```

## Getting started

[`basic.c`](examples/basic.c) - Load a Ruby array, edit its first element, serialize it and verify the reloaded value.

From `capi/` with the installed library on the search path, compile and run the C17 application.

```sh
cc -std=c17 examples/basic.c $(pkg-config --cflags --libs marshal-rs) -o basic
./basic
```

See also the [JSON exporter](examples/README.md).

### no_std

Build with `cargo build --release --no-default-features -p marshal-rs-capi`.

Call `mrs_set_allocator(host_alloc, host_free)` once before any other library call. Keep both callbacks valid for the lifetime of the process. They must work on every calling thread and must never unwind or call back into the library.

- `uint8_t *host_alloc(size_t size, size_t align)` (`MrsAllocFn`) returns at least `size` writable bytes aligned to `align` (a power of two), or `NULL` on failure. Live allocations must not overlap. Allocation failure can terminate the program.
- `void host_free(uint8_t *ptr, size_t size, size_t align)` (`MrsFreeFn`) receives the original pointer, size and alignment and returns nothing. An arena may defer reclamation until all allocations are released.

See [`dump_to_json.c`](examples/dump_to_json.c).

Optionally call `mrs_set_panic_handler(host_panic)` once before any other library call. `void host_panic(void)` (`MrsPanicFn`) runs on every panic and must never return or unwind. Without it, panics call `abort()` on hosted targets and spin on bare metal (`target_os = "none"`), so hosted targets must provide `abort()`.

## API

A `MrsValueId` identifies a node in one `MrsArena`. Check for `MRS_VALUE_ID_NONE` before using an ID. Typed readers return `false` on a type mismatch. Copy borrowed bytes before modifying their backing value or releasing the arena.

| Functions | Behavior |
| --- | --- |
| `mrs_set_allocator` | Register the host callbacks for `no_std`. |
| `mrs_set_panic_handler` | Register the host panic handler for `no_std`. |
| `mrs_load`, `mrs_load_ex`, `mrs_load_as` | Load one stream or get `NULL`. `mrs_load` reports `MrsError`, `mrs_load_ex` adds the offset in `MrsLoadError`, and `mrs_load_as` selects a `MrsRubyVersion`. |
| `mrs_load_many`, `mrs_load_many_as`, `mrs_arena_list_len`, `mrs_arena_list_take`, `mrs_arena_list_free` | Load concatenated streams into `MrsArenaList`, optionally for a chosen Ruby version. Taking an arena transfers it out of the list. |
| `mrs_arena_free`, `mrs_dump`, `mrs_buffer_free` | Manage arena lifetime and serialize the root to an owned buffer and length. |
| `mrs_root`, `mrs_kind` | Get the root ID or inspect a node's `MrsKind`. |
| `mrs_as_bool`, `mrs_as_i64`, `mrs_as_f64`, `mrs_as_bytes`, `mrs_class_name`, `mrs_as_path`, `mrs_as_regexp` | Read scalar values, byte spans, class names, paths or regular expression data. |
| `mrs_encoding_id`, `mrs_encoding_name`, `mrs_as_bignum_decimal`, `mrs_as_bignum_bytes` | Inspect an encoding ID or name and read large integers as decimal or binary data. |
| `mrs_hash_default`, `mrs_array_len`, `mrs_array_get`, `mrs_hash_len`, `mrs_hash_key_at`, `mrs_hash_value_at` | Traverse arrays and ordered hash pairs by index, including a hash's default value. |
| `mrs_members_len`, `mrs_member_name_at`, `mrs_member_value_at` | Enumerate object or struct members by name and value. |
| `mrs_flags`, `mrs_extension_count`, `mrs_extension_at`, `mrs_extra_ivar_count`, `mrs_extra_ivar_name_at`, `mrs_extra_ivar_value_at` | Inspect flags, module extensions and extra instance variables. |
| `mrs_hash_get_symbol`, `mrs_member_get`, `mrs_body` | Look up a symbol key or member, or follow a wrapped value. |
| `mrs_version`, `mrs_arena_new`, `mrs_arena_new_as`, `mrs_convert_to` | Query the Ruby version, create an empty arena or convert a graph for another target version and encoding. |
| `mrs_push_f64`, `mrs_set_root` | Insert a floating-point value or select the root node for serialization. |
| `mrs_push_nil`, `mrs_push_bool`, `mrs_push_fixnum`, `mrs_push_bytes`, `mrs_push_string`, `mrs_push_string_with_encoding`, `mrs_push_symbol`, `mrs_push_symbol_with_encoding`, `mrs_push_float_text` | Create scalar, string, byte or symbol nodes. Explicit encoding variants retain encoding metadata. |
| `mrs_push_bignum`, `mrs_push_regexp`, `mrs_push_class`, `mrs_push_module` | Create large integers, regular expressions and class or module references. |
| `mrs_push_array`, `mrs_push_hash`, `mrs_push_object`, `mrs_push_struct`, `mrs_push_user_marshal`, `mrs_push_data` | Build containers, named `MrsMember` collections or custom serialized objects using IDs in the same arena. |
| `mrs_set_user_class`, `mrs_clear_user_class`, `mrs_set_compare_by_identity`, `mrs_set_user_defined`, `mrs_push_extension`, `mrs_push_extra_ivar` | Edit class overrides, identity comparison, user-defined flags, module extensions and extra instance variables. |
| `mrs_set_array_value`, `mrs_set_hash_key`, `mrs_set_hash_value`, `mrs_set_hash_default`, `mrs_set_member_value` | Replace array slots, hash keys, values and defaults or named member values. |
| `mrs_set_fixnum_value`, `mrs_set_string_text`, `mrs_set_string_content`, `mrs_set_bytes_content`, `mrs_set_string_with_encoding`, `mrs_set_encoding`, `mrs_set_encoding_name`, `mrs_set_mantissa_bytes` | Modify numeric or string content, encoding metadata and float mantissa bytes. |

## License

Licensed under [WTFPL](https://www.wtfpl.net/).
