# marshal-rs

**`marshal-rs` is a BLAZINGLY 🦀🦀 FAST 🔥🔥 `no_std`-capable Rust implementation of Ruby-lang's `Marshal` binary format.**

Ports:

- [C API](capi/README.md) ([C17 example](capi/README.md#getting-started)).
- [WASM](wasm/README.md) ([browser and Node.js examples](wasm/README.md#getting-started)).

## Installation

Requires Rust 1.85 or newer.

```bash
cargo add marshal-rs
```

## Usage

### Read a Ruby array

Loaded values live in a flat `Arena` of 16-byte `Copy` nodes addressed by `u32` handles.

`load` returns an `Arena<'a>` that borrows strings, bignum digits and mantissa bytes from the input buffer (`Cow<'a, [u8]>`), copying only what must outlive it. Call `.into_owned()` to detach it.

```rust
use marshal_rs::{load, ValueRef};

// Ruby Marshal bytes for [1, 2, 3]
let bytes: &[u8] = &[0x04, 0x08, 0x5b, 0x08, 0x69, 0x06, 0x69, 0x07, 0x69, 0x08];

let arena = load(bytes)?;
let root = ValueRef::root(&arena);
for item in root.array() {
    if let Some(n) = item.as_i64() {
        println!("{n}");
    }
}
# Ok::<(), marshal_rs::ReadError>(())
```

### Build a value and check the serialized result

```rust
use marshal_rs::{Arena, ValueRef, dump, load};

let mut arena = Arena::builder();
let first = arena.push_fixnum(12);
let second = arena.push_fixnum(34);
let root = arena.push_array(&[first, second]).unwrap();
assert!(arena.set_root(root));

// The array still points to the same node, so it sees the edit.
arena.set_fixnum_value(first, 42).unwrap();
let bytes = dump(&arena);
let loaded = load(&bytes)?;
let values: Vec<_> = ValueRef::root(&loaded).array().filter_map(|v| v.as_i64()).collect();
assert_eq!(values, [42, 34]);
# Ok::<(), marshal_rs::ReadError>(())
```

Changing a node updates every reference to it. To replace just one occurrence, change the slot in its container instead. Keep the original input alive while using a borrowed arena, or call `into_owned()` to detach it.

For other operations, see the [Rust API reference](https://docs.rs/marshal-rs/).

## Features

| Feature | Pulls in | Gives you |
| --- | --- | --- |
| _(none)_ | - | `wire`/`reader`/`writer`: a `no_std`, allocation-free tokenizer and token writer over `&[u8]` / a fixed `&mut [u8]`. Freestanding - usable from embedded Rust or through C API in a C/C++ project with no heap at the tokenizer level. |
| `alloc` | `alloc` | `Arena`, `ValueRef`, `load`/`dump` - the DOM most users want. |
| `std` | `alloc` | `std::io`-backed I/O. |
| `serde` | `alloc` | Streaming `Serialize`/`Deserialize` for `Arena` (JSON or any other serde format - see below). |

`std` and `serde` are enabled by default. Disable them for a leaner build:

```toml
marshal-rs = { version = "5", default-features = false, features = ["alloc"] }
```

For genuinely freestanding use (no allocator at all), depend with `default-features = false` and use only `marshal_rs::{wire, reader, writer}`.

## String encoding

The crate never transcodes or validates text: a loaded string's bytes are exactly those on the wire. A string with an `E` or `encoding` ivar is `Kind::Str`, any other is `Kind::Bytes` (implicitly `ASCII-8BIT`). `Kind::Regexp` carries the same tag.

- `ValueRef::encoding_id` / `encoding_name` give the declared encoding, from a table of Ruby's ~100 encodings (`marshal_rs::encoding`). A name outside the table (a newer Ruby, a native extension) uses `ENCODING_CUSTOM` with a side table, and round-trips just the same.
- `dump` rebuilds the `E`/`encoding` ivar from that tag, writing each encoding name once and linking to it afterwards, as Ruby does.
- Converting to a Rust string type is up to you (`encoding_rs`, ICU, ...). `as_str` succeeds only for a string declared UTF-8 or US-ASCII _whose bytes validate_, or a symbol whose name is valid UTF-8. A UTF-8-tagged string may be invalid (RPG Maker's compressed script data is). `as_bytes` works for every string.

**Symbols** have an encoding too (Ruby tags non-ASCII class, member and symbol names), kept and written back as it was, including no tag (Ruby 1.8, binary symbols). `encoding_id` / `encoding_name` answer as Ruby would (US-ASCII for an untagged ASCII name, ASCII-8BIT for any other untagged one), and `symbol_tag` gives what is stored. The same bytes under two encodings are two symbols. The builder tags names with [`default_symbol_encoding`](crate::encoding::default_symbol_encoding) (UTF-8 for non-ASCII UTF-8, none otherwise).

**Changing an encoding** never touches or checks the bytes, like Ruby's `force_encoding`:

- `set_encoding(id, encoding_id)` / `set_encoding_name(id, name)` re-tag a string, regexp or symbol. A string switches between `Kind::Bytes` and `Kind::Str` as it gains or loses an encoding.
- `set_string_text(id, String)` replaces the text and tags it **UTF-8**; `set_str_content(id, bytes)` keeps the tag; `set_str_with_encoding(id, bytes, encoding_id)` sets both.
- `push_symbol` picks the default tag; `push_symbol_with_encoding` / `push_symbol_with_encoding_name` choose one.

## Ruby versions

By default `marshal-rs` follows no particular Ruby: `load` reads, and `dump` writes back byte for byte (floats excepted, see below), what any of them wrote. A `RubyVersion` (`V1_8_1`, `V1_8_7`, `V1_9_2`, `V1_9_3`, `V2_7`, `V3_3`, `V3_4`, `V4_0`) asks for one Ruby's conventions:

```rust
use marshal_rs::{Arena, RubyVersion, dump, load_as};

// Ruby 1.8.7 strings have no encoding.
let mut arena = Arena::builder_for(RubyVersion::V1_8_7);
let text = arena.push_string("é".to_owned());
let number = arena.push_f64(1.5);
let root = arena.push_array(&[text, number]).ok_or("not a value of this arena")?;
arena.set_root(root);
let old = dump(&arena);
assert_eq!(old, b"\x04\x08[\x07\"\x07\xc3\xa9f\x081.5");

// The same data, as Ruby 4.0 writes it.
let mut arena = load_as(&old, RubyVersion::V1_8_7)?;
arena.convert_to(RubyVersion::V4_0, Some(b"UTF-8"))?;
assert_eq!(dump(&arena), b"\x04\x08[\x07I\"\x07\xc3\xa9\x06:\x06ETf\x081.5");
# Ok::<(), Box<dyn std::error::Error>>(())
```

- **`load_as` / `load_many_as`** refuse what that Ruby refuses, as far as the bytes alone tell (`ReadError::Unsupported`): from 2.7, for example, an instance variable on a number or class reference, an encoding on an array, or a symbol that is not valid in its encoding (2.7 takes US-ASCII, UTF-16 and UTF-32 ones). They also accept what every Ruby loads and `load` doesn't: negative instance variable counts, `extend` on `nil`, `true` and `false`, and trailing bytes. Nothing that needs your classes is checked.
- **`Arena::builder_for`** (and an arena from `load_as`) builds as that Ruby writes, and refuses what it can't load. For 1.8, names, symbols and `push_string` have no encoding; 1.9 binary symbols get their empty wrapper; only 3.3+ tags non-ASCII class and module paths and marks identity hashes. Methods given an encoding or text keep it as given.
- **Floats.** `dump` writes float text as the arena's Ruby does: 17 digits (`%.17g`) up to 1.9.2, the shortest text after. Without a version it writes the shortest text, so the value is kept but the bytes may differ; use `load_as` for byte-exact output.
- **Mantissa bytes** (the tail Ruby 1.9.2 and earlier add after float text) are kept, with the 17-digit text they come with. `push_f64` adds them for those versions where the value needs them. `Arena::set_mantissa_bytes` overrides: `None` (default) keeps each float's own, `Some(false)` writes none, `Some(true)` writes one for every float that needs it, in any Ruby. A float whose 17-digit text plus tail would not read back to its value keeps its own text.
- **`Arena::convert_to`** rewrites an arena into what another Ruby writes: float text, encoding tags, regexp option bits, class and module tags, and markers the target never writes. Load Ruby 1.8 data with `load_as` first, and name its text encoding when going to 1.9 or later (nothing is transcoded). It returns a `ConvertError`, changing nothing, if the target can't load the data. It doesn't convert what depends on the class: the order of instance variables and hash keys, and the contents of `Time`, `Range`, `Set`, exceptions, `Rational`, `Date` and the like.

Two differences from Ruby are deliberate: for 1.8 `_dump` values, whose links Ruby numbers in an order it can't read back, the crate writes the order Ruby reads; and `load_as` for 1.9 accepts the binary symbols 1.9 writes but can't read. All confirmed version differences and `load_as` rules are in [Ruby version differences](docs/ruby-versions.md).

## `serde`

With the `serde` feature, `Arena` implements `Serialize` / `Deserialize` directly, with no intermediate DOM, for any serde format. `nil`, booleans and fixnums are bare primitives; everything else is an envelope:

```json
{
  "__type": "array",
  "__class": "MyArray",
  "__flags": ["user_class"],
  "__value": [1, 2, 3]
}
```

See `src/ser.rs` for the full reference.

**Structure**

- `__type` is one of `bignum`, `float`, `bytes`, `str`, `symbol`, `regexp`, `array`, `hash`, `struct`, `object`, `class`, `module`, `user_marshal`, `data`.
- `__flags` holds any of `old_module`, `user_class`, `user_defined`, `identity` (a hash subclass that compares by identity).
- `struct` and `object` have `__members`, an array of `[name, value]` pairs, instead of `__value`. A `hash` with a default value has `__default`.
- A hash's `__value` is an array of `[key, value]` pairs, since keys aren't always strings.
- A `marshal_dump` / `_dump_data` wrapper is `{"__type": "user_marshal" | "data", "__class": "Foo", "__value": <the body's envelope>}`.
- Instance variables other than the encoding are `[name, value]` pairs in `__ivars`; `extend`s are in `__extensions`.

**Text and bytes**

- A `str`, `float`, `symbol`, `class` or `module` `__value` is plain text when its bytes are valid UTF-8, otherwise base64 with `"__base64": true` (raw bytes under `BinaryMode::Bytes`).
- A `str` or `regexp` with a non-default encoding names it in `__encoding`. A `symbol` has `__encoding` only when its tag differs from the default for its bytes.
- A name (`__class`, `__extensions`, `__encoding`, member and ivar names) is a string, or `{"__base64": ...}` when not UTF-8. A name with a non-default tag (which Ruby reads but never writes) is `{"__name": "Plain", "__encoding": "Shift_JIS"}` or `{"__base64": "...", "__encoding": "..."}`.
- A float with mantissa bytes has an extra array: `{"__type": "float", "__value": "0.10000000000000001", "mantissa": [153, 154]}`. Floats from Ruby before 1.9, with mantissa bytes after a NUL, also round-trip exactly.
- `bytes` values and `regexp` sources are base64 (standard alphabet, padded). To use the format's own byte type (`Uint8Array` in `serde-wasm-bindgen`, byte strings in CBOR or `MessagePack`), serialize `marshal_rs::ser::Envelope { arena: &arena, binary: BinaryMode::Bytes }`. Deserializing accepts both forms, and the older JSON byte arrays.

**Limits and errors**

- Object links and cycles are not preserved: shared or self-referential structure becomes independent copies.
- The envelope carries no Ruby version, nor what only some Rubies write (`extend` on `nil` or a boolean, the empty instance-variable wrappers of 1.8 and 1.9). Use `convert_to` after reading one to target a Ruby.
- Errors: unknown `__flags` or `__` keys; `__class`, `__encoding`, `__default` or `old_module` on a type that can't have it; empty class or module paths; nesting deeper than `marshal_rs::ser::MAX_NESTING` (256), reading or writing; and writing a document that shared values would expand far beyond the arena's size.
- Keys may come in any order, but an envelope whose `__type` is not first is buffered, costing time and memory.

## References

- [marshal.c](https://github.com/ruby/ruby/blob/master/marshal.c) - the authoritative reference for every wire-format detail in this crate.
- [TypeScript implementation of Marshal](https://github.com/hyrious/marshal) (the original inspiration for this project).
- [Official documentation for Marshal format](https://docs.ruby-lang.org/en/master/marshal_rdoc.html)

## Support

[Me](https://github.com/savannstm), the maintainer of this project, is a poor college student from Eastern Europe.

If you could, please consider supporting us through:

- [Boosty](https://boosty.to/mcdeimos) (has lower fees)
- [Ko-fi](https://ko-fi.com/savannstm)

Even if you don't, we will still continue working on the project anyways.

## License

Licensed under [WTFPL](https://www.wtfpl.net/).
