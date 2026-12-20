#![cfg(feature = "alloc")]

use marshal_rs::{Arena, ENCODING_ASCII_8BIT, ENCODING_US_ASCII, ENCODING_UTF_8, RubyVersion, dump, load, load_as};

/// `[bignum, I e:D u"\xc3\xa9" with encoding "Bogus", link to object 3]`. The `u` value sits inside an `I` wrap and an
/// `e` extension, so Ruby numbers it after its ivars: object 2 is the encoding name, object 3 the `u` value, and the
/// last element links to it.
const EXTENDED_USER_DEFINED_LINK: &[u8] = &[
    0x04, 0x08, 0x5b, 0x08, 0x6c, 0x2d, 0x07, 0x16, 0x16, 0x16, 0x00, 0x49, 0x65, 0x3a, 0x06, 0x44, 0x75, 0x3b, 0x00,
    0x07, 0xc3, 0xa9, 0x06, 0x3a, 0x0d, 0x65, 0x6e, 0x63, 0x6f, 0x64, 0x69, 0x6e, 0x67, 0x22, 0x0a, 0x42, 0x6f, 0x67,
    0x75, 0x73, 0x40, 0x08,
];

#[test]
fn an_extended_user_defined_value_is_numbered_after_its_ivars() {
    let arena = load(EXTENDED_USER_DEFINED_LINK).expect("the stream loads");

    assert_eq!(dump(&arena), EXTENDED_USER_DEFINED_LINK);
}

/// A stream with an instance variable named `""`, which the reader accepts. The envelope reader refuses an empty
/// ivar name, so the serializer must refuse the value too rather than write JSON it can't read back.
#[cfg(feature = "serde")]
#[test]
fn an_empty_instance_variable_name_is_refused_on_serialize() {
    let data: &'static [u8] = include_bytes!("fixtures/fuzz-ser-empty-ivar.bin");
    let arena = load(data).expect("the stream loads");

    let error = serde_json::to_string(&arena).unwrap_err();
    assert!(error.to_string().contains("empty name"), "{error}");
}

/// An `Object` whose class is `/IE` and which carries the wrapper ivar `E => true`. The reader keeps that ivar beside
/// the object's members, so the envelope's `__ivars` must read back the same way; reading it as a member made the
/// JSON change on the second round trip.
#[cfg(feature = "serde")]
#[test]
fn an_object_wrapper_ivar_survives_a_json_round_trip() {
    use serde::Deserialize;

    let data: &'static [u8] = include_bytes!("fixtures/fuzz-ser-object-ivar.bin");
    let arena = load(data).expect("the stream loads");
    let json = serde_json::to_string(&arena).expect("the value serializes");

    let mut de = serde_json::Deserializer::from_str(&json);
    let back = marshal_rs::Arena::<'static>::deserialize(&mut de).expect("own JSON parses");
    de.end().expect("own JSON ends");

    assert_eq!(serde_json::to_string(&back).expect("serializes again"), json);
}

/// `[Str("x", Shift_JIS), Symbol(:a, Shift_JIS), @3]`: both values carry inline `"Shift_JIS"` encoding strings, and the
/// trailing link targets the symbol's encoding string. `dump` must produce a stream whose own reload dumps identically.
#[test]
fn shared_encoding_names_across_strings_and_symbols_dump_stably() {
    let bytes = b"\x04\x08[\x08I\"\x06x\x06:\x0dencoding\"\x0eShift_JISI:\x06a\x06;\x00\"\x0eShift_JIS@\x08";
    let arena = load(bytes).expect("the stream loads");
    let first = dump(&arena);
    let reloaded = load(&first).expect("own output loads");
    assert_eq!(dump(&reloaded), first);
}

