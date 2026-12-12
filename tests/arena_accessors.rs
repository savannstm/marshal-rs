#![allow(
    clippy::cast_possible_truncation,
    reason = "Fixture values are bounded, or intentionally reduced to wire-format bytes."
)]
#![allow(
    clippy::cast_sign_loss,
    reason = "Fixture values are bounded, or intentionally reduced to wire-format bytes."
)]
#![cfg(feature = "alloc")]
//! The read-side accessors on `Arena` itself, checked against values built with the builder.

use marshal_rs::{Arena, ENCODING_ASCII_8BIT, ENCODING_CUSTOM, ENCODING_US_ASCII, ValueRef};

#[test]
fn class_and_symbol_accessors_read_back_what_was_pushed() {
    let mut arena = Arena::builder();
    let object = arena.push_object(b"Point".to_vec(), &[]).unwrap();
    let class = arena.class_of(object).unwrap();

    assert_eq!(arena.symbol_bytes(class), b"Point");
    assert_eq!(arena.symbol_str(class), Some("Point"));
    assert_eq!(arena.symbol_encoding(class), ENCODING_ASCII_8BIT);
    assert_eq!(arena.symbol_effective_encoding(class), ENCODING_US_ASCII);
    assert_eq!(arena.symbol_custom_encoding(class), None);
    assert_eq!(arena.symbol_unusual_tag(class), None);

    assert_eq!(arena.class_of(0), None, "nil has no class");
    assert_eq!(arena.class_of(999), None, "an id outside the arena has no class");
}

#[test]
fn symbol_str_is_none_for_bytes_that_are_not_utf8() {
    let mut arena = Arena::builder();
    let object = arena.push_object(vec![0xff], &[]).unwrap();
    let class = arena.class_of(object).unwrap();
    assert_eq!(arena.symbol_str(class), None);
}

#[test]
fn a_symbol_with_an_unknown_encoding_keeps_its_name() {
    let mut arena = Arena::builder();
    let symbol = arena.push_symbol_with_encoding_name(b"sym".to_vec(), b"Bogus");
    let value = ValueRef::new(&arena, symbol);
    assert_eq!(value.symbol_tag(), Some(ENCODING_CUSTOM));
    assert_eq!(value.encoding_name(), Some(&b"Bogus"[..]));
}

#[test]
fn extensions_are_listed_per_value() {
    let mut arena = Arena::builder();
    let object = arena.push_object(b"Foo".to_vec(), &[]).unwrap();
    assert!(arena.push_extension(object, b"Mixin".to_vec()));

    let modules: Vec<&[u8]> = arena.extensions_of(object).map(|sym| arena.symbol_bytes(sym)).collect();
    assert_eq!(modules, [&b"Mixin"[..]]);
    assert_eq!(arena.extensions_of(0).count(), 0);
}

#[test]
fn custom_encoding_of_names_only_unknown_encodings() {
    let mut arena = Arena::builder();
    let tagged = arena.push_str_with_encoding_name(b"x".to_vec(), b"Bogus");
    let wrapped = arena.push_user_marshal(b"Wrap".to_vec(), tagged).unwrap();
    let known = arena.push_str_with_encoding_name(b"y".to_vec(), b"UTF-8");
    assert_eq!(arena.custom_encoding_of(tagged), Some(&b"Bogus"[..]));
    assert_eq!(arena.custom_encoding_of(wrapped), Some(&b"Bogus"[..]));
    assert_eq!(ValueRef::new(&arena, wrapped).encoding_name(), Some(&b"Bogus"[..]));
    assert_eq!(arena.custom_encoding_of(known), None);
}

#[test]
fn a_marshal_dump_wrapper_points_at_its_body() {
    let mut arena = Arena::builder();
    let body = arena.push_fixnum(1);
    let wrapper = arena.push_user_marshal(b"Wrap".to_vec(), body).unwrap();

    assert_eq!(arena.body_of(wrapper), Some(body));
    assert_eq!(arena.body_of(body), None, "a plain value has no body");
    assert_eq!(arena.body_of(999), None);
    assert!(arena.class_of(wrapper).is_some());
}

