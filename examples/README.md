# Examples

Run any of these with `cargo run --example <name> [--features ...] -- <args>`.

## [`basic.rs`](basic.rs)

Loads a Ruby array, edits its first element, serializes it and reloads the result. The same flow as the [README](../README.md#usage).

```bash
cargo run --example basic
```

## [`tokens.rs`](tokens.rs)

Reads a stream token by token and writes an edited copy into a fixed buffer, with no allocator.

```bash
cargo run --example tokens --no-default-features
```

## [`builder.rs`](builder.rs)

Builds an object with a string and a bignum from nothing, serializes it and reads its members back.

```bash
cargo run --example builder
```

## [`encoding.rs`](encoding.rs)

Tags bytes as Shift_JIS and reads the tag back.

```bash
cargo run --example encoding
```

## [`convert.rs`](convert.rs)

Rewrites a Ruby 1.8 file into what Ruby 4.0 writes.

```bash
cargo run --example convert -- old.rxdata new.rxdata Shift_JIS
```

## [`to_json.rs`](to_json.rs)

Loads a Marshal file and writes it out as JSON, in the `serde` envelope (see `src/ser.rs`).

```bash
cargo run --example to_json -- path/to/Map001.rvdata2 path/to/Map001.json
```

## [`fixture_check.rs`](fixture_check.rs)

Loads every RPG Maker (XP/VX/VXAce) data file under a directory, dumps it back, and reports whether the round trip is byte-exact. A second directory also receives every re-dumped file.

```bash
cargo run --release --example fixture_check -- <dir> [out_dir]
```
