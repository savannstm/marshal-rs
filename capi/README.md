# marshal-rs-capi

C bindings for [`marshal-rs`](..).

## Installation

Download the `std` or `nostd` archive for your platform (`marshal-rs-<std|nostd>-<target>.tar.gz`) from [Releases](https://github.com/savannstm/marshal-rs/releases/latest), or install from the repository root with [cargo-c](https://github.com/lu-zero/cargo-c).

```sh
cargo cinstall --release -p marshal-rs-capi --prefix=/usr/local
```

## Usage

[`basic.c`](examples/basic.c) - Load a Ruby array, edit its first element, serialize it and verify the reloaded value.

From `capi/` with the installed library on the search path, compile and run the C17 application.

```sh
cc -std=c17 examples/basic.c $(pkg-config --cflags --libs marshal-rs) -o basic
./basic
```

See the [examples](examples/README.md) and [tests](tests/README.md) for commands and required inputs.

### Edit a Ruby value

`mrs_load` returns an arena or `NULL` with a `MrsError`. Values are IDs scoped to that arena. Edit them before calling `mrs_dump`. Keep the arena alive while using borrowed pointers.

### Build and convert objects

Create an arena with `mrs_arena_new`, add values with the `mrs_push_*` functions and select the root with `mrs_set_root`. See [building an object](examples/builder.c) and [tagging strings](examples/encoding.c).

For [version conversion](examples/convert.c), load with `mrs_load_as` and apply `mrs_convert_to`. The encoding label describes the existing bytes. It does not transcode them.

### Read a token stream

Advance with `mrs_reader_next` and emit tokens with the `mrs_write_*` functions. The [token example](examples/tokens.c) rewrites an array without building the object graph.

### Runtime callbacks

Build with `cargo build --release --no-default-features -p marshal-rs-capi`.

Call `mrs_set_allocator(host_alloc, host_free)` before any other library call to use a custom allocator in either build. It returns `true` once and `false` for a missing callback or repeated registration. With `std`, the system allocator is the default. Without `std`, register before any allocating operation. Serialize registration and finish it before any thread uses the Rust global allocator. No allocations may be outstanding. Both callbacks must remain valid for the life of the process, work on every calling thread and never unwind or reenter the library.

- `uint8_t *host_alloc(size_t size, size_t align)` (`MrsAllocFn`) returns at least `size` writable bytes aligned to `align` (a power of two), or `NULL` on failure. Live allocations must not overlap. Allocation failure can terminate the program.
- `void host_free(uint8_t *ptr, size_t size, size_t align)` (`MrsFreeFn`) receives the original pointer, size and alignment and returns nothing. An arena may defer reclamation until all allocations are released.

See [`to_json.c`](examples/to_json.c).

With `std`, `mrs_set_panic_handler` does nothing. Without `std`, pass a `void host_panic(void)` callback (`MrsPanicFn`) or `NULL` to restore the default. Synchronize handler changes with all library calls and other handler changes. Handlers must remain valid for the life of the process and never return, unwind or reenter the library. The default calls `abort()` on hosted targets and spins on bare metal (`target_os = "none"`).

The API is documented on its declarations in the `marshal-rs/marshal-rs.h` header.

## License

Licensed under [WTFPL](https://www.wtfpl.net/).
