# C API examples

With the library [installed](../README.md#installation), run these from `capi/`. See the [C17 build and run commands](../README.md#getting-started).

## [`basic.c`](basic.c)

Load a Ruby array, edit its first element, serialize it and verify the reloaded value.

```sh
cc -std=c17 examples/basic.c $(pkg-config --cflags --libs marshal-rs) -o basic
./basic
```

## [`tokens.c`](tokens.c)

Read a stream token by token and write an edited copy into a fixed buffer.

```sh
cc -std=c17 examples/tokens.c $(pkg-config --cflags --libs marshal-rs) -o tokens
./tokens
```

## [`builder.c`](builder.c)

Build an object with a string and a bignum, serialize it and read its members back.

```sh
cc -std=c17 examples/builder.c $(pkg-config --cflags --libs marshal-rs) -o builder
./builder
```

## [`encoding.c`](encoding.c)

Tag bytes as Shift_JIS and read the tag back.

```sh
cc -std=c17 examples/encoding.c $(pkg-config --cflags --libs marshal-rs) -o encoding
./encoding
```

## [`convert.c`](convert.c)

Rewrite a Ruby 1.8 file into what Ruby 4.0 writes.

```sh
cc -std=c17 examples/convert.c $(pkg-config --cflags --libs marshal-rs) -o convert
./convert old.rxdata new.rxdata Shift_JIS
```

## [`fixture_check.c`](fixture_check.c)

Load files, dump them back and compare.

```sh
cc -std=c17 examples/fixture_check.c $(pkg-config --cflags --libs marshal-rs) -o fixture_check
./fixture_check Game/Data/*.rvdata2
```

## [`to_json.c`](to_json.c)

The counterpart of `to_json.rs`. Loads a Marshal file through the C API and writes it out as JSON with [yyjson](https://github.com/ibireme/yyjson) (vendored in `yyjson/`, MIT licensed). It uses a `no_std` build and registers `malloc`/`free`-backed hooks with `mrs_set_allocator` first.

```bash
cd capi
cargo cinstall --release --no-default-features --prefix="$PWD/target/capi-install"
```

```bash
# Linux/macOS
clang -std=c17 examples/to_json.c examples/yyjson/yyjson.c -I target/capi-install/include \
    -L target/capi-install/lib -l marshal_rs -o target/capi-install/to_json
LD_LIBRARY_PATH=target/capi-install/lib ./target/capi-install/to_json Map001.rvdata2 Map001.json

# Windows (clang targeting MSVC)
clang -std=c17 examples/to_json.c examples/yyjson/yyjson.c -I target/capi-install/include \
    -L target/capi-install/lib -l marshal_rs.dll -o target/capi-install/to_json.exe
./target/capi-install/to_json.exe Map001.rvdata2 Map001.json
```
