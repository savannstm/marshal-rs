## 6.0.0 [Unreleased]

### Breaking

- `Arena::push_symbol_with_encoding_name` returns `Option<ValueId>`.

### Added

- Added reader checkpoints to the Rust API.
- Added arena symbol and blob counts to the Rust API.
- Added `dump::dump_into` to the Rust API.
- Added `ReaderState` accessors to the Rust API.
- Added `wire::MAX_LEN`, the largest length a stream can hold.
- Added `ResumableReader`, `RubyVersion::{ALL, name, from_name}` and `Arena::push_hash_columns` to the Rust API.

### Changed

- Release archives now use `marshal-rs-<std|nostd>-<target>.tar.gz` for C and `marshal-rs-web-wasm32-unknown-unknown.tar.gz` for WebAssembly.

- `Writer` avoids quadratic copying on partial sink writes.
- `load` no longer takes quadratic time on a string that renames a custom encoding many times, nor `Arena::convert_to` on large arenas.
- `serde` envelopes now write a bignum over `MAX_CONVERTIBLE_BYTES` as a sign byte and its magnitude in binary, instead of failing.
- Writing a float for Ruby 1.9.3 and later is up to 5x faster, and `dump` reuses one buffer for float text.

### Fixed

- Fixed the links to the C, WebAssembly and Python examples.
- Dumping an arena loaded as Ruby 1.8 writes symbols without encoding wrappers, so the dump loads again as 1.8.
- A non-string `encoding` instance variable, including on an extended or subclassed value, is refused on load, so the dump loads back the same way.
- An envelope float that only Ruby 1.9.2 reads as a whole number is refused, so the dump loads back the same way.
- On a versioned arena, the builder refuses what Ruby could not load back: a `_dump` or `marshal_dump` value as an `encoding` instance variable, and from Ruby 2.7 a second instance variable on a class or module reference (a repeated one now replaces the first).
- Reading a value inside a cycle of `marshal_dump`/`_dump_data` wrappers took time proportional to the number of wrappers in the arena; it now takes time proportional to the cycle.
- `Reader::resume` now returns an error instead of panicking when its state does not fit the buffer.
- Retagging a non-ASCII symbol to `ASCII-8BIT` on a Ruby 1.9 arena now wraps it in an empty `TYPE_IVAR` so Ruby 1.9 and `load_as` can read the dumped stream.
- Deeply nested `__name` / `__encoding` name objects in `serde` envelopes could overflow the stack; bare name fields now accept only plain names or `{"__base64": ...}`.
- Float mantissa bytes were not counted against the `serde` serialization byte budget, allowing repeated links to a large mantissa tail to expand past the limit.
- `serde` deserialization now returns an error instead of panicking on byte payloads longer than `i32::MAX`.
- `Value.custom_encoding()` now returns custom encodings on symbols.
- Object links after a symbol with several encoding instance variables, or after an encoding set through a symbol link, now resolve to the right value.
- `Arena::builder_for` now refuses object instance variables that the target Ruby cannot load.
- `serde` envelopes with a second `__value` or `__members` key are now rejected.
- Deserializing deeply nested `serde` envelopes uses less stack.
- A versioned builder now refuses a symbol whose bytes are not valid in its encoding.
- Ruby 1.9 `load_as` and builders accept `Big5-HKSCS`, `Big5-UAO` and `CP951` symbols that Ruby 1.9 accepts.

### C API

- Added a token reader to the C API (`mrs_reader_*`).
- Added a token writer to the C API (`mrs_write_*`).
- Added `mrs_write_class`, `mrs_write_module` and the tag writers to the C API.
- The C library resizes buffers in place when it uses the system allocator.
- Callers must synchronize allocator registration and panic handler changes with library use.
- `mrs_set_allocator` accepts one callback pair in both builds.
- `mrs_set_allocator` returns `false` for missing callbacks or repeat calls.
- `mrs_set_panic_handler(NULL)` restores the default without `std`.
- C API entry points validate stream headers before copying input buffers.
- Fixed `items_arg` in the C API now bounds item counts against `isize::MAX / size_of::<T>()` to prevent undefined behavior on 32-bit targets.
- Fixed C API entry points now reject `NULL` handles, `NULL` buffers with nonzero lengths, and lengths above `i32::MAX` instead of invoking undefined behavior.

### WASM

