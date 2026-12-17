# marshal-rs

**`marshal-rs` is a BLAZINGLY 🦀🦀 FAST 🔥🔥 `no_std`-capable Rust implementation of Ruby-lang's `Marshal` binary format.**

Ports:

- [C API](capi/README.md) ([C17 example](capi/README.md#getting-started)).
- [WASM](wasm/README.md) ([browser and Node.js examples](wasm/README.md#getting-started)).
- [Python](python/README.md) ([Python 3.10 example](python/README.md#getting-started)).

## Installation

Requires Rust 1.85 or newer.

```bash
cargo add marshal-rs
```

### Features

| Feature | Gives you |
| --- | --- |
| _(none)_ | `wire`/`reader`/`writer`: a `no_std`, allocation-free tokenizer and token writer over `&[u8]` / a fixed `&mut [u8]`. Freestanding - usable from embedded Rust or through C API in a C/C++ project with no heap at the tokenizer level. |
| `alloc` | `Arena`, `ValueRef`, `load`/`dump` - the DOM most users want. |
| `std` _(default)_ | `alloc` plus `std::io`-backed I/O. |
| `serde` _(default)_ | `alloc` plus streaming `Serialize`/`Deserialize` for `Arena` (JSON or any other serde format - see below). |

## Usage

### Edit a Ruby array

`load` returns an `Arena<'a>`: a flat store of 16-byte `Copy` nodes addressed by `u32` handles. It borrows strings, bignum digits and mantissa bytes from the input, copying only what must outlive it. Call `.into_owned()` to detach it.

```rust
use marshal_rs::{ValueRef, dump, load};

fn main() -> Result<(), marshal_rs::ReadError> {
    // Ruby Marshal.dump([1, 2, 3])
    let bytes: &[u8] = &[0x04, 0x08, 0x5b, 0x08, 0x69, 0x06, 0x69, 0x07, 0x69, 0x08];
    let mut arena = load(bytes)?;
    let first = ValueRef::root(&arena).at(0).unwrap().id();
    arena.set_fixnum_value(first, 42).unwrap();

    let saved = dump(&arena);
    let copy = load(&saved)?;
    let values: Vec<_> = ValueRef::root(&copy).array().filter_map(|v| v.as_i64()).collect();
    assert_eq!(values, [42, 2, 3]);
    Ok(())
}
```

Changing a node updates every reference to it. To replace just one occurrence, change the slot in its container instead.

### Examples and tests

- [Examples guide](./examples/README.md)
- [Test guide](./tests/README.md)

### String encoding

The crate never transcodes or validates text: a loaded string's bytes are exactly those on the wire. A string with an `E` or `encoding` ivar that names an encoding other than `ASCII-8BIT` is `Kind::Str`; any other, an explicit `ASCII-8BIT` one included, is `Kind::Bytes`. `Kind::Regexp` carries the same tag.

- `ValueRef::encoding_id` / `encoding_name` give the declared encoding, from a table of Ruby's ~100 encodings (`marshal_rs::encoding`). A name outside the table (a newer Ruby, a native extension) uses `ENCODING_CUSTOM` with a side table, and round-trips just the same.
- `dump` rebuilds the `E`/`encoding` ivar from that tag, writing each encoding name once and linking to it afterwards, as Ruby does.
- Converting to a Rust string type is up to you (`encoding_rs`, ICU, ...). `as_str` succeeds only for a string declared UTF-8 or US-ASCII _whose bytes validate_, or a symbol whose name is valid UTF-8. A UTF-8-tagged string may be invalid (RPG Maker's compressed script data is). `as_bytes` works for every string.

**Symbols** have an encoding too (Ruby tags non-ASCII class, member and symbol names), kept and written back as it was, including no tag (Ruby 1.8, binary symbols). The same bytes under two encodings are two symbols.

**Changing an encoding** never touches or checks the bytes, like Ruby's `force_encoding`. `set_string_text` is the exception that tags: it replaces the text and marks it UTF-8 (or untagged bytes on a Ruby 1.8 arena).

### Ruby versions

By default `marshal-rs` follows no particular Ruby: `dump` writes back byte for byte what any of them wrote, floats excepted. A `RubyVersion` (`1.8.1` to `4.0`) asks for one Ruby's conventions.

- `load_as` / `load_many_as` refuse what that Ruby refuses, as far as the bytes alone tell. Nothing that needs your classes is checked.
- `Arena::builder_for` builds as that Ruby writes and refuses what it can't load.
- Without a version, `dump` writes the shortest float text, so the value is kept but the bytes may differ. Use `load_as` for byte-exact floats.
- `Arena::convert_to` rewrites an arena into what another Ruby writes. It transcodes nothing and doesn't convert what depends on the class, such as the contents of `Time` or `Set`.

All confirmed version differences and `load_as` rules are in [Ruby version differences](docs/ruby-versions.md).

### `serde`

With the `serde` feature, `Arena` implements `Serialize` / `Deserialize` directly, for any serde format. `nil`, booleans and fixnums are bare primitives; everything else is an envelope:

```json
{
  "__type": "array",
  "__class": "MyArray",
  "__flags": ["user_class"],
  "__value": [1, 2, 3]
}
```

- Object links are not preserved: shared structure becomes independent copies. Cycles, and nesting over 256 levels, are an error.
- The envelope carries no Ruby version. Use `convert_to` after reading one to target a Ruby.
- Put `__type` first. An envelope that doesn't is buffered, costing time and memory.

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
