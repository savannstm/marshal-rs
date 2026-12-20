#![cfg(feature = "alloc")]

use marshal_rs::{Arena, RubyVersion, ValueRef, dump, load, value::MAX_EQ_DEPTH};

#[test]
fn containers_reject_ids_outside_the_arena() {
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    assert!(arena.push_array(&[one, 99]).is_none());
    assert!(arena.push_hash(&[(one, 99)], None).is_none());
    assert!(arena.push_hash(&[(one, one)], Some(99)).is_none());
    assert!(arena.push_object(b"Foo".to_vec(), &[(b"@a".to_vec(), 99)]).is_none());
    assert!(arena.push_struct(b"Foo".to_vec(), &[(b"a".to_vec(), 99)]).is_none());
    assert!(!arena.set_root(99));
    assert!(arena.set_root(one));
}

#[test]
fn slot_setters_stay_inside_their_container() {
    // [[1], [2]]: index 1 of the first array would land on the second array's slot if unchecked.
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    let two = arena.push_fixnum(2);
    let first = arena.push_array(&[one]).unwrap();
    let second = arena.push_array(&[two]).unwrap();
    let outer = arena.push_array(&[first, second]).unwrap();
    arena.set_root(outer);
    let before = dump(&arena);

    assert!(arena.set_array_value(first, 1, one).is_none());
    assert!(arena.set_array_value(one, 0, one).is_none());
    assert!(arena.set_array_value(999, 0, one).is_none());
    assert!(arena.set_hash_key(first, 0, one).is_none());
    assert!(arena.set_hash_value(first, 0, one).is_none());
    assert_eq!(dump(&arena), before);

    assert_eq!(arena.set_array_value(first, 0, two), Some(one));
}

#[test]
fn content_setters_check_the_kind() {
    let mut arena = Arena::builder();
    let number = arena.push_fixnum(7);
    let text = arena.push_string("hi".into());
    assert!(arena.set_string_text(number, "x".into()).is_none());
    assert!(arena.set_bytes_content(text, b"x".to_vec()).is_none());
    assert!(arena.set_fixnum_value(text, 1).is_none());
    assert!(arena.take_bytes_content(number).is_none());

    assert_eq!(arena.set_fixnum_value(number, 8), Some(7));
    assert!(arena.set_string_text(text, "yo".into()).is_some());
    assert_eq!(ValueRef::new(&arena, text).as_str(), Some("yo"));
    assert_eq!(arena.take_bytes_content(text), Some(b"yo".to_vec()));
}

#[test]
fn loaded_arena_can_be_edited_and_dumped() {
    let bytes = b"\x04\x08[\x07i\x06i\x07";
    let mut arena = load(bytes).unwrap().into_owned();
    let root = arena.root();
    let nine = arena.push_fixnum(9);
    arena.set_array_value(root, 1, nine).unwrap();
    assert_eq!(dump(&arena), b"\x04\x08[\x07i\x06i\x0e");
}

#[test]
fn symbols_pushed_after_into_owned_reuse_the_loaded_ones() {
    let mut arena = load(b"\x04\x08[\x06:\x06a").unwrap().into_owned();
    let old = ValueRef::root(&arena).at(0).unwrap().id();
    let new = arena.push_symbol(b"a".to_vec());
    let both = arena.push_array(&[old, new]).unwrap();
    arena.set_root(both);
    assert_eq!(dump(&arena), b"\x04\x08[\x07:\x06a;\x00");
}

#[test]
fn builder_refuses_values_ruby_would_not_read_back() {
    let mut arena = Arena::builder();
    // The first id past the encoding table.
    let unknown = marshal_rs::encoding::ENCODING_NAMES.len() as u8;
    assert!(arena.push_str_with_encoding(b"x".to_vec(), unknown).is_none());
    assert!(
        arena
            .push_str_with_encoding(b"x".to_vec(), marshal_rs::ENCODING_CUSTOM)
            .is_none()
    );
    assert!(
        arena
            .push_str_with_encoding(b"x".to_vec(), marshal_rs::ENCODING_UTF_8)
            .is_some()
    );
    assert!(arena.push_class(Vec::new()).is_none());
    assert!(arena.push_module(Vec::new(), false).is_none());
    assert!(arena.push_object(Vec::new(), &[]).is_none());
    assert!(arena.push_struct(Vec::new(), &[]).is_none());
}

#[test]
fn typed_setters_keep_dump_consistent() {
    let mut arena = Arena::builder();
    let object = arena.push_object(b"Foo".to_vec(), &[]).unwrap();
    let array = arena.push_array(&[]).unwrap();
    let text = arena.push_bytes(b"data".to_vec());
    let nil = arena.push_nil();
    let one = arena.push_fixnum(1);

    // Only the five built-in types take a subclass; only bytes and strings are a `_dump`.
    assert!(!arena.set_user_class(object, b"Bar".to_vec()));
    assert!(!arena.set_user_class(array, Vec::new()));
    assert!(!arena.set_user_class(999, b"Bar".to_vec()));
    assert!(arena.set_user_class(array, b"Bar".to_vec()));
    assert!(!arena.set_user_defined(array, b"Baz".to_vec()));
    assert!(arena.set_user_defined(text, b"Table".to_vec()));
    assert!(!arena.set_user_class(text, b"Bar".to_vec()));

    // Immediates cannot be extended or carry instance variables.
    assert!(!arena.push_extension(one, b"M".to_vec()));
    assert!(!arena.push_extension(nil, b"M".to_vec()));
    assert!(!arena.push_extra_ivar(one, b"@a", nil));
    assert!(!arena.push_extra_ivar(object, b"@a", 999));
    assert!(!arena.push_extra_ivar(object, b"", nil));
    assert!(arena.push_extension(object, b"M".to_vec()));
    assert!(arena.push_extension(object, b"N".to_vec()));
    assert!(arena.push_extra_ivar(object, b"@a", one));

    let all = arena.push_array(&[object, array, text]).unwrap();
    arena.set_root(all);
    assert_eq!(
        dump(&arena),
        b"\x04\x08[\x08e:\x06Me:\x06No:\x08Foo\x06:\x07@ai\x06C:\x08Bar[\x00u:\x0aTable\x09data"
    );
}