/// `I:"\xbe\xbe" 1 :"0" nil`: a non-ASCII symbol whose wrapper holds nothing that gives an encoding. Dumped bare, Ruby
/// 1.9 cannot read it back.
#[test]
fn a_non_ascii_symbol_keeps_its_wrapper_for_ruby_1_9() {
    use marshal_rs::{RubyVersion, load_as};

    let bytes = b"\x04\x08I:\x07\xbe\xbe\x06:\x060\x30";
    let arena = load_as(bytes, RubyVersion::V1_9_2).expect("the stream loads");

    load_as(&dump(&arena), RubyVersion::V1_9_2).expect("own output loads");
}

/// An array holding a hash with two `C:Hash` markers: a subclass that is named `Hash` and compares by identity. The
/// envelope dropped the second marker.
#[cfg(feature = "serde")]
#[test]
fn an_identity_hash_subclass_named_hash_survives_a_json_round_trip() {
    let bytes = b"\x04\x08[\x06C:\x09HashC;\x00{\x00";
    let arena = load(bytes).expect("the stream loads");
    let json = serde_json::to_string(&arena).expect("the value serializes");
    let back: marshal_rs::Arena<'static> = serde_json::from_str(&json).expect("own JSON parses");

    assert_eq!(serde_json::to_string(&back).expect("serializes again"), json);
    assert_eq!(dump(&back), bytes);
}

/// An object whose ivar is named `:""` and holds the same symbol inside an empty wrapper. Ruby 1.8 refuses a wrapped
/// name, so a 1.8 arena must not dump one.
#[test]
fn ruby_1_8_data_dumps_without_symbol_wrappers() {
    use marshal_rs::{RubyVersion, load_as};

    let bytes = b"\x04\x08o:\x06A\x06:\x00I:\x00\xff\x30";
    let arena = load_as(bytes, RubyVersion::V1_8_1).expect("the stream loads");

    load_as(&dump(&arena), RubyVersion::V1_8_1).expect("own output loads");
}

/// A class reference whose `E` ivar links to the class itself. Conversion took it for an encoding name and skipped it.
#[test]
fn a_class_that_names_itself_as_its_encoding_is_still_converted() {
    use marshal_rs::{RubyVersion, load_as};

    let bytes = b"\x04\x08[\x06Ic\x06A\x06:\x06E@\x06";
    let mut arena = load(bytes).expect("the stream loads");
    arena.convert_to(RubyVersion::V2_7, None).expect("converts");

    load_as(&dump(&arena), RubyVersion::V2_7).expect("converted output loads");
}

/// `[I:E 0, I:"a" 1 :E true]`: an empty wrapper around `:E`, which another symbol's wrapper then uses as its key. `dump`
/// wrapped the key as well, which does not load.
#[test]
fn an_encoding_key_is_never_dumped_wrapped() {
    let bytes = b"\x04\x08[\x07I:\x06E\x00I:\x06a\x06;\x00T";
    let arena = load(bytes).expect("the stream loads");

    load(&dump(&arena)).expect("own output loads");
}

/// A bare non-ASCII ivar name inside a symbol's wrapper, which Ruby 1.9 cannot read any more than one outside it.
#[test]
fn ruby_1_9_refuses_a_bare_non_ascii_name_inside_a_wrapper() {
    use marshal_rs::{RubyVersion, load_as};

    let bytes = b"\x04\x08I:\x06a\x06:\x06\xba0";

    assert!(load_as(bytes, RubyVersion::V1_9_2).is_err());
}

/// A class reference inside two wrappers, each giving it an `E` ivar. Ruby 3.3 and later load only one.
#[test]
fn conversion_leaves_a_class_reference_one_encoding_tag() {
    use marshal_rs::{RubyVersion, load_as};

    let bytes = b"\x04\x08IIc\x06A\x06:\x06ET\x06;\x00T";
    let mut arena = load_as(bytes, RubyVersion::V1_9_2).expect("the stream loads");
    arena.convert_to(RubyVersion::V3_4, None).expect("converts");

    load_as(&dump(&arena), RubyVersion::V3_4).expect("converted output loads");
}