- Added a `TokenReader` to the WASM bindings.
- Added a `TokenWriter` to the WASM bindings.
- Added `writeClass`, `writeModule` and the tag writers to `TokenWriter`.
- `TokenWriter` methods that take bytes throw `length_overflow` over `i32::MAX` bytes.
- `load` throws `unserializable`, not `invalid_envelope`, for a valid stream with no JS form (a value that refers back to itself, or nesting over 256 levels).
- The TypeScript types accept base64 text as a regexp source.

### Python

- Added Python bindings.
- `KIND_COUNT`, `TAG_BYTES` and `RUBY_VERSIONS` expose what the Python enums must match.
- `le_bytes_to_decimal` returns `None` over `MAX_CONVERTIBLE_BYTES`.
- A `Writer` sink must take all the bytes of a write.
- `Reader` no longer takes `symbols=`.
- Errors from invalid edits name the operation.
- `load` and `load_many` keep the input `bytes` alive instead of copying every payload out of it.
- A `Writer` sink gets each token in one `write` call, so a failed write leaves no half token.
- `Reader` stays failed after a read error.
- `Writer` leaves no partial token when a write does not fit.

## 5.1.1

- Fixed: the JSON, YAML or other serialized form of a float loaded with `load_as` could be rejected when read back, if only that Ruby takes its mantissa bytes (`0X` as text on 1.9, for one).

## 5.1.0

- Added `mrs_set_panic_handler`. The `no_std` C API no longer hardcodes CPU traps on panic; without a handler, it aborts on hosted targets and spins on bare metal.
- The `no_std` C API no longer requires `abort` on bare-metal targets.
- Raised the minimum Rust version to 1.85.
- Fixed: `dump` could write a non-ASCII symbol that Ruby 1.9, and `load_as` for 1.9, cannot read.
- Fixed: an unusual wrapper around the symbol `:E` or `:encoding` made `dump` write a stream that does not load.
- Fixed: data loaded with `load_as` for Ruby 1.8 could dump to a stream that Ruby 1.8 cannot read.
- Fixed: `convert_to` could report success and leave a class reference the target Ruby refuses.
- Fixed: a round trip through JSON or another `serde` format could lose a hash's compare-by-identity marker.
- Fixed: `load_as` for Ruby 1.9 and later accepted an encoding name with a NUL byte, or one that is not a string, which Ruby refuses.
- Fixed: `load_as` for Ruby 1.9 and later accepted a symbol whose bytes are not valid in its encoding, which Ruby refuses (2.7 takes US-ASCII, UTF-16 and UTF-32 ones).
- Fixed: `load_as` for Ruby 2.7 and later accepted instance variables on a symbol, which Ruby refuses.
- Fixed: `load_as` for Ruby 3.3 and later accepted an `E` that is not a boolean, or an unknown encoding name, on a class or module reference, which Ruby refuses.
- Fixed: a symbol's encoding now comes from the last instance variable in its wrapper, as in Ruby.
- Fixed: a four-byte integer or length past 32 bits, which Ruby reads differently on each platform, is refused instead of being read as a different number.
- Fixed: hexadecimal float text is read as each Ruby reads it, with fractions and `p` exponents.
- Fixed: `convert_to` now returns an error for an encoding name with a NUL byte or one that is not a string, or a symbol whose bytes are not valid in the encoding it would get, instead of writing data Ruby refuses.
- **Breaking:** Include the C header as `#include <marshal-rs/marshal-rs.h>`; the installed `pkg-config` file supports it under custom prefixes.

## 5.0.0

### Breaking

- `Arena::as_float_bytes`, `Arena::take_float_ascii` and C `mrs_as_float_text` are removed.
- JSON/`serde` input with an unknown key starting with `__`, or a `__class`, `__encoding`, `__default` or `old_module` flag where it has no effect, is now an error instead of being dropped.
- Integers outside `-2^30..2^30`, which Ruby cannot reliably read as a fixnum, are now bignums: from `push_fixnum`, C `mrs_push_fixnum`, `serde` input and loaded streams. `set_fixnum_value` and `mrs_set_fixnum_value` refuse them.

### Added