#[test]
fn ties_to_even_and_edge_float_parsing_round_trip() {
    use marshal_rs::{RubyVersion, dump, load_as};

    // Exact halfway 17-digit tie-to-even values (odd and even 16th digit) in 1.9.2 text mode.
    for bits in [0x3fb0_00c0_0000_0000u64, 0x3f80_0100_0000_0000u64] {
        let val = f64::from_bits(bits);
        let mut arena = Arena::builder_for(RubyVersion::V1_9_2);
        let f = arena.push_f64(val);
        arena.set_root(f);
        let bytes = dump(&arena);
        let back = load_as(&bytes, RubyVersion::V1_9_2).unwrap();
        assert_eq!(ValueRef::root(&back).as_f64().map(f64::to_bits), Some(bits));
    }

    // Negative hex and invalid hex in 1.9+.
    let neg_hex = load_as(b"\x04\x08f\x0a-0x10", RubyVersion::V1_9_3).unwrap();
    assert_eq!(ValueRef::root(&neg_hex).as_f64(), Some(-16.0));
    let bad_hex = load_as(b"\x04\x08f\x090xZZ", RubyVersion::V1_9_3).unwrap();
    assert_eq!(ValueRef::root(&bad_hex).as_f64(), Some(0.0));

    // Overflowing decimal with mantissa tail in 1.9.3 vs 2.7.
    let pos_inf_tail = load_as(b"\x04\x08f\x0c1e400\x00\x01", RubyVersion::V1_9_3).unwrap();
    assert_eq!(
        ValueRef::root(&pos_inf_tail).as_f64().map(f64::to_bits),
        Some(0xfff8_0000_0000_0000)
    );
    let neg_inf_tail = load_as(b"\x04\x08f\x0d-1e400\x00\x01", RubyVersion::V1_9_3).unwrap();
    assert_eq!(
        ValueRef::root(&neg_inf_tail).as_f64().map(f64::to_bits),
        Some(0x7ff8_0000_0000_0000)
    );
    let inf_27 = load_as(b"\x04\x08f\x0c1e400\x00\x01", RubyVersion::V2_7).unwrap();
    assert_eq!(ValueRef::root(&inf_27).as_f64(), Some(f64::INFINITY));

    // Mantissa tail > 138 bytes (scale < -1100) truncates cleanly.
    let mut long_tail = Vec::from(&b"\x04\x08f"[..]);
    let body_len = 4 + 144;
    long_tail.push(1); // 1-byte positive int length
    long_tail.push(body_len as u8);
    long_tail.extend_from_slice(b"1.5\x00");
    long_tail.extend(core::iter::repeat_n(0xffu8, 144));
    let mut shorter_tail = Vec::from(&b"\x04\x08f"[..]);
    shorter_tail.push(1);
    shorter_tail.push((4 + 140) as u8);
    shorter_tail.extend_from_slice(b"1.5\x00");
    shorter_tail.extend(core::iter::repeat_n(0xffu8, 140));
    let a_long = load_as(&long_tail, RubyVersion::V1_9_2).unwrap();
    let a_short = load_as(&shorter_tail, RubyVersion::V1_9_2).unwrap();
    assert_eq!(
        ValueRef::root(&a_long).as_f64().map(f64::to_bits),
        ValueRef::root(&a_short).as_f64().map(f64::to_bits)
    );
}