#[test]
fn builder_wrappers_round_trip_through_load() {
    let mut arena = Arena::builder();
    let inner = arena.push_object(b"Bar".to_vec(), &[]).unwrap();
    let wrapper = arena.push_user_marshal(b"Foo".to_vec(), inner).unwrap();
    assert!(arena.push_data(Vec::new(), inner).is_none());
    assert!(arena.push_data(b"Foo".to_vec(), 999).is_none());
    arena.set_root(wrapper);
    let bytes = dump(&arena);
    assert_eq!(bytes, b"\x04\x08U:\x08Fooo:\x08Bar\x00");
    let back = load(&bytes).unwrap();
    assert_eq!(dump(&back), bytes);
}

#[test]
fn edits_through_a_wrapper_reach_its_body() {
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    let two = arena.push_fixnum(2);
    let body = arena.push_array(&[one]).unwrap();
    let wrapper = arena.push_data(b"Foo".to_vec(), body).unwrap();
    arena.set_root(wrapper);
    assert_eq!(arena.set_array_value(wrapper, 0, two), Some(one));
    assert_eq!(dump(&arena), b"\x04\x08d:\x08Foo[\x06i\x07");
}

#[test]
fn a_builder_arena_dumps_nil_until_a_root_is_set() {
    let mut arena = Arena::builder();
    assert_eq!(dump(&arena), b"\x04\x080");
    let _ignored = arena.push_fixnum(7);
    assert_eq!(dump(&arena), b"\x04\x080");
}

