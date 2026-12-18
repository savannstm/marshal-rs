#![cfg(feature = "alloc")]

#[cfg(feature = "serde")]
use marshal_rs::Arena;
use marshal_rs::{ValueRef, dump, load};

const HEADER: [u8; 2] = [4, 8];

/// `[[[...[nil]...]]]`, `depth` arrays deep. Two bytes a level: a 200 KB file is 100k levels.
fn nested_arrays(depth: usize) -> Vec<u8> {
    let mut bytes = HEADER.to_vec();
    for _ in 0..depth {
        bytes.extend_from_slice(b"[\x06");
    }
    bytes.push(b'0');
    bytes
}

/// An array whose only element is itself - valid Marshal, it's what `a = []; a << a` dumps to.
fn cyclic_array() -> Vec<u8> {
    let mut bytes = HEADER.to_vec();
    bytes.extend_from_slice(b"[\x06@\x00");
    bytes
}

/// `levels` arrays, each holding the next one twice (the second time as a link). Tiny on the wire,
/// `2^levels` values when walked as a tree.
#[cfg(feature = "serde")]
fn doubling_arrays(levels: u8) -> Vec<u8> {
    fn encode(level: u8, levels: u8, out: &mut Vec<u8>) {
        if level == levels {
            out.push(b'0');
            return;
        }
        out.extend_from_slice(b"[\x07");
        encode(level + 1, levels, out);
        if level + 1 == levels {
            // The child is a nil, which isn't an object and can't be linked to.
            out.push(b'0');
        } else {
            // Links count objects in the order they started: this array is object `level`, its
            // child `level + 1`. Small indices are stored as `index + 5`.
            out.extend_from_slice(&[b'@', level + 1 + 5]);
        }
    }

    let mut bytes = HEADER.to_vec();
    encode(0, levels, &mut bytes);
    bytes
}

#[cfg_attr(miri, ignore = "too slow under Miri")]
#[test]
fn deep_input_dumps_without_overflowing_the_stack() {
    let bytes = nested_arrays(200_000);
    let arena = load(&bytes).expect("a deep stream loads");
    assert_eq!(dump(&arena), bytes);
}

#[test]
fn cyclic_input_dumps_back_to_itself() {
    let bytes = cyclic_array();
    let arena = load(&bytes).unwrap();
    assert_eq!(dump(&arena), bytes);
}

#[cfg(feature = "serde")]
#[cfg_attr(miri, ignore = "too slow under Miri")]
#[test]
fn deep_input_does_not_serialize_into_a_stack_overflow() {
    let bytes = nested_arrays(200_000);
    let arena = load(&bytes).unwrap();
    let error = serde_json::to_string(&arena).unwrap_err();
    assert!(error.to_string().contains("nested too deeply"), "{error}");
}

#[cfg(feature = "serde")]
#[test]
fn cyclic_input_does_not_serialize_forever() {
    let bytes = cyclic_array();
    let arena = load(&bytes).unwrap();
    let error = serde_json::to_string(&arena).unwrap_err();
    assert!(error.to_string().contains("refers back to itself"), "{error}");
}

#[cfg(feature = "serde")]
#[test]
fn shared_values_do_not_serialize_into_an_exponential_tree() {
    let bytes = doubling_arrays(60);
    let arena = load(&bytes).unwrap();
    let error = serde_json::to_string(&arena).unwrap_err();
    assert!(error.to_string().contains("too many values"), "{error}");
}

/// `[long, @1, @1, ...]`: one string of `len` bytes, listed `count` times.
#[cfg(feature = "serde")]
fn linked_string(len: u16, count: u16) -> Vec<u8> {
    let mut bytes = HEADER.to_vec();
    bytes.extend_from_slice(b"[\x02");
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(b"\"\x02");
    bytes.extend_from_slice(&len.to_le_bytes());
    bytes.extend(std::iter::repeat_n(b'x', len.into()));
    for _ in 1..count {
        bytes.extend_from_slice(b"@\x06");
    }
    bytes
}