/// A class reference inside two wrappers, each setting `E`. The last one wins, as in Ruby; keeping both made the JSON
/// change on a round trip.
#[cfg(feature = "serde")]
#[test]
fn a_class_reference_keeps_one_encoding_flag() {
    let arena = load(b"\x04\x08IIc\x06A\x06:\x06ET\x06;\x000").expect("the stream loads");
    let json = serde_json::to_string(&arena).expect("the value serializes");
    let back: marshal_rs::Arena<'static> = serde_json::from_str(&json).expect("own JSON parses");

    assert_eq!(serde_json::to_string(&back).expect("serializes again"), json);
}

/// Streams Ruby refuses, which `load_as` accepted: an encoding name with a NUL byte, an encoding that is `true`, a
/// symbol that is not valid UTF-8, and an instance variable on a symbol outside its own wrapper.
#[test]
fn load_as_refuses_what_ruby_4_refuses() {
    use marshal_rs::{RubyVersion, load_as};

    for bytes in [
        &include_bytes!("../fuzz/seeds/encoding-name-nul.bin")[..],
        include_bytes!("../fuzz/seeds/encoding-true.bin"),
        include_bytes!("../fuzz/seeds/symbol-invalid-utf8.bin"),
        include_bytes!("../fuzz/seeds/symbol-ivar.bin"),
    ] {
        assert!(load_as(bytes, RubyVersion::V4_0).is_err(), "{bytes:?}");
        load(bytes).expect("without a version, the stream loads");
    }
}

/// `i\x04\x1d\x00\x00\x98`: Linux Ruby reads +2550136861 and Windows Ruby a negative number.
#[test]
fn a_fixnum_past_32_bits_is_refused() {
    assert!(load(include_bytes!("../fuzz/seeds/fixnum-past-32-bits.bin")).is_err());
}

/// `:\xfc\0\0\0\0`: an empty symbol on Windows, and a negative length on Linux.
#[test]
fn a_length_past_32_bits_is_refused() {
    assert!(load(include_bytes!("../fuzz/seeds/length-past-32-bits.bin")).is_err());
}

#[test]
fn a_hex_float_keeps_its_fraction() {
    use marshal_rs::{RubyVersion, ValueRef, load_as};

    let bytes = include_bytes!("../fuzz/seeds/float-hex-fraction.bin");
    let arena = load_as(bytes, RubyVersion::V4_0).expect("the stream loads");

    assert_eq!(ValueRef::root(&arena).as_f64(), Some(13107.1875));
}

/// A binary symbol `:"\xff"` cannot be tagged UTF-8: Ruby would refuse the dump.
#[test]
fn convert_to_refuses_to_tag_a_symbol_with_an_encoding_it_is_not_valid_in() {
    use marshal_rs::RubyVersion;

    let bytes = include_bytes!("../fuzz/seeds/symbol-binary.bin");
    let mut arena = load(bytes).expect("the stream loads");

    assert!(arena.convert_to(RubyVersion::V4_0, Some(b"UTF-8")).is_err());
    assert_eq!(dump(&arena), bytes, "a refused conversion changes nothing");
}

/// A `_dump` value as an encoding name: its bytes become the name, which `dump` writes as a string.
#[test]
fn a_dumped_value_with_a_nul_is_no_encoding_name() {
    use marshal_rs::{RubyVersion, load_as};

    let bytes = include_bytes!("../fuzz/seeds/encoding-name-nul-dumped.bin");
    assert!(load_as(bytes, RubyVersion::V1_9_3).is_err());
}

/// Ruby 1.8 loads `A` with an `encoding` of `nil`. 3.3 and later keep a class's tag, and refuse that one.
#[test]
fn convert_to_refuses_a_class_tag_that_names_no_encoding() {
    use marshal_rs::{RubyVersion, load_as};

    let bytes = include_bytes!("../fuzz/seeds/class-encoding-nil.bin");
    let mut arena = load_as(bytes, RubyVersion::V1_8_7).expect("the stream loads");

    assert!(arena.convert_to(RubyVersion::V4_0, None).is_err());
    arena.convert_to(RubyVersion::V2_7, None).expect("2.7 drops the tag");
    load_as(&dump(&arena), RubyVersion::V2_7).expect("own output loads");
}