- Added `Arena::set_mantissa_bytes` and `Arena::mantissa_bytes`, and C `mrs_set_mantissa_bytes` with `MRS_MANTISSA_KEEP`, `_NEVER` and `_ALWAYS`: choose whether `dump` writes the mantissa bytes Ruby 1.9.2 and earlier add after a float's text, in any Ruby version.
- Added `ValueRef::as_float_text`, the text `dump` writes for a float. The serde envelope gives a float's mantissa bytes as a `mantissa` array.
- Added optional Ruby version conventions (1.8.1, 1.8.7, 1.9.2, 1.9.3, 2.7, 3.3, 3.4, 4.0): `load_as` and `load_many_as` refuse what that Ruby refuses, `Arena::builder_for` builds what it writes, and `Arena::convert_to` rewrites data for another one. C: `mrs_load_as`, `mrs_load_many_as`, `mrs_arena_new_as`, `mrs_convert_to`. WASM: a `version` argument on `load`, `loadMany`, `dump` and `dumpMany`.
- Added `Arena::push_f64` and C `mrs_push_f64`.
- Releases attach prebuilt C libraries (shared and static, `-O2 -g`) for Linux x86_64 and Windows x86_64 MSVC, with the header, and the WASM package.
- Added identity hashes: `Arena::set_compare_by_identity`, `ValueRef::compare_by_identity`, C `mrs_set_compare_by_identity` and `MRS_FLAG_IDENTITY`, and the `identity` envelope flag.
- Added `ValueRef::entry_at`, `member_at` and `get_bytes`.

### Changed

- Converting a bignum to decimal is about 30 times faster.
- Floats are stored as numbers, not text. `dump` writes each float's text as the arena's Ruby does: 17 digits up to 1.9.2, the shortest text after. A stream loaded without a version now dumps the shortest text: the value is the same, but the bytes may differ. Use `load_as` for byte-exact output.

### Removed

- Removed the `thiserror` dependency (`--no-default-features` now has zero dependencies).

### Fixed

- Fixed the links to the C, WebAssembly and Python examples.
- Fixed loading a hash subclass that compares by identity, as Ruby 3.3+ writes it, which failed.
- Fixed saving dropping the empty instance-variable wrappers Ruby 1.8 and 1.9 write around some `marshal_dump` values and binary symbols.
- Fixed an `E` or `encoding` instance variable with an unexpected value being changed or dropped on save.
- Fixed `as_f64` ignoring the mantissa bytes Ruby adds to the value. Like Ruby, it now reads text that is not a number as the number it starts with, or `0.0`, instead of returning nothing.
- Fixed a panic or a wrong symbol when a symbol link pointed at an unused or stale symbol table slot. The table passed to `Reader::new` must be empty.
- Fixed serialization refusing data that repeats a symbol many times.
- Fixed deeply nested envelopes failing to load when `__type` is not the first key, as with `serde_json::Value`.
- Fixed very slow or stalled `load` and `dump` on streams with many distinct encoding names.
- Fixed loading `nil` from CBOR and other formats that write it as an absent value, including inside an envelope whose `__type` is not first.
- Fixed `Arena::push_str_with_encoding` and `push_str_with_encoding_name` turning `ASCII-8BIT` strings into `UTF-8` after a `serde` round trip.
- Fixed `ValueRef::encoding_name`, `Arena::custom_encoding_of` and C `mrs_encoding_name` returning nothing for custom-encoded strings and regexps inside a `marshal_dump` or `_dump_data` wrapper.
- Fixed `dump` writing `:E` or `:encoding` twice instead of linking when the stream also uses them as symbols, and stabilized `dump` on streams where both a string and a symbol carry inline encoding names.
- Fixed `ValueRef::lookup` treating symbols with identical bytes in different encodings as equal keys.
- Fixed JSON/serde deserialization ignoring an empty `__class` on `user_class` and `user_defined` values, and rejecting non-canonical base64 padding bits.
- Fixed `Arena::set_array_*` and `set_member_*` leaving unreferenced nodes behind when a call fails.
- Fixed small files with long custom encoding names using huge amounts of memory on load.
- Fixed small files with long values repeated many times serializing into huge documents. This is now an error.
- Fixed `ValueRef::lookup` not matching string keys as Ruby does: it ignored encodings, and never matched a binary string against an encoded one.
- Fixed `push_extra_ivar` using memory quadratic in the number of instance variables when adding to several objects in turn.

### C

- Fixed a possible memory corruption in C when arenas from one `mrs_load_many` were freed on different threads.
- Fixed slow walks over large hashes and objects through the C API.
- Fixed C `mrs_dump` and `mrs_as_bignum_decimal` leaking a buffer when `out_len` is `NULL`.
- Fixed C `mrs_array_len`, `mrs_hash_len` and `mrs_members_len` returning non-zero counts for other container kinds, `mrs_set_string_with_encoding` rejecting `ASCII-8BIT` (`MRS_KIND_BYTES`) strings, and a startup race in `no_std` `mrs_set_allocator`.