#[cfg(feature = "serde")]
#[cfg_attr(miri, ignore = "too slow under Miri")]
#[test]
fn a_shared_long_value_does_not_serialize_into_a_huge_document() {
    let bytes = linked_string(60_000, 2_000);
    let arena = load(&bytes).unwrap();
    let error = serde_json::to_string(&arena).unwrap_err();
    assert!(error.to_string().contains("too much data"), "{error}");
    // Sharing within the allowance is fine.
    let bytes = linked_string(60_000, 60);
    serde_json::to_string(&load(&bytes).unwrap()).unwrap();
}

#[test]
fn a_custom_encoding_name_is_stored_once() {
    // Two strings, then two symbols, all in the encoding `Bogus`: written once, linked afterwards.
    let bytes = b"\x04\x08[\x09I\"\x00\x06:\x0dencoding\"\x0aBogusI\"\x00\x06;\x00@\x07\
                  I:\x06a\x06;\x00@\x07I:\x06b\x06;\x00@\x07";
    let arena = load(bytes).unwrap();
    let mut built = load(bytes).unwrap().into_owned();
    let again = built.push_symbol_with_encoding_name(b"a".to_vec(), b"Bogus").unwrap();
    for arena in [&arena, &built] {
        let names: Vec<_> = ValueRef::root(arena)
            .array()
            .map(|value| value.encoding_name().unwrap().as_ptr())
            .collect();
        assert_eq!(names, [names[0]; 4]);
    }
    // The builder finds the loaded symbol again instead of making a twin.
    let first = ValueRef::root(&built).at(2).unwrap();
    let again = ValueRef::new(&built, again);
    assert_eq!(
        first.as_symbol_bytes().unwrap().as_ptr(),
        again.as_symbol_bytes().unwrap().as_ptr()
    );
}