#[test]
fn numbers_compare_by_value_however_they_are_stored() {
    let mut arena = Arena::builder();
    let key = arena.push_fixnum(1);
    let value = arena.push_symbol(b"one".to_vec());
    let hash = arena.push_hash(&[(key, value)], None).unwrap();
    arena.set_root(hash);

    let mut other = Arena::builder();
    // 1 as a bignum with padding zeros, and a bignum no `i64` holds.
    let padded = other.push_bignum(false, vec![1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let huge = other.push_bignum(false, vec![0xff; 9]);
    let huge_padded = other.push_bignum(false, vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0]);
    assert_eq!(ValueRef::new(&other, padded).as_i64(), Some(1));
    assert_eq!(ValueRef::new(&other, huge).as_i64(), None);

    let root = ValueRef::root(&arena);
    assert!(root.lookup(ValueRef::new(&other, padded)).is_some());
    assert!(root.lookup(ValueRef::new(&other, huge)).is_none());

    let mut third = Arena::builder();
    let key = third.push_bignum(false, vec![0xff; 9]);
    let value = third.push_nil();
    let big_hash = third.push_hash(&[(key, value)], None).unwrap();
    third.set_root(big_hash);
    let big_root = ValueRef::root(&third);
    assert!(big_root.lookup(ValueRef::new(&other, huge)).is_some());
    assert!(big_root.lookup(ValueRef::new(&other, huge_padded)).is_some());
}

#[test]
fn as_str_requires_a_text_encoding() {
    let mut arena = Arena::builder();
    let utf8 = arena.push_string("é".into());
    let sjis = arena.push_str_with_encoding_name(b"abc".to_vec(), b"Shift_JIS");
    assert_eq!(ValueRef::new(&arena, utf8).as_str(), Some("é"));
    assert_eq!(ValueRef::new(&arena, sjis).as_str(), None);
    assert_eq!(ValueRef::new(&arena, sjis).as_bytes(), Some(&b"abc"[..]));
}

#[test]
fn float_text_reads_as_ruby_reads_it() {
    let mut arena = Arena::builder();
    let texts: [&[u8]; 3] = [b"1.5", b"abc\xffnot a number at all", b"nan"];
    let ids: Vec<u32> = texts.iter().map(|text| arena.push_float(text.to_vec())).collect();
    let array = arena.push_array(&ids).unwrap();
    arena.set_root(array);
    let dumped = dump(&arena);
    let back = load(&dumped).unwrap();
    let root = ValueRef::root(&back);
    assert_eq!(root.at(0).unwrap().as_f64(), Some(1.5));
    // Text that is no number reads as zero, as Ruby loads it.
    assert_eq!(root.at(1).unwrap().as_f64(), Some(0.0));
    assert!(root.at(2).unwrap().as_f64().is_some_and(f64::is_nan));
}

#[test]
fn member_names_match_with_or_without_the_at() {
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    let object = arena.push_object(b"Foo".to_vec(), &[(b"@a".to_vec(), one)]).unwrap();
    let strukt = arena.push_struct(b"Bar".to_vec(), &[(b"a".to_vec(), one)]).unwrap();
    for (target, names) in [(object, [&b"@a"[..], b"a"]), (strukt, [&b"a"[..], b"a"])] {
        for name in names {
            let two = arena.push_fixnum(2);
            assert!(arena.set_member_value(target, name, two).is_some(), "{target} {name:?}");
            assert!(arena.set_member_fixnum(target, name, 3).is_some(), "{target} {name:?}");
        }
        assert!(arena.set_member_fixnum(target, b"@b", 3).is_none());
        assert!(arena.set_member_fixnum(target, b"b", 3).is_none());
    }
}

#[test]
fn an_extra_ivar_on_an_object_is_one_more_member() {
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    let object = arena.push_object(b"Foo".to_vec(), &[(b"@a".to_vec(), one)]).unwrap();
    let two = arena.push_fixnum(2);
    assert!(arena.push_extra_ivar(object, b"@b", two));
    arena.set_root(object);
    // `o:\bFoo` with two ivars, no `I` wrapper (which only strings, arrays and the like get).
    assert_eq!(dump(&arena), b"\x04\x08o:\x08Foo\x07:\x07@ai\x06:\x07@bi\x07");
    let dumped = dump(&arena);
    let back = load(&dumped).unwrap();
    assert_eq!(ValueRef::root(&back).get("b").and_then(|v| v.as_i64()), Some(2));
}

#[test]
fn class_and_module_paths_that_are_not_ascii_are_tagged_utf8_like_rubys() {
    let mut arena = Arena::builder();
    let class = arena.push_class("Café".as_bytes().to_vec()).unwrap();
    let module = arena.push_module("Módulo".as_bytes().to_vec(), false).unwrap();
    let plain = arena.push_class(b"String".to_vec()).unwrap();
    let binary = arena.push_class(b"Caf\xe9".to_vec()).unwrap();
    let array = arena.push_array(&[class, module, plain, binary]).unwrap();
    arena.set_root(array);
    assert_eq!(
        dump(&arena),
        b"\x04\x08[\x09Ic\x0aCaf\xc3\xa9\x06:\x06ETIm\x0cM\xc3\xb3dulo\x06;\x00Tc\x0bStringc\x09Caf\xe9".as_slice()
    );
    // What a stream says wins over the default: an `E` that is given replaces the one the builder put.
    let dumped = dump(&arena);
    let again = load(&dumped).unwrap();
    assert_eq!(dump(&again), dumped);
}

/// Ruby numbers a `_dump` value after its instance variables, so a link past it means the value and not one of them.
#[test]
fn a_dump_value_is_numbered_after_its_instance_variables() {
    // [ Test("ab", z: "x"), @2, @1 ]: object 1 is "x", object 2 the Test value.
    let bytes = b"\x04\x08[\x08Iu:\x09Test\x07ab\x06:\x06z\"\x06x@\x07@\x06";
    let arena = load(bytes).unwrap();
    let root = ValueRef::root(&arena);
    let (first, linked, ivar) = (root.at(0).unwrap(), root.at(1).unwrap(), root.at(2).unwrap());
    assert_eq!(first.id(), linked.id());
    assert!(linked.is_user_defined());
    assert_eq!(linked.class_name(), Some(&b"Test"[..]));
    assert_eq!(ivar.as_bytes(), Some(&b"x"[..]));
    assert_eq!(dump(&arena), bytes);

    // And the other way: a value built with the API is numbered where Ruby numbers it.
    let mut built = Arena::builder();
    let data = built.push_bytes(b"ab".to_vec());
    assert!(built.set_user_defined(data, b"Test".to_vec()));
    let value = built.push_bytes(b"x".to_vec());
    assert!(built.push_extra_ivar(data, b"z", value));
    let array = built.push_array(&[data, data, value]).unwrap();
    built.set_root(array);
    assert_eq!(dump(&built), bytes);
}

/// A subclass or `extend` marker may name its class with an encoding of its own; the name is an object and is
/// numbered before the value the marker is on.
#[test]
fn markers_with_a_tagged_name_number_the_name_first() {
    // [ e(Extra tagged Shift_JIS) o:Plain, @1, @2 ]: object 1 is the name "Shift_JIS", object 2 the Plain.
    let bytes = b"\x04\x08[\x08eI:\x0aExtra\x06:\x0dencoding\"\x0eShift_JISo:\x0aPlain\x00@\x06@\x07";
    let arena = load(bytes).unwrap();
    let root = ValueRef::root(&arena);
    assert_eq!(root.at(1).unwrap().as_bytes(), Some(&b"Shift_JIS"[..]));
    assert_eq!(root.at(2).unwrap().id(), root.at(0).unwrap().id());
    assert_eq!(root.at(0).unwrap().extensions().collect::<Vec<_>>(), [&b"Extra"[..]]);
    assert_eq!(dump(&arena), bytes);
}

/// Found by fuzzing (`fuzz/`): taking the magnitude of a negative bignum left a negative zero, which dumped as `l-`
/// and reloaded as `l+`, so the dump changed on reload.
#[test]
fn taking_a_negative_bignums_magnitude_leaves_zero_positive() {
    let mut arena = Arena::builder();
    let id = arena.push_bignum(true, vec![1, 2]);
    assert_eq!(arena.take_bignum_magnitude(id), Some(vec![1, 2]));
    let _ = arena.set_root(id);

    let dumped = dump(&arena);
    assert_eq!(dumped, b"\x04\x08l+\x00");
    assert_eq!(dump(&load(&dumped).unwrap()), dumped);
}

/// Found by fuzzing (`fuzz/`): taking a class path left an empty name, which neither this crate nor Ruby loads. The
/// class becomes `nil`, and its `E` ivar (a non-ASCII name carries one) goes with it. A module does the same.
#[test]
fn taking_a_class_or_module_path_leaves_nil() {
    type Push = fn(&mut Arena<'static>, Vec<u8>) -> Option<u32>;
    type Take = fn(&mut Arena<'static>, u32) -> Option<Vec<u8>>;
    let cases: [(&str, Push, Take, &[u8]); 2] = [
        (
            "class",
            |a, path| a.push_class(path),
            Arena::take_class_path,
            "Ünit".as_bytes(),
        ),
        (
            "module",
            |a, path| a.push_module(path, false),
            Arena::take_module_path,
            b"Mixin",
        ),
    ];
    for (name, push, take, path) in cases {
        let mut arena = Arena::builder();
        let id = push(&mut arena, path.to_vec()).unwrap();
        assert_eq!(take(&mut arena, id), Some(path.to_vec()), "{name}");
        assert!(arena.set_root(id));

        let dumped = dump(&arena);
        assert_eq!(dumped, b"\x04\x080", "{name}");
        assert!(ValueRef::root(&load(&dumped).unwrap()).is_nil(), "{name}");
    }
}

/// The arena's version picks a float's text (17 digits up to 1.9.2), and the mantissa mode picks its tail.
#[test]
fn float_text_and_tails_follow_the_version_and_the_mode() {
    let mut arena = Arena::builder_for(RubyVersion::V1_9_2);
    let hundred = arena.push_f64(100.0);
    let tenth = arena.push_f64(0.1);
    assert!(arena.set_root(hundred));
    assert_eq!(dump(&arena), b"\x04\x08f\x08100");
    assert!(arena.set_root(tenth));
    assert_eq!(dump(&arena), b"\x04\x08f\x1b0.10000000000000001\x00\x99\x9a");
    arena.set_mantissa_bytes(Some(false));
    assert_eq!(dump(&arena), b"\x04\x08f\x180.10000000000000001");

    let mut arena = Arena::builder();
    let tenth = arena.push_f64(0.1);
    assert!(arena.set_root(tenth));
    assert_eq!(dump(&arena), b"\x04\x08f\x080.1");
    // A tail comes with 17 digits, as in 1.9.2; Ruby 4 reads it back to the same double, though it never writes one.
    arena.set_mantissa_bytes(Some(true));
    let dumped = dump(&arena);
    assert_eq!(dumped, b"\x04\x08f\x1b0.10000000000000001\x00\x99\x9a");
    assert_eq!(ValueRef::root(&load(&dumped).unwrap()).as_f64(), Some(0.1));
}

/// Taking a regexp source leaves an empty source, which loads as the regexp `//`.
#[test]
fn taking_a_regexp_source_leaves_an_empty_regexp() {
    let mut arena = Arena::builder();
    let id = arena.push_regexp(b"abc".to_vec(), 1);
    assert_eq!(arena.take_regexp_source(id), Some(b"abc".to_vec()));
    assert!(arena.set_root(id));

    let dumped = dump(&arena);
    let loaded = load(&dumped).unwrap();
    assert_eq!(ValueRef::root(&loaded).as_regexp(), Some((&b""[..], 1)));
}

#[test]
fn as_i64_stops_at_the_edges_of_i64() {
    let as_i64 = |negative: bool, magnitude: &[u8]| {
        let mut arena = Arena::builder();
        let id = arena.push_bignum(negative, magnitude.to_vec());
        ValueRef::new(&arena, id).as_i64()
    };

    let two_63 = 1u64 << 63;
    assert_eq!(as_i64(true, &two_63.to_le_bytes()), Some(i64::MIN));
    assert_eq!(as_i64(true, &(two_63 + 1).to_le_bytes()), None);
    assert_eq!(as_i64(false, &(two_63 - 1).to_le_bytes()), Some(i64::MAX));
    assert_eq!(as_i64(false, &two_63.to_le_bytes()), None);
    // 2^64 needs a ninth byte, and zero bytes above the eighth don't count.
    assert_eq!(as_i64(false, &[0, 0, 0, 0, 0, 0, 0, 0, 1]), None);
    assert_eq!(as_i64(true, &[0, 0, 0, 0, 0, 0, 0, 0, 1]), None);
    assert_eq!(as_i64(true, &[5, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Some(-5));
}

/// Builds one value in a fresh arena, to look it up as a hash key in another.
type Build = fn(&mut Arena<'static>) -> marshal_rs::ValueId;

fn is_found_as_key(stored: Build, probe: Build) -> bool {
    let mut arena = Arena::builder();
    let key = stored(&mut arena);
    let value = arena.push_fixnum(1);
    let hash = arena.push_hash(&[(key, value)], None).unwrap();
    arena.set_root(hash);

    let mut other = Arena::builder();
    let wanted = probe(&mut other);
    ValueRef::root(&arena).lookup(ValueRef::new(&other, wanted)).is_some()
}

#[allow(clippy::tuple_array_conversions)]
fn one_and_symbol(arena: &mut Arena<'static>) -> marshal_rs::ValueId {
    let (one, symbol) = (arena.push_fixnum(1), arena.push_symbol(b"s".to_vec()));
    arena.push_array(&[one, symbol]).unwrap()
}

#[test]
fn hash_keys_match_by_content_within_a_kind() {
    let equal: [(Build, Build); 9] = [
        (|a| a.push_nil(), |a| a.push_nil()),
        (|a| a.push_bool(true), |a| a.push_bool(true)),
        (|a| a.push_bool(false), |a| a.push_bool(false)),
        (|a| a.push_float(b"1.5".to_vec()), |a| a.push_float(b"1.5".to_vec())),
        (|a| a.push_string("é".into()), |a| a.push_string("é".into())),
        (|a| a.push_bytes(vec![1, 0xff]), |a| a.push_bytes(vec![1, 0xff])),
        (|a| a.push_symbol(b"key".to_vec()), |a| a.push_symbol(b"key".to_vec())),
        // The same number is equal as a fixnum and as a bignum.
        (|a| a.push_fixnum(7), |a| a.push_bignum(false, vec![7, 0])),
        (one_and_symbol, one_and_symbol),
    ];
    for (index, (stored, probe)) in equal.into_iter().enumerate() {
        assert!(is_found_as_key(stored, probe), "pair {index} should match");
    }
}

#[test]
fn hash_keys_that_differ_do_not_match() {
    let unequal: [(Build, Build); 10] = [
        (|a| a.push_nil(), |a| a.push_bool(false)),
        (|a| a.push_bool(true), |a| a.push_bool(false)),
        (|a| a.push_float(b"1.5".to_vec()), |a| a.push_float(b"2.5".to_vec())),
        (|a| a.push_string("a".into()), |a| a.push_string("b".into())),
        // Same bytes, but a string is not a binary string, and a symbol is not a string.
        (|a| a.push_string("é".into()), |a| a.push_bytes("é".into())),
        (|a| a.push_symbol(b"a".to_vec()), |a| a.push_string("a".into())),
        (|a| a.push_symbol(b"a".to_vec()), |a| a.push_symbol(b"b".to_vec())),
        (|a| a.push_fixnum(7), |a| a.push_bignum(true, vec![7])),
        (|a| a.push_array(&[]).unwrap(), |a| a.push_hash(&[], None).unwrap()),
        (one_and_symbol, |a| a.push_array(&[]).unwrap()),
    ];
    for (index, (stored, probe)) in unequal.into_iter().enumerate() {
        assert!(!is_found_as_key(stored, probe), "pair {index} should not match");
    }
}

#[test]
fn arrays_nested_past_the_comparison_budget_are_not_equal() {
    fn nested(depth: usize) -> Arena<'static> {
        let mut arena = Arena::builder();
        let mut id = arena.push_array(&[]).unwrap();
        for _ in 0..depth {
            id = arena.push_array(&[id]).unwrap();
        }
        let hash = arena.push_hash(&[(id, id)], None).unwrap();
        arena.set_root(hash);
        arena
    }

    // The same depth within the budget matches; beyond it, even identical content does not.
    for (depth, expected) in [(MAX_EQ_DEPTH - 10, true), (MAX_EQ_DEPTH + 10, false)] {
        let (stored, probe) = (nested(depth), nested(depth));
        let wanted = ValueRef::root(&probe).entries().next().unwrap().0;
        assert_eq!(
            ValueRef::root(&stored).lookup(wanted).is_some(),
            expected,
            "depth {depth}"
        );
    }
}

#[test]
fn a_dump_value_reaching_itself_through_its_ivars_writes_nil_there() {
    let mut arena = Arena::builder();
    let data = arena.push_bytes(b"ab".to_vec());
    assert!(arena.set_user_defined(data, b"Test".to_vec()));
    assert!(arena.push_extra_ivar(data, b"@me", data));
    arena.set_root(data);

    assert_eq!(dump(&arena), b"\x04\x08Iu:\x09Test\x07ab\x06:\x08@me0");
}

#[test]
fn a_class_that_is_given_its_encoding_again_keeps_one_of_them() {
    let mut arena = Arena::builder();
    let class = arena.push_class("Café".as_bytes().to_vec()).unwrap();
    let ascii = arena.push_bool(false);
    let utf8 = arena.push_bool(true);
    let ivars = |arena: &Arena<'_>| {
        ValueRef::new(arena, class)
            .extra_ivars()
            .map(|(name, value)| (name.to_vec(), value.as_bool()))
            .collect::<Vec<_>>()
    };
    assert_eq!(ivars(&arena), [(b"E".to_vec(), Some(true))]);

    assert!(arena.push_extra_ivar(class, b"E", ascii));
    assert_eq!(ivars(&arena), [(b"E".to_vec(), Some(false))]);
    assert!(arena.push_extra_ivar(class, b"E", utf8));
    assert_eq!(ivars(&arena), [(b"E".to_vec(), Some(true))]);

    // Another name is one more ivar, not a replacement.
    assert!(arena.push_extra_ivar(class, b"@x", utf8));
    assert_eq!(ivars(&arena).len(), 2);
}

#[test]
fn hash_slots_refuse_ids_outside_the_arena_and_leave_the_hash_alone() {
    let mut arena = Arena::builder();
    let (key, value, other) = (arena.push_fixnum(1), arena.push_fixnum(2), arena.push_fixnum(3));
    let plain = arena.push_hash(&[(key, value)], None).unwrap();
    let defaulted = arena.push_hash(&[(key, value)], Some(other)).unwrap();
    let both = arena.push_array(&[plain, defaulted]).unwrap();
    arena.set_root(both);
    let before = dump(&arena);

    assert_eq!(arena.set_hash_key(plain, 0, 999), None);
    assert_eq!(arena.set_hash_value(plain, 0, 999), None);
    assert_eq!(
        arena.set_hash_default(plain, other),
        None,
        "a hash without a default gets none added"
    );
    assert_eq!(arena.set_hash_default(defaulted, 999), None);
    assert_eq!(arena.set_hash_default(key, other), None, "not a hash");
    assert_eq!(dump(&arena), before);

    assert_eq!(arena.set_hash_default(defaulted, key), Some(other));
}

#[test]
fn a_regexp_can_be_retagged_without_losing_its_options() {
    let mut arena = Arena::builder();
    let regexp = arena.push_regexp(b"a".to_vec(), 1);
    arena.set_root(regexp);

    assert!(arena.set_encoding(regexp, marshal_rs::ENCODING_UTF_8));
    assert_eq!(dump(&arena), b"\x04\x08I/\x06a\x01\x06:\x06ET");

    // A name outside the table is kept as it is, and a known one replaces it.
    assert!(arena.set_encoding_name(regexp, b"Bogus"));
    assert_eq!(ValueRef::root(&arena).encoding_name(), Some(&b"Bogus"[..]));
    assert!(arena.set_encoding_name(regexp, b"Shift_JIS"));
    assert_eq!(ValueRef::root(&arena).encoding_name(), Some(&b"Shift_JIS"[..]));
    assert_eq!(ValueRef::root(&arena).as_regexp(), Some((&b"a"[..], 1)));
    assert!(!arena.set_encoding(999, marshal_rs::ENCODING_UTF_8));
}

#[test]
fn symbols_with_the_same_bytes_and_different_tags_stay_distinct() {
    let mut arena = Arena::builder();
    let plain = arena.push_symbol(b"x".to_vec());
    let bogus = arena.push_symbol_with_encoding_name(b"x".to_vec(), b"Bogus").unwrap();
    let sjis = arena
        .push_symbol_with_encoding_name(b"x".to_vec(), b"Shift_JIS")
        .unwrap();
    let mut arena = arena.into_owned();

    // After `into_owned` the lookup is rebuilt; each tag still finds its own symbol.
    let again_bogus = arena.push_symbol_with_encoding_name(b"x".to_vec(), b"Bogus").unwrap();
    let again_sjis = arena
        .push_symbol_with_encoding_name(b"x".to_vec(), b"Shift_JIS")
        .unwrap();
    let again_plain = arena.push_symbol(b"x".to_vec());
    let all = arena
        .push_array(&[plain, bogus, sjis, again_plain, again_bogus, again_sjis])
        .unwrap();
    arena.set_root(all);

    let names: Vec<_> = ValueRef::root(&arena)
        .array()
        .map(|symbol| symbol.encoding_name())
        .collect();
    assert_eq!(names[1], Some(&b"Bogus"[..]));
    assert_eq!(names[2], Some(&b"Shift_JIS"[..]));
    assert_eq!(names[4], names[1]);
    assert_eq!(names[5], names[2]);
    // The three repeats are links to the three definitions, not new symbols.
    assert!(dump(&arena).ends_with(b";\x00;\x06;\x08"), "{:?}", dump(&arena));
}

#[test]
fn a_symbol_named_by_a_custom_encoding_reports_its_unusual_tag() {
    // An object whose class symbol carries `encoding: "Bogus"`.
    let arena = load(b"\x04\x08oI:\x08Foo\x06:\x0dencoding\"\x0aBogus\x00").unwrap();
    let class = arena.class_of(arena.root()).unwrap();

    assert_eq!(arena.symbol_unusual_tag(class), Some(&b"Bogus"[..]));
}

#[test]
fn small_accessors_answer_for_the_kinds_they_do_not_serve() {
    let mut arena = Arena::builder();
    let symbol = arena.push_symbol(b"sym".to_vec());
    let one = arena.push_fixnum(1);
    let first = arena.push_symbol(b"k".to_vec());
    let second = arena.push_symbol(b"k".to_vec());
    let (a, b) = (arena.push_string("first".into()), arena.push_string("second".into()));
    let empty = arena.push_array(&[]).unwrap();
    let number_key = arena.push_fixnum(5);
    let hash = arena
        .push_hash(&[(number_key, a), (first, a), (second, b)], None)
        .unwrap();

    assert!(!arena.is_empty());
    assert_eq!(ValueRef::new(&arena, symbol).as_str(), Some("sym"));
    assert!(ValueRef::new(&arena, empty).is_empty());
    assert!(!ValueRef::new(&arena, hash).is_empty());
    assert_eq!(ValueRef::new(&arena, one).array().len(), 0);
    assert_eq!(ValueRef::new(&arena, one).members().len(), 0);
    assert_eq!(ValueRef::new(&arena, hash).members().len(), 0);

    let index = ValueRef::new(&arena, hash).symbol_index();
    assert_eq!(index.len(), 1);
    assert_eq!(index[&b"k"[..]].as_str(), Some("first"), "the first entry wins");
    assert!(ValueRef::new(&arena, one).symbol_index().is_empty());
}

#[test]
fn failed_slot_and_decorator_mutations_leave_the_arena_unchanged() {
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    let array = arena.push_array(&[one]).unwrap();
    let object = arena.push_object(b"Foo".to_vec(), &[(b"@a".to_vec(), one)]).unwrap();
    let len_before = arena.len();

    assert!(arena.set_array_string(999, 0, "leak".into()).is_none());
    assert!(arena.set_array_bytes(array, 5, b"leak".to_vec()).is_none());
    assert!(arena.set_array_symbol(one, 0, b"leak".to_vec()).is_none());
    assert!(arena.set_array_fixnum(999, 0, 7).is_none());
    assert!(arena.set_array_bool(999, 0, true).is_none());
    assert!(arena.set_member_string(object, b"missing", "leak".into()).is_none());
    assert!(arena.set_member_bytes(999, b"a", b"leak".to_vec()).is_none());
    assert!(arena.set_member_symbol(one, b"a", b"leak".to_vec()).is_none());
    assert!(arena.set_member_fixnum(object, b"missing", 7).is_none());
    assert!(arena.set_member_bool(object, b"missing", false).is_none());
    assert!(!arena.set_user_class(one, b"Unused".to_vec()));
    assert!(!arena.set_user_defined(one, b"Unused".to_vec()));
    assert!(!arena.push_extension(one, b"Unused".to_vec()));
    assert!(!arena.push_extra_ivar(one, b"@unused", one));

    assert_eq!(arena.len(), len_before);
}

#[test]
fn hash_lookup_distinguishes_symbol_encodings_and_matches_ascii_8bit_strings() {
    let mut arena = Arena::builder();
    let iso = arena
        .push_symbol_with_encoding_name(b"caf\xe9".to_vec(), b"ISO-8859-1")
        .unwrap();
    let win = arena
        .push_symbol_with_encoding_name(b"caf\xe9".to_vec(), b"Windows-1252")
        .unwrap();
    let custom_a = arena
        .push_symbol_with_encoding_name(b"caf\xe9".to_vec(), b"CustomA")
        .unwrap();
    let custom_b = arena
        .push_symbol_with_encoding_name(b"caf\xe9".to_vec(), b"CustomB")
        .unwrap();
    let (v1, v2, v3) = (arena.push_fixnum(1), arena.push_fixnum(2), arena.push_fixnum(3));
    let hash = arena.push_hash(&[(iso, v1), (win, v2), (custom_a, v3)], None).unwrap();

    let h = ValueRef::new(&arena, hash);
    assert_eq!(h.lookup(ValueRef::new(&arena, iso)).and_then(|v| v.as_i64()), Some(1));
    assert_eq!(h.lookup(ValueRef::new(&arena, win)).and_then(|v| v.as_i64()), Some(2));
    assert_eq!(
        h.lookup(ValueRef::new(&arena, custom_a)).and_then(|v| v.as_i64()),
        Some(3)
    );
    assert!(h.lookup(ValueRef::new(&arena, custom_b)).is_none());

    let as_str = arena
        .push_str_with_encoding(b"raw".to_vec(), marshal_rs::ENCODING_ASCII_8BIT)
        .unwrap();
    let as_bytes = arena.push_bytes(b"raw".to_vec());
    let byte_hash = arena.push_hash(&[(as_bytes, v1)], None).unwrap();
    assert_eq!(
        ValueRef::new(&arena, byte_hash)
            .lookup(ValueRef::new(&arena, as_str))
            .and_then(|v| v.as_i64()),
        Some(1)
    );
}

#[test]
fn encoding_tag_symbols_share_the_symbol_table_with_user_symbols() {
    // Ruby's Marshal.dump([:E, "hello"]) and Marshal.dump(["hello", :E]): `:E` is written once and linked via `;\x00`.
    for bytes in [
        &b"\x04\x08[\x07:\x06EI\"\x0ahello\x06;\x00T"[..],
        &b"\x04\x08[\x07I\"\x0ahello\x06:\x06ET;\x00"[..],
        &b"\x04\x08{\x06:\x0dencodingI\"\x06x\x06;\x00\"\x0eShift_JIS"[..],
    ] {
        let arena = load(bytes).unwrap();
        assert_eq!(dump(&arena), bytes);
    }
}

#[test]
fn appending_many_ivars_to_the_newest_object_grows_in_place() {
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    let object = arena.push_object(b"Foo".to_vec(), &[]).unwrap();
    for i in 0..64u8 {
        let name = alloc::format!("@f{i}");
        assert!(arena.push_extra_ivar(object, name.as_bytes(), one));
    }
    assert_eq!(ValueRef::new(&arena, object).len(), 64);
    let bytes = dump(&arena);
    assert_eq!(dump(&load(&bytes).unwrap()), bytes);
}

extern crate alloc;

#[test]
fn integers_outside_rubys_fixnum_range_are_built_as_bignums() {
    for value in [-(1 << 30), (1 << 30) - 1] {
        let mut arena = Arena::builder();
        let id = arena.push_fixnum(value);
        assert_eq!(ValueRef::new(&arena, id).kind(), marshal_rs::Kind::Fixnum);
        assert!(arena.set_fixnum_value(id, 0).is_some());
        assert_eq!(arena.set_fixnum_value(id, value), Some(0));
    }
    for value in [i32::MIN, -(1 << 30) - 1, 1 << 30, i32::MAX] {
        let mut arena = Arena::builder();
        let big = arena.push_fixnum(value);
        assert_eq!(ValueRef::new(&arena, big).kind(), marshal_rs::Kind::Bignum);
        assert_eq!(ValueRef::new(&arena, big).as_i64(), Some(value.into()));
        let small = arena.push_fixnum(1);
        assert!(arena.set_fixnum_value(small, value).is_none());
        assert_eq!(ValueRef::new(&arena, small).as_i64(), Some(1));
    }
}

#[test]
fn entries_and_members_are_read_by_index() {
    let mut arena = Arena::builder();
    let (one, two) = (arena.push_fixnum(1), arena.push_fixnum(2));
    let hash = arena.push_hash(&[(one, two), (two, one)], Some(one)).unwrap();
    let object = arena.push_object(b"Foo".to_vec(), &[(b"@a".to_vec(), two)]).unwrap();
    let wrapped = arena.push_user_marshal(b"W".to_vec(), hash).unwrap();

    let view = ValueRef::new(&arena, wrapped);
    assert_eq!(view.entry_at(1).map(|(k, v)| (k.id(), v.id())), Some((two, one)));
    // The default sits right after the last pair, and is not an entry.
    assert!(view.entry_at(2).is_none());
    assert!(view.member_at(0).is_none());

    let view = ValueRef::new(&arena, object);
    assert_eq!(view.member_at(0).map(|(n, v)| (n, v.id())), Some((&b"@a"[..], two)));
    assert!(view.member_at(1).is_none());
    assert!(view.entry_at(0).is_none());
    assert_eq!(view.get_bytes(b"a").map(|v| v.id()), Some(two));
}

#[test]
fn ivars_added_to_objects_in_turn_stay_in_order() {
    let mut arena = Arena::builder();
    let nil = arena.push_nil();
    let objects = [b"A", b"B", b"C"].map(|class| arena.push_object(class.to_vec(), &[]).unwrap());
    let names: Vec<String> = (0..40).map(|index| format!("@{index}")).collect();
    for (index, name) in names.iter().enumerate() {
        // The last object grows alone for a while, at the end of the table, then in turn again.
        for &object in &objects[if (10..20).contains(&index) { 2 } else { 0 }..] {
            assert!(arena.push_extra_ivar(object, name.as_bytes(), nil));
        }
    }
    for (at, &object) in objects.iter().enumerate() {
        let found: Vec<_> = ValueRef::new(&arena, object).members().map(|(name, _)| name).collect();
        let expected: Vec<_> = names
            .iter()
            .enumerate()
            .filter(|(index, _)| at == 2 || !(10..20).contains(index))
            .map(|(_, name)| name.as_bytes())
            .collect();
        assert_eq!(found, expected);
    }
}

#[test]
fn lookup_matches_strings_as_ruby_does() {
    // What `{stored => 1}.key?(probe)` answers on Ruby 4.0.
    for (bytes, stored, probe, expected) in [
        (&b"a"[..], "UTF-8", "ASCII-8BIT", true),
        (b"a", "UTF-8", "US-ASCII", true),
        (b"a", "Shift_JIS", "EUC-JP", true),
        (b"\xc3\xa9", "UTF-8", "ASCII-8BIT", false),
        (b"\xc3\xa9", "UTF-8", "Windows-1252", false),
        (b"\xc3\xa9", "UTF-8", "UTF-8", true),
        (b"a\0", "UTF-16LE", "ASCII-8BIT", false),
        (b"a\0", "UTF-16LE", "UTF-16LE", true),
        (b"a", "UTF-7", "US-ASCII", false),
        (b"", "UTF-16LE", "UTF-8", true),
    ] {
        let mut arena = Arena::builder();
        let key = arena.push_str_with_encoding_name(bytes.to_vec(), stored.as_bytes());
        let wanted = arena.push_str_with_encoding_name(bytes.to_vec(), probe.as_bytes());
        let value = arena.push_nil();
        let hash = arena.push_hash(&[(key, value)], None).unwrap();
        let found = ValueRef::new(&arena, hash).lookup(ValueRef::new(&arena, wanted));
        assert_eq!(found.is_some(), expected, "{bytes:?}: {stored} and {probe}");
    }
}

/// A float built from its text on a Ruby 1.9.2 arena gets the mantissa bytes its value has, as `push_f64` gives them;
/// on Ruby 4 it gets none.
#[test]
fn a_float_built_from_text_on_ruby_1_9_2_writes_its_tail() {
    let mut arena = Arena::builder_for(RubyVersion::V1_9_2);
    let tenth = arena.push_float(b"0.1".to_vec());
    assert!(arena.set_root(tenth));
    assert_eq!(dump(&arena), b"\x04\x08f\x1b0.10000000000000001\x00\x99\x9a");

    let mut arena = Arena::builder();
    let tenth = arena.push_float(b"0.1".to_vec());
    assert!(arena.set_root(tenth));
    assert_eq!(dump(&arena), b"\x04\x08f\x080.1");
}

#[test]
fn extra_ivars_refuse_encoding_tags_on_textual_values() {
    let mut arena = Arena::builder_for(RubyVersion::V4_0);
    let str_id = arena.push_string("a".into());
    let bytes_id = arena.push_bytes(b"a".to_vec());
    let regex_id = arena.push_regexp(b"a".to_vec(), 0);
    let true_id = arena.push_bool(true);
    let enc_id = arena.push_string("UTF-8".into());
    let num_id = arena.push_fixnum(1);

    for target in [str_id, bytes_id, regex_id] {
        assert!(!arena.push_extra_ivar(target, b"E", true_id));
        assert!(!arena.push_extra_ivar(target, b"encoding", enc_id));
        assert!(arena.push_extra_ivar(target, b"E", num_id));
    }
}

#[test]
fn setting_user_class_back_to_hash_clears_identity_subclass_bit() {
    let mut arena = Arena::builder();
    let hash = arena.push_hash(&[], None).unwrap();
    assert!(arena.set_user_class(hash, b"MyHash".to_vec()));
    assert!(arena.set_compare_by_identity(hash));
    assert!(arena.set_user_class(hash, b"Hash".to_vec()));
    assert!(arena.set_root(hash));
    let dumped = dump(&arena);
    assert_eq!(dumped, b"\x04\x08C:\x09Hash{\x00");
    assert_eq!(dump(&load(&dumped).unwrap()), dumped);
}

#[test]
fn class_and_identity_setters_edit_a_wrappers_body_and_empty_encoding_is_refused() {
    let mut arena = Arena::builder();
    let hash = arena.push_hash(&[], None).unwrap();
    let wrapped_hash = arena.push_user_marshal(b"Wrap".to_vec(), hash).unwrap();
    assert!(arena.set_user_class(wrapped_hash, b"MyHash".to_vec()));
    assert_eq!(ValueRef::new(&arena, hash).class_name(), Some(&b"MyHash"[..]));
    assert!(arena.set_compare_by_identity(wrapped_hash));
    assert!(ValueRef::new(&arena, hash).compare_by_identity());
    assert!(arena.clear_user_class(wrapped_hash));
    assert_eq!(ValueRef::new(&arena, hash).class_name(), None);
    assert!(!ValueRef::new(&arena, hash).compare_by_identity());

    let bytes = arena.push_bytes(b"raw".to_vec());
    let wrapped_bytes = arena.push_data(b"Wrap".to_vec(), bytes).unwrap();
    assert!(!arena.set_encoding_name(wrapped_bytes, b""));
    assert!(arena.set_user_defined(wrapped_bytes, b"Dumpy".to_vec()));
    assert!(marshal_rs::ValueRef::new(&arena, wrapped_bytes).is_user_defined());
}

#[test]
fn retagging_non_ascii_symbol_to_binary_on_ruby_1_9_wraps_it() {
    let mut arena = Arena::builder_for(RubyVersion::V1_9_3);
    let sym = arena.push_symbol("é".as_bytes().to_vec());
    assert!(arena.set_encoding(sym, marshal_rs::ENCODING_ASCII_8BIT));
    assert!(arena.set_root(sym));
    let dumped = dump(&arena);
    let reloaded = marshal_rs::load_as(&dumped, RubyVersion::V1_9_3).expect("Ruby 1.9.3 must load retagged symbol");
    assert_eq!(dump(&reloaded), dumped);
}

#[test]
fn dump_into_appends_multiple_arenas() {
    let mut first = Arena::builder();
    let one = first.push_fixnum(1);
    assert!(first.set_root(one));
    let mut second = Arena::builder();
    let two = second.push_fixnum(2);
    assert!(second.set_root(two));

    let mut combined = Vec::new();
    marshal_rs::dump::dump_into(&first, &mut combined);
    marshal_rs::dump::dump_into(&second, &mut combined);
    let loaded = marshal_rs::load_many(&combined).unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(ValueRef::new(&loaded[0], loaded[0].root()).as_i64(), Some(1));
    assert_eq!(ValueRef::new(&loaded[1], loaded[1].root()).as_i64(), Some(2));
}

#[test]
fn hash_columns_match_pairs_and_refuse_uneven_or_foreign_ids() {
    let mut arena = Arena::builder();
    let (one, two) = (arena.push_fixnum(1), arena.push_fixnum(2));
    let by_columns = arena.push_hash_columns(&[one, two], &[two, one], Some(one)).unwrap();
    let by_pairs = arena.push_hash(&[(one, two), (two, one)], Some(one)).unwrap();
    arena.set_root(by_columns);
    let first = dump(&arena);
    arena.set_root(by_pairs);
    assert_eq!(first, dump(&arena));
    assert!(arena.push_hash_columns(&[one], &[], None).is_none());
    assert!(arena.push_hash_columns(&[one], &[9999], None).is_none());
}

/// Two containers grown in turn, checked against a `Vec` model: neither may touch the other's slots.
#[test]
fn inserting_and_removing_keeps_containers_apart() {
    let mut arena = Arena::builder();
    let ids: Vec<_> = (0..200).map(|n| arena.push_fixnum(n)).collect();
    let arrays = [arena.push_array(&ids[..3]).unwrap(), arena.push_array(&[]).unwrap()];
    let default = arena.push_bool(true);
    let hash = arena.push_hash(&[(ids[0], ids[1])], Some(default)).unwrap();
    let object = arena
        .push_object(b"Foo".to_vec(), &[(b"@a".to_vec(), ids[1]), (b"@b".to_vec(), ids[2])])
        .unwrap();
    let mut models = [ids[..3].to_vec(), vec![]];
    let mut pairs = vec![(ids[0], ids[1])];

    for step in 0..180 {
        for (&array, model) in arrays.iter().zip(&mut models) {
            let at = step * 7 % (model.len() + 1);
            if step % 5 == 4 {
                let count = (model.len() - at).min(step % 3);
                assert!(arena.remove_array_values(array, at, count));
                model.drain(at..at + count);
            } else {
                let values = &ids[step..step + step % 4];
                assert!(arena.insert_array_values(array, at, values));
                model.splice(at..at, values.iter().copied());
            }
        }
        if step % 4 == 3 {
            let at = step % pairs.len();
            assert_eq!(arena.remove_hash_entry(hash, at), Some(pairs.remove(at)));
        } else {
            let at = step % (pairs.len() + 1);
            assert!(arena.insert_hash_entry(hash, at, ids[step], ids[step + 1]));
            pairs.insert(at, (ids[step], ids[step + 1]));
        }
        for (&array, model) in arrays.iter().zip(&models) {
            assert!(
                ValueRef::new(&arena, array)
                    .array()
                    .map(|v| v.id())
                    .eq(model.iter().copied())
            );
        }
        let entries = ValueRef::new(&arena, hash).entries();
        assert!(entries.map(|(k, v)| (k.id(), v.id())).eq(pairs.iter().copied()));
        assert_eq!(
            ValueRef::new(&arena, hash).default_value().map(|v| v.id()),
            Some(default)
        );
    }

    assert_eq!(arena.remove_member(object, b"a"), Some(ids[1]));
    assert_eq!(arena.remove_member(object, b"a"), None);
    assert!(arena.push_extra_ivar(object, b"@c", ids[3]));
    let names: Vec<_> = ValueRef::new(&arena, object)
        .members()
        .map(|(name, v)| (name, v.id()))
        .collect();
    assert_eq!(names, [(&b"@b"[..], ids[2]), (&b"@c"[..], ids[3])]);

    let root = arena.push_array(&[arrays[0], arrays[1], hash, object]).unwrap();
    assert!(arena.set_root(root));
    let dumped = dump(&arena);
    assert_eq!(dump(&load(&dumped).unwrap()), dumped);
}

#[test]
fn inserting_and_removing_refuses_bad_targets() {
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    let array = arena.push_array(&[one]).unwrap();
    let hash = arena.push_hash(&[(one, one)], None).unwrap();
    assert!(!arena.insert_array_values(array, 2, &[one]));
    assert!(!arena.insert_array_values(array, 0, &[99]));
    assert!(!arena.insert_array_values(hash, 0, &[one]));
    assert!(!arena.insert_array_values(99, 0, &[]));
    assert!(!arena.remove_array_values(array, 0, 2));
    assert!(!arena.remove_array_values(array, 1, usize::MAX));
    assert!(!arena.insert_hash_entry(hash, 2, one, one));
    assert!(!arena.insert_hash_entry(hash, 0, one, 99));
    assert!(!arena.insert_hash_entry(array, 0, one, one));
    assert_eq!(arena.remove_hash_entry(hash, 1), None);
    assert_eq!(arena.remove_member(array, b"a"), None);
}