/// Two symbols that end up with the same name and encoding are one symbol on the wire. Retagging the second to
/// ASCII-8BIT leaves two arena symbols that write `:A`, and the dump must write it once, as a link, so that a reload
/// dumps the same bytes.
#[test]
fn symbols_that_write_the_same_name_are_written_once() {
    let mut arena = Arena::builder();
    let first = arena
        .push_symbol_with_encoding(b"A".to_vec(), ENCODING_UTF_8)
        .expect("a valid encoding");
    let second = arena
        .push_symbol_with_encoding(b"A".to_vec(), ENCODING_US_ASCII)
        .expect("a valid encoding");
    assert!(arena.set_encoding(second, ENCODING_ASCII_8BIT));
    let root = arena.push_array(&[first, second]).expect("an array");
    assert!(arena.set_root(root));

    let dumped = dump(&arena);
    let reloaded = load(&dumped).expect("the dump loads");
    assert_eq!(dump(&reloaded), dumped);
}

/// A 1.8 arena writes every symbol bare, so a symbol named `encoding` is the same one the dump writes for a regexp's
/// custom encoding, and the second must be a link.
#[test]
fn a_symbol_written_bare_is_one_symbol_with_the_encoding_tag_name() {
    let mut arena = Arena::builder_for(RubyVersion::V1_8_1);
    let regexp = arena.push_regexp_with_encoding_name(b"A".to_vec(), 0, b"Bogus");
    let symbol = arena
        .push_symbol_with_encoding(b"encoding".to_vec(), ENCODING_UTF_8)
        .expect("a valid encoding");
    let root = arena.push_array(&[regexp, symbol]).expect("an array");
    assert!(arena.set_root(root));

    let dumped = dump(&arena);
    let reloaded = load_as(&dumped, RubyVersion::V1_8_1).expect("the dump loads");
    assert_eq!(dump(&reloaded), dumped);
}

/// From 2.7 a class reference takes one tag, so a second `encoding` replaces the first instead of making two.
#[test]
fn a_repeated_class_encoding_replaces_the_first() {
    let mut arena = Arena::builder_for(RubyVersion::V3_3);
    let class = arena.push_class(b"A".to_vec()).expect("a class");
    let first = arena.push_bytes(b"Shift_JIS".to_vec());
    let second = arena.push_bytes(b"UTF-8".to_vec());
    assert!(arena.push_extra_ivar(class, b"encoding", first));
    assert!(arena.push_extra_ivar(class, b"encoding", second));
    assert!(arena.set_root(class));

    let dumped = dump(&arena);
    let reloaded = load_as(&dumped, RubyVersion::V3_3).expect("the dump loads");
    assert_eq!(dump(&reloaded), dumped);
}

/// A `_dump` value inside its own instance variables dumps as nil, which is no encoding name, so the builder keeps
/// such a value from being one, whichever way round it is built.
#[test]
fn a_dump_value_is_not_an_encoding_name() {
    let mut arena = Arena::builder_for(RubyVersion::V1_9_3);
    let class = arena.push_class(b"A".to_vec()).expect("a class");
    let name = arena.push_bytes(b"UTF-8".to_vec());
    assert!(arena.push_extra_ivar(class, b"encoding", name));
    assert!(!arena.set_user_defined(name, b"B".to_vec()));

    let dumped_name = arena.push_bytes(b"UTF-8".to_vec());
    assert!(arena.set_user_defined(dumped_name, b"B".to_vec()));
    assert!(!arena.push_extra_ivar(class, b"encoding", dumped_name));
}