#[cfg(feature = "serde")]
#[test]
fn envelope_mistakes_are_errors() {
    for json in [
        r#"{"__type":"array","__value":[],"__calss":"X"}"#,
        r#"{"__type":"array","__value":[],"__class":"X"}"#,
        r#"{"__type":"array","__value":[],"__default":1}"#,
        r#"{"__type":"array","__value":[],"__encoding":"UTF-8"}"#,
        r#"{"__type":"class","__value":"X","__flags":["old_module"]}"#,
    ] {
        assert!(serde_json::from_str::<Arena<'_>>(json).is_err(), "{json}");
    }
}

#[cfg(feature = "serde")]
#[test]
fn ordinary_nesting_still_serializes() {
    let bytes = nested_arrays(20);
    let arena = load(&bytes).unwrap();
    let json = serde_json::to_string(&arena).unwrap();
    let back: Arena<'static> = serde_json::from_str(&json).unwrap();
    assert_eq!(dump(&back), nested_arrays(20));
}

#[test]
fn comparing_a_cyclic_array_with_itself_terminates() {
    // `{ a => nil }` where `a` holds a link to itself (object 0 is the hash, object 1 the array).
    let mut bytes = HEADER.to_vec();
    bytes.extend_from_slice(b"{\x06[\x06@\x060");
    let arena = load(&bytes).unwrap();
    let hash = ValueRef::root(&arena);
    let key = hash.entries().next().unwrap().0;
    // `lookup` compares keys structurally: a key finds itself.
    assert!(hash.lookup(key).is_some_and(|value| value.is_nil()));
    // Another copy of the cycle has to terminate too; the answer is not part of the contract.
    let other = load(&bytes).unwrap();
    let _ = hash.lookup(ValueRef::root(&other).entries().next().unwrap().0);
}

/// A bignum of `len` bytes (a whole number of words).
fn bignum_of(len: usize) -> Vec<u8> {
    assert!(len % 2 == 0 && (256..=65535).contains(&(len / 2)));
    let words = (len / 2) as u16;
    let mut bytes = HEADER.to_vec();
    bytes.extend_from_slice(b"l+\x02");
    bytes.extend_from_slice(&words.to_le_bytes());
    bytes.extend(std::iter::repeat_n(0xFF, len));
    bytes
}

/// Converting a bignum to decimal is quadratic: 64 KiB used to take half a minute.
#[cfg(feature = "serde")]
#[test]
fn huge_bignums_do_not_convert_to_decimal() {
    let bytes = bignum_of(64 << 10);
    let arena = load(&bytes).unwrap();

    assert!(ValueRef::root(&arena).as_bigint_decimal().is_none());
    assert!(serde_json::to_string(&arena).is_err());

    // The bytes are still there, and dump back unchanged.
    assert!(ValueRef::root(&arena).as_bignum_bytes().is_some());
    assert_eq!(dump(&arena), bytes);
}

#[test]
fn bignums_within_the_limit_still_convert() {
    use marshal_rs::bignum::{MAX_CONVERTIBLE_BYTES, decimal_to_le_bytes};
    let bytes = bignum_of(MAX_CONVERTIBLE_BYTES);
    let arena = load(&bytes).unwrap();
    let decimal = ValueRef::root(&arena).as_bigint_decimal().unwrap();
    // A byte of 0xFF takes 2.4 decimal digits.
    assert!(decimal.len() > 2 * MAX_CONVERTIBLE_BYTES);
    assert_eq!(decimal_to_le_bytes(&decimal).unwrap().1.len(), MAX_CONVERTIBLE_BYTES);
}

#[cfg(feature = "serde")]
#[test]
fn huge_decimal_strings_are_rejected() {
    let digits = "9".repeat(marshal_rs::bignum::MAX_CONVERTIBLE_DIGITS + 1);
    assert!(marshal_rs::bignum::decimal_to_le_bytes(&digits).is_none());
    let json = format!(r#"{{"__type":"bignum","__value":"{digits}"}}"#);
    assert!(serde_json::from_str::<Arena<'static>>(&json).is_err());
}

#[test]
fn nested_length_claims_cannot_reserve_more_than_the_input() {
    // Each level claims 50,000 elements, which fits the bytes left on its own, but together they
    // claim far more than the file holds.
    let mut bytes = HEADER.to_vec();
    for _ in 0..1000 {
        bytes.extend_from_slice(b"[\x02\x50\xC3");
    }
    bytes.extend(core::iter::repeat_n(b'0', 100_000));
    // The claims are refused up front. Without the budget the stream still fails, but only at the end of the input,
    // after every level has reserved its elements.
    assert!(matches!(load(&bytes), Err(marshal_rs::ReadError::LengthOverflow)));
}

// What follows is hand-written on purpose: no Ruby writes these. Everything Ruby does write is in
// `ruby_fixtures.rs`.

#[test]
fn a_wrong_version_is_rejected() {
    assert!(matches!(load(b"\x04\x090"), Err(marshal_rs::ReadError::InvalidHeader)));
}

#[test]
fn a_declared_length_past_the_end_is_an_error() {
    // Declared length 0x10, only 4 bytes actually present.
    assert!(matches!(
        load(b"\x04\x08\"\x10\xf0(\x8c("),
        Err(marshal_rs::ReadError::LengthOverflow)
    ));
}

#[test]
fn bytes_after_the_value_are_an_error_for_load() {
    assert!(matches!(
        load(b"\x04\x080x"),
        Err(marshal_rs::ReadError::TrailingData { offset: 3 })
    ));
    assert!(load(b"\x04\x080").is_ok());
}

#[test]
fn markers_on_values_they_cannot_apply_to_are_rejected() {
    for bytes in [
        &b"\x04\x08C:\x08Fooo:\x08Bar\x00"[..],
        &b"\x04\x08e:\x06Ai\x06"[..],
        &b"\x04\x08e:\x06A0"[..],
    ] {
        assert!(
            matches!(load(bytes), Err(marshal_rs::ReadError::Unsupported(_))),
            "{bytes:?}"
        );
    }
}

#[test]
fn wrappers_that_lead_back_to_each_other_load_and_dump_without_hanging() {
    for bytes in [
        &b"\x04\x08U:\x08Foo@\x00"[..],
        // U:Foo wrapping U:Bar, which wraps a link back to U:Foo.
        b"\x04\x08U:\x08FooU:\x08Bar@\x00",
        // [U:Foo nil, U:Bar @1]: a wrapper whose body is an earlier wrapper.
        b"\x04\x08[\x07U:\x08Foo0U:\x08Bar@\x06",
    ] {
        let arena = load(bytes).unwrap();
        let _ = ValueRef::root(&arena).kind();
        assert_eq!(dump(&arena), bytes);
    }
}

/// Found by fuzzing (`fuzz/`): `M` with an empty name loaded, then could not be serialized back. Ruby refuses
/// such a class or module too.
#[test]
fn empty_class_and_module_names_are_an_error() {
    let cases: [&[u8]; 4] = [
        b"\x04\x08M\x00",
        b"\x04\x08c\x00",
        b"\x04\x08m\x00",
        b"\x04\x08o:\x00\x00",
    ];
    for bytes in cases {
        assert!(
            matches!(load(bytes), Err(marshal_rs::ReadError::EmptyName { .. })),
            "{bytes:?}"
        );
    }
    // An empty symbol is a valid name everywhere else.
    assert!(load(b"\x04\x08:\x00").is_ok());
}

/// Found by fuzzing (`fuzz/`): a bignum with high zero bytes loaded, then its JSON form dumped a different length.
/// Ruby never writes the padding, so it is dropped on load.
#[test]
fn padded_bignums_dump_without_their_padding() {
    let padded = dump(&load(b"\x04\x08l-\x08\xf9\x49\x4a\x01\x00\x00").unwrap());
    assert_eq!(padded, b"\x04\x08l-\x07\xf9\x49\x4a\x01");
    // Zero is never negative, and its magnitude is empty.
    assert_eq!(dump(&load(b"\x04\x08l-\x00").unwrap()), b"\x04\x08l+\x00");
    assert_eq!(dump(&load(b"\x04\x08l+\x02\x00\x00").unwrap()), b"\x04\x08l+\x00");
}

/// Ruby 1.8.7 and 1.9.3 read any sign byte other than `+` as negative, so that is the rule here. Ruby 4 rejects
/// such a byte and 2.7.8 reads it as positive; a damaged sign is not an error on this side.
#[test]
fn any_sign_byte_but_plus_is_negative() {
    for sign in [b'-', b'?', 0] {
        let bytes = [4, 8, b'l', sign, 0x06, 0x01, 0x00];
        assert_eq!(dump(&load(&bytes).unwrap()), b"\x04\x08l-\x06\x01\x00");
    }
}

#[test]
fn an_ivar_on_a_value_that_cannot_carry_one_is_read_and_dropped() {
    // `I` around nil, true and a fixnum, each with one ivar (`a => 0`): those nodes are shared, so they keep none.
    for (bytes, plain) in [
        (&b"\x04\x08I0\x06:\x06a0"[..], &b"\x04\x080"[..]),
        (&b"\x04\x08IT\x06:\x06a0"[..], &b"\x04\x08T"[..]),
        (&b"\x04\x08Ii\x06\x06:\x06a0"[..], &b"\x04\x08i\x06"[..]),
    ] {
        let arena = load(bytes).unwrap();

        assert_eq!(ValueRef::root(&arena).extra_ivars().count(), 0, "{bytes:?}");
        assert_eq!(dump(&arena), plain, "{bytes:?}");
    }
}

#[test]
fn a_subclass_marker_on_a_value_that_already_has_a_class_or_a_wrapper_is_rejected() {
    for bytes in [
        &b"\x04\x08C:\x06AC:\x06B[\x00"[..], // two subclass markers on one array
        &b"\x04\x08C:\x06Au:\x06B\x06x"[..], // on a `_dump` value
        &b"\x04\x08C:\x06AU:\x06B0"[..],     // on a `marshal_dump` wrapper
        &b"\x04\x08C:\x06Ad:\x06B0"[..],     // on a `_dump_data` wrapper
        &b"\x04\x08C:\x06Ai\x06"[..],        // on a fixnum
    ] {
        assert!(
            matches!(load(bytes), Err(marshal_rs::ReadError::Unsupported(_))),
            "{bytes:?}"
        );
    }
}

#[test]
fn an_encoding_given_twice_to_one_string_is_read_once() {
    // `"a"` with `E => true` and then `E => false`: Ruby takes the last tag (`US-ASCII`) and keeps no ivar.
    let arena = load(b"\x04\x08I\"\x06a\x07:\x06ET:\x06EF").unwrap();
    let root = ValueRef::root(&arena);

    assert_eq!(root.encoding_id(), Some(marshal_rs::ENCODING_US_ASCII));
    assert_eq!(root.extra_ivars().count(), 0);
}

#[cfg(feature = "serde")]
#[cfg_attr(miri, ignore = "too slow under Miri")]
#[test]
fn a_symbol_repeated_many_times_serializes() {
    // `[:a] * 100_000`: every element is the same node.
    let mut bytes = HEADER.to_vec();
    bytes.extend_from_slice(b"[\x03\xa0\x86\x01:\x06a");
    for _ in 1..100_000 {
        bytes.extend_from_slice(b";\x00");
    }
    let arena = load(&bytes).unwrap();
    let json = serde_json::to_string(&arena).unwrap();
    let back: Arena<'static> = serde_json::from_str(&json).unwrap();
    assert_eq!(dump(&back), bytes);
}

/// Appends a packed int.
fn push_int(value: usize, out: &mut Vec<u8>) {
    let mut buf = [0; 5];
    out.extend_from_slice(marshal_rs::wire::encode_int(value.try_into().unwrap(), &mut buf));
}

/// Quadratic or worse bookkeeping makes these take minutes.
#[cfg_attr(miri, ignore = "too slow under Miri")]
#[test]
fn many_symbols_and_strings_with_their_own_encoding_names_load_quickly() {
    const COUNT: usize = 20_000;

    // `a`, tagged with a different unknown encoding every time.
    let mut symbols = HEADER.to_vec();
    symbols.push(b'[');
    push_int(COUNT, &mut symbols);
    for index in 0..COUNT {
        symbols.extend_from_slice(if index == 0 {
            b"I:\x06a\x06:\x0dencoding\""
        } else {
            b"I:\x06a\x06;\x06\""
        });
        let name = format!("x{index}");
        push_int(name.len(), &mut symbols);
        symbols.extend_from_slice(name.as_bytes());
    }
    let arena = load(&symbols).unwrap();
    assert_eq!(dump(&arena), symbols);

    // Empty strings, each in its own unknown encoding.
    let mut strings = HEADER.to_vec();
    strings.push(b'[');
    push_int(COUNT * 5, &mut strings);
    for index in 0..COUNT * 5 {
        strings.extend_from_slice(b"I\"\x00\x06");
        strings.extend_from_slice(if index == 0 { b":\x0dencoding\"" } else { b";\x00\"" });
        let name = format!("y{index}");
        push_int(name.len(), &mut strings);
        strings.extend_from_slice(name.as_bytes());
    }
    let arena = load(&strings).unwrap();
    assert_eq!(dump(&arena), strings);
}

#[test]
fn a_fixnum_outside_rubys_range_is_loaded_as_a_bignum() {
    // `i` 2^30, which Ruby itself writes as `l`.
    let arena = load(b"\x04\x08i\x04\x00\x00\x00\x40").unwrap();
    assert_eq!(ValueRef::root(&arena).as_i64(), Some(1 << 30));
    assert_eq!(dump(&arena), b"\x04\x08l+\x07\x00\x00\x00\x40");
}

#[test]
fn an_explicit_binary_encoding_stays_binary() {
    let arena = load(b"\x04\x08I\"\x06a\x06:\x0dencoding\"\x0fASCII-8BIT").unwrap();
    assert_eq!(ValueRef::root(&arena).kind(), marshal_rs::Kind::Bytes);
    assert_eq!(dump(&arena), b"\x04\x08\"\x06a");
}

#[test]
fn triple_user_class_on_identity_hash_is_unsupported() {
    let Err(err) = load(b"\x04\x08C:\x06AC:\x06BC:\x09Hash{\x00") else {
        panic!("expected Unsupported error");
    };
    assert!(matches!(err, marshal_rs::ReadError::Unsupported(_)), "{err:?}");
}

#[test]
fn encoding_ivar_value_that_itself_has_an_ivar_tags_the_target() {
    let tagged_enc = load(b"\x04\x08I\"\x06a\x06:\x0dencodingI\"\x0aUTF-8\x06:\x06ET").unwrap();
    assert_eq!(
        ValueRef::root(&tagged_enc).encoding_id(),
        Some(marshal_rs::ENCODING_UTF_8)
    );
}

#[test]
fn custom_encoded_string_retagged_to_ascii_8bit_becomes_bytes() {
    let retagged = load(b"\x04\x08I\"\x06a\x07:\x0dencoding\"\x0aBogus;\x00\"\x0fASCII-8BIT").unwrap();
    assert_eq!(ValueRef::root(&retagged).kind(), marshal_rs::Kind::Bytes);
    assert_eq!(retagged.custom_encoding_of(retagged.root()), None);
}

#[test]
fn wrapped_utf8_symbol_keeps_encoding_and_round_trips() {
    let wrapped_sym = load(b"\x04\x08I:\x06a\x06:\x06ET").unwrap();
    assert_eq!(
        ValueRef::root(&wrapped_sym).encoding_id(),
        Some(marshal_rs::ENCODING_UTF_8)
    );
    assert_eq!(dump(&wrapped_sym), b"\x04\x08I:\x06a\x06:\x06ET");
}

/// A cycle of `marshal_dump` wrappers amid many other wrappers must cost the cycle's length to read, not the arena's.
#[cfg_attr(miri, ignore = "too slow under Miri")]
#[test]
fn wrapper_cycle_is_cheap_to_read_among_many_wrappers() {
    const WRAPPERS: usize = 100_000;
    const LINKS: usize = 100_000;
    // The array is object 0, `U:A` is 1 and `U:B` is 2; B's body links back to A.
    let mut bytes = vec![4, 8, b'[', 3];
    bytes.extend(&u32::try_from(1 + WRAPPERS + LINKS).unwrap().to_le_bytes()[..3]);
    bytes.extend(b"U:\x06AU:\x06B@\x06");
    for _ in 0..WRAPPERS {
        bytes.extend(b"U:\x06C0");
    }
    for _ in 0..LINKS {
        bytes.extend(b"@\x06");
    }
    let arena = load(&bytes).unwrap();
    let start = std::time::Instant::now();
    let kinds = ValueRef::root(&arena)
        .array()
        .fold(0, |count, value| count + usize::from(value.kind() as u8 != u8::MAX));
    assert_eq!(kinds, 1 + WRAPPERS + LINKS);
    assert!(
        start.elapsed().as_secs() < 2,
        "reading a wrapper cycle took {:?}",
        start.elapsed()
    );
}

/// Ruby 4.0 loads this: a class reference under two `I` wrappers whose one instance variable, `encoding`, holds a string
/// with an instance variable of its own. The loader once counted that inner one against the class.
#[test]
fn a_class_ivar_value_with_its_own_ivar_is_not_counted_against_the_class() {
    use marshal_rs::{RubyVersion, load_as};

    let mut bytes = HEADER.to_vec();
    bytes.extend_from_slice(b"IIc\x08Foo\x06:\x0dencodingI\"\x0aUTF-8\x06:\x07@b0\x00");
    for version in [RubyVersion::V3_3, RubyVersion::V4_0] {
        assert!(load_as(&bytes, version).is_ok(), "{version:?}");
    }
}