### WASM

- Fixed WASM returning `undefined` instead of `null` for `nil`, which `JSON.stringify` dropped.

## 4.0.1

- **Found by fuzzing!!!** Fixed JSON round trip for objects that carry wrapper ivars (`I`-wrapped `E` etc.). Previously, `__ivars` on an `object` envelope was loaded as a member, so the JSON changed on the second round trip and `fuzz/ser` crashed. It now loads as an extra ivar, matching what Marshal loading produces.
- Changed deserializing an `object` envelope with `__ivars` now yields extra ivars rather than members. Affects `members()`, `extra_ivars()`, and `dump` output for those values. JSON written by earlier versions still loads, but may dump differently.

## 4.0.0

- **Breaking:** `load` now rejects bytes after the value, in Rust, C and WASM. Use `load_many` for files holding several streams.
- **Breaking:** `marshal_dump` and `_dump_data` values no longer merge into their body. `class_name()` returns the wrapper's class; use `body()` for the inner value's class.
- **Breaking:** Arena setters, and the `push_*` functions that take an id, a name or an encoding, return `None` or `false` on invalid input instead of panicking. Handle the failure case.
- **Breaking:** `Arena::set_class`, `clear_class`, `add_flags`, `remove_flags` and `set_flags` are removed. Use `set_user_class`, `set_user_defined` or `push_user_marshal` instead.
- **Breaking:** `Arena::set_string_text` now tags the string as UTF-8. Use `set_str_content` to keep its current encoding.
- **Breaking:** JSON marks `marshal_dump` and `_dump_data` values with `"__type": "user_marshal"` or `"data"` instead of `__flags`. Update parsers to check `__type`.
- Added Rust `Arena` methods for building and editing values, including encodings, `marshal_dump` wrappers and extra instance variables.
- Added `Envelope` to serialize binary data in a format's native byte type, such as CBOR byte strings.
- Fixed non-ASCII symbols, such as class and member names, losing their encoding when a file is saved again.
- Fixed instance variables other than the encoding being dropped from strings, arrays and hashes on save.
- Fixed a user-defined value inside an extended module (`I` then `e`) being numbered before its instance variables on load, so a later link to it pointed at the wrong object.
- Fixed serialization writing an instance variable with an empty name, which `load` refuses. Serialization now returns an error instead.
- Fixed JSON output replacing non-UTF-8 names and float text with U+FFFD. They are now kept as base64.
- JSON keys may appear in any order; `__type` no longer has to come first.
- JSON writes binary data as base64 strings instead of byte arrays. Byte arrays still load.
- WASM returns binary data as `Uint8Array`s instead of plain arrays.
- `ValueRef::as_str` returns nothing for strings declared in a non-UTF-8 encoding, even when their bytes are valid UTF-8.
- `extensions()` lists modules in the order they appear in the stream.
- A failed allocation in the C library aborts the process instead of returning an error. Only the first `mrs_set_allocator` call takes effect.
- **Breaking:** `load` reports a negative length or count, such as a negative instance-variable count, as `ReadError::NegativeLength` (`MRS_ERROR_NEGATIVE_LENGTH` in C, `negative_length` in WASM) instead of `LengthOverflow`. It gives the byte offset.
- Error messages say "unexpected type tag" instead of "unknown type tag" when a known tag appears where a symbol is required.
- `load` rejects a class or module with an empty name, as Ruby does. The error is `ReadError::EmptyName`, `MRS_ERROR_EMPTY_NAME` in C and `empty_name` in WASM. Such a stream used to load and then fail to dump.
- Bignums loaded with high zero bytes dump without them, as Ruby writes them.
- JSON class and module names without a UTF-8 tag stay untagged; a tag comes from `__ivars`. Such a name used to come back tagged, which changed its dump.
- `take_class_path` and `take_module_path` leave `nil` in place of the taken class or module, and `take_float_ascii` leaves `0.0`. Dumping after those calls used to produce a stream that failed to load.
- **Breaking:** `Arena::node` and the `Node` type are no longer public. Read values through `ValueRef` (`ValueRef::new` or `ValueRef::root`) instead.
- **Breaking:** `Arena::builder` is no longer a `const fn`.
- The minimum supported Rust version is now 1.81, up from 1.77.