#[test]
fn float_tail_replacement_mantissa_bytes_and_nan_always_mode() {
    use marshal_rs::{RubyVersion, dump, load_as};

    // 1.8 float with custom text + tail -> convert to 1.9.2 (updates tail, drops float_text) -> 2.7 (clears tail).
    let mut arena = load_as(b"\x04\x08f\x0d1e+017\x00\xa0", RubyVersion::V1_8_7).unwrap();
    arena.convert_to(RubyVersion::V1_9_2, None).unwrap();
    arena.convert_to(RubyVersion::V2_7, None).unwrap();
    assert_eq!(ValueRef::root(&arena).as_f64(), Some(1e17));

    // mantissa_bytes() getter/setter and Some(true) on NaN (no tail).
    let mut b = Arena::builder_for(RubyVersion::V1_9_2);
    assert_eq!(b.mantissa_bytes(), None);
    b.set_mantissa_bytes(Some(true));
    assert_eq!(b.mantissa_bytes(), Some(true));
    let nan = b.push_f64(f64::NAN);
    b.set_root(nan);
    assert_eq!(dump(&b), b"\x04\x08f\x08nan");
}

#[test]
fn into_owned_keeps_custom_encoding_symbols_and_interns_new_ones() {
    use marshal_rs::{dump, load};

    // Two symbols sharing a custom encoding name -> into_owned() + interning deduplicates encoding_blobs.
    let stream = b"\x04\x08[\x07I:\x06a\x06:\x0dencoding\"\x0aBogusI:\x06b\x06;\x06\"\x0aBogus";
    let loaded = load(stream).unwrap();
    let mut owned = loaded.into_owned();
    let c = owned.push_symbol(b"c".to_vec());
    let a_again = owned.push_symbol_with_encoding_name(b"a".to_vec(), b"Bogus");
    let root = ValueRef::root(&owned);
    let a = root.at(0).unwrap();
    let b = root.at(1).unwrap();
    assert_eq!(a.encoding_name(), Some(&b"Bogus"[..]));
    assert_eq!(b.encoding_name(), Some(&b"Bogus"[..]));
    assert_eq!(ValueRef::new(&owned, a_again).encoding_name(), Some(&b"Bogus"[..]));
    assert_eq!(ValueRef::new(&owned, a_again).as_symbol_bytes(), Some(&b"a"[..]));
    assert_eq!(ValueRef::new(&owned, c).as_symbol_bytes(), Some(&b"c"[..]));
    let arr = owned.push_array(&[a.id(), b.id(), a_again, c]).unwrap();
    owned.set_root(arr);
    assert!(dump(&owned).ends_with(b";\x00:\x06c"));
}

#[test]
fn set_encoding_name_and_set_encoding_replace_custom_encodings() {
    use marshal_rs::ENCODING_UTF_8;

    let mut arena = Arena::builder();
    let s = arena.push_str_with_encoding_name(b"x".to_vec(), b"Bogus");
    assert!(arena.set_encoding_name(s, b"Other"));
    assert_eq!(arena.custom_encoding_of(s), Some(&b"Other"[..]));
    assert!(arena.set_encoding(s, ENCODING_UTF_8));
    assert_eq!(arena.custom_encoding_of(s), None);
}

#[test]
fn set_compare_by_identity_marks_subclassed_hash_and_rejects_invalid_id() {
    let mut arena = Arena::builder();
    assert!(!arena.set_compare_by_identity(999));
    let h = arena.push_hash(&[], None).unwrap();
    assert!(arena.set_user_class(h, b"MyHash".to_vec()));
    assert!(arena.set_compare_by_identity(h));
    assert!(ValueRef::new(&arena, h).compare_by_identity());
}

#[test]
fn ruby_3_3_class_with_encoding_rejects_second_extra_ivar() {
    use marshal_rs::RubyVersion;

    let mut a33 = Arena::builder_for(RubyVersion::V3_3);
    let cls = a33.push_class(b"C".to_vec()).unwrap();
    let t = a33.push_bool(true);
    let one = a33.push_fixnum(1);
    assert!(a33.push_extra_ivar(cls, b"E", t));
    assert!(!a33.push_extra_ivar(cls, b"@foo", one));
}

#[test]
fn value_len_is_zero_for_fixnums_and_bytes() {
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    assert_eq!(ValueRef::new(&arena, one).len(), 0);
    let bytes = arena.push_bytes(b"abc".to_vec());
    assert_eq!(ValueRef::new(&arena, bytes).len(), 0);
}
