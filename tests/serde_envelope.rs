#![cfg(feature = "serde")]

use marshal_rs::{Arena, ValueRef, dump};

fn from_json(json: &str) -> Result<Arena<'static>, serde_json::Error> {
    serde_json::from_str(json)
}

#[test]
fn an_envelope_buffers_nested_envelopes_whose_type_comes_last() {
    // `__type` is last, so the outer envelope is buffered and replayed, and its nested envelope goes through the same path.
    let out_of_order = r#"{"__value":[{"__type":"array","__value":[]}],"__type":"array"}"#;
    let in_order = r#"{"__type":"array","__value":[{"__type":"array","__value":[]}]}"#;

    let arena = from_json(out_of_order).unwrap();

    assert_eq!(serde_json::to_string(&arena).unwrap(), in_order);
}

#[test]
fn unknown_envelope_keys_are_ignored() {
    let arena = from_json(r#"{"__type":"array","note":{"any":[1,2]},"__value":[]}"#).unwrap();

    assert_eq!(
        serde_json::to_string(&arena).unwrap(),
        r#"{"__type":"array","__value":[]}"#
    );
}

#[test]
fn the_old_module_flag_is_read_and_written() {
    // A module that Ruby wrote in the old `M` form.
    let arena = from_json(r#"{"__type":"module","__flags":["old_module"],"__value":"Mod"}"#).unwrap();
    let json = serde_json::to_string(&arena).unwrap();

    assert!(json.contains(r#""__flags":["old_module"]"#), "{json}");
}

#[test]
fn a_str_payload_may_be_base64_text() {
    let arena = from_json(r#"{"__type":"str","__base64":true,"__value":"AQI="}"#).unwrap();

    assert_eq!(ValueRef::root(&arena).as_bytes(), Some(&[1u8, 2][..]));
}

#[test]
fn a_name_object_needs_its_name() {
    // A name object holds `__name` or `__base64`; an encoding alone names nothing.
    for json in [
        r#"{"__type":"object","__class":{"__encoding":"UTF-8"},"__members":[]}"#,
        r#"{"__type":"object","__class":{"__name":"A","__oops":1},"__members":[]}"#,
    ] {
        assert!(error_of(json).contains("a name object has the name"), "{json}");
    }
}

#[test]
fn a_non_utf8_class_name_with_an_encoding_is_written_as_base64_and_encoding() {
    // Read back as bytes, the name has to come out in the same tagged shape.
    let json = r#"{"__type":"object","__class":{"__base64":"/w==","__encoding":"Shift_JIS"},"__members":[]}"#;
    let arena = from_json(json).unwrap();

    assert_eq!(serde_json::to_string(&arena).unwrap(), json);
}

fn error_of(json: &str) -> String {
    from_json(json).map(drop).unwrap_err().to_string()
}

#[test]
fn data_and_user_marshal_wrappers_round_trip_with_their_ivars() {
    let mut arena = Arena::builder();
    let one = arena.push_fixnum(1);
    // Two bodies: JSON can't say that one is shared.
    let (first, second) = (arena.push_array(&[one]).unwrap(), arena.push_array(&[one]).unwrap());
    let data = arena.push_data(b"Foo".to_vec(), first).unwrap();
    let marshal = arena.push_user_marshal(b"Bar".to_vec(), second).unwrap();
    assert!(arena.push_extra_ivar(marshal, b"@note", one));
    let both = arena.push_array(&[data, marshal]).unwrap();
    arena.set_root(both);

    let json = serde_json::to_string(&arena).unwrap();
    let back = from_json(&json).unwrap();

    assert_eq!(dump(&back), dump(&arena));
    let wrapper = ValueRef::root(&back).at(1).unwrap();
    assert!(wrapper.is_user_marshal());
    assert_eq!(wrapper.extra_ivars().count(), 1);
    // A wrapper that carries an ivar is written under `I`.
    assert!(dump(&back).windows(2).any(|pair| pair == b"IU"));
}

#[test]
fn an_envelope_that_names_no_known_type_or_lacks_its_class_is_refused() {
    assert!(error_of(r#"{"__type":"bogus","__value":1}"#).contains(r#"unknown __type "bogus""#));
    assert!(error_of(r#"{"__type":"data","__value":null}"#).contains(r#"needs a "__class""#));
    assert!(error_of(r#"{"__type":"user_marshal","__value":null}"#).contains(r#"needs a "__class""#));
}

#[test]
fn a_type_that_does_not_fit_its_payload_is_refused() {
    for json in [
        r#"{"__type":"str","__members":[]}"#,
        r#"{"__type":"array","__members":[]}"#,
        r#"{"__type":"array"}"#,
    ] {
        assert!(error_of(json).contains("does not match"), "{json}");
    }
    // Members are not a `__value`, so these types have none to read.
    for kind in ["struct", "object"] {
        let json = format!(r#"{{"__type":"{kind}","__class":"S","__value":[]}}"#);
        assert!(
            error_of(&json).contains(&format!(r#"__type "{kind}" takes "__members", not "__value""#)),
            "{json}"
        );
    }
}

#[test]
fn a_module_with_a_name_that_is_not_utf8_comes_back_through_base64() {
    let mut arena = Arena::builder();
    let module = arena.push_module(b"M\xff".to_vec(), false).unwrap();
    arena.set_root(module);

    let json = serde_json::to_string(&arena).unwrap();
    assert!(json.contains(r#""__base64":true"#), "{json}");
    let back = from_json(&json).unwrap();

    assert_eq!(ValueRef::root(&back).as_path(), Some(&b"M\xff"[..]));
    assert_eq!(dump(&back), dump(&arena));
}

#[test]
fn malformed_base64_is_an_error() {
    assert!(error_of(r#"{"__type":"str","__value":"!!","__base64":true}"#).contains("invalid base64"));
    assert!(error_of(r#"{"__type":"bytes","__value":"!!"}"#).contains("invalid base64"));
}

#[test]
fn a_flag_that_does_not_apply_to_its_payload_is_ignored() {
    // `__base64` only decodes text; a payload that already is bytes stays as it is.
    let arena = from_json(r#"{"__type":"bytes","__value":"AQI=","__base64":true}"#).unwrap();

    assert_eq!(ValueRef::root(&arena).as_bytes(), Some(&[1u8, 2][..]));
}

/// Each malformed shape fails with the message of the part that was expected, and a truncated pair says which index is missing.
#[test]
fn truncated_pairs_and_values_of_the_wrong_type_are_errors_that_say_what_was_expected() {
    let object = |members: &str| format!(r#"{{"__type":"object","__class":"A","__members":{members}}}"#);
    let cases = [
        (
            r#"{"__type":"hash","__value":[[1]]}"#.to_owned(),
            "invalid length 1, expected a [key, value] pair",
        ),
        (
            r#"{"__type":"hash","__value":[[]]}"#.to_owned(),
            "invalid length 0, expected a [key, value] pair",
        ),
        (object(r#"[["@a"]]"#), "invalid length 1, expected a [name, value] pair"),
        (object("[[]]"), "invalid length 0, expected a [name, value] pair"),
        (
            r#"{"__type":"regexp","__value":["YQ=="]}"#.to_owned(),
            "invalid length 1, expected a [source, options] pair",
        ),
        (
            r#"{"__type":"regexp","__value":[]}"#.to_owned(),
            "invalid length 0, expected a [source, options] pair",
        ),
        (
            r#"{"__type":"regexp","__value":5}"#.to_owned(),
            "expected a [source, options] pair",
        ),
        (
            r#"{"__type":"array","__value":5}"#.to_owned(),
            "expected an array of values",
        ),
        (
            r#"{"__type":"hash","__value":5}"#.to_owned(),
            "expected an array of [key, value] pairs",
        ),
        (
            r#"{"__type":"hash","__value":[5]}"#.to_owned(),
            "expected a [key, value] pair",
        ),
        (object("5"), "expected an array of [name, value] pairs"),
        (object("[5]"), "expected a [name, value] pair"),
        (
            r#""text""#.to_owned(),
            "expected a value produced by marshal-rs's serde envelope",
        ),
    ];

    for (json, expected) in cases {
        let message = error_of(&json);
        assert!(message.contains(expected), "{json}: {message}");
    }
}

#[test]
fn a_name_may_be_an_array_of_bytes() {
    let as_bytes = from_json(r#"{"__type":"object","__class":[111,98,106],"__members":[]}"#).unwrap();
    let as_text = from_json(r#"{"__type":"object","__class":"obj","__members":[]}"#).unwrap();

    assert_eq!(ValueRef::root(&as_bytes).class_name(), Some(&b"obj"[..]));
    assert_eq!(dump(&as_bytes), dump(&as_text));
    assert!(from_json(r#"{"__type":"object","__class":[256],"__members":[]}"#).is_err());
}

#[test]
fn symbol_encodings_user_classes_and_user_defined_values_survive_json() {
    let mut arena = Arena::builder();
    let default = arena.push_symbol(b"plain".to_vec());
    let tagged = arena
        .push_symbol_with_encoding_name(b"sjis".to_vec(), b"Shift_JIS")
        .unwrap();
    let array = arena.push_array(&[]).unwrap();
    assert!(arena.set_user_class(array, b"MyArray".to_vec()));
    let hash = arena.push_hash(&[], None).unwrap();
    assert!(arena.set_user_class(hash, b"MyHash".to_vec()));
    let dumped = arena.push_bytes(b"raw".to_vec());
    assert!(arena.set_user_defined(dumped, b"Table".to_vec()));
    let all = arena.push_array(&[default, tagged, array, hash, dumped]).unwrap();
    arena.set_root(all);

    let json = serde_json::to_string(&arena).unwrap();
    let back = from_json(&json).unwrap();
    let root = ValueRef::root(&back);

    assert_eq!(dump(&back), dump(&arena));
    assert_eq!(root.at(1).unwrap().encoding_name(), Some(&b"Shift_JIS"[..]));
    assert_eq!(root.at(2).unwrap().class_name(), Some(&b"MyArray"[..]));
    assert!(root.at(3).unwrap().is_user_class());
    assert!(root.at(4).unwrap().is_user_defined());
    assert_eq!(root.at(4).unwrap().class_name(), Some(&b"Table"[..]));
}

#[test]
fn an_out_of_order_envelope_may_hold_values_that_are_not_text_and_keys_it_ignores() {
    // The unknown key holds a float, which is buffered with the rest and then dropped on replay.
    let arena = from_json(r#"{"__value":[],"note":1.5,"__type":"array"}"#).unwrap();

    assert_eq!(ValueRef::root(&arena).len(), 0);
    // A float where the type wants text names neither text nor bytes.
    assert!(error_of(r#"{"__value":1.5,"__type":"float"}"#).contains("expected a UTF-8 string or an array of bytes"));
}

/// Float text with a NUL is refused unless its mantissa bytes come in their own `mantissa` field: otherwise the bytes
/// after the NUL would be read as a mantissa the envelope never gave.
#[test]
fn a_float_text_with_a_nul_is_refused_without_a_mantissa_field() {
    let message = |json: &str| {
        serde_json::from_str::<Arena<'static>>(json)
            .map(drop)
            .unwrap_err()
            .to_string()
    };
    assert!(message(r#"{"__type":"float","__value":"1.5\u0000abc"}"#).contains("has a NUL"));
    let fine: Arena<'static> =
        serde_json::from_str(r#"{"__type":"float","__value":"1.5","mantissa":[255,254]}"#).unwrap();
    assert_eq!(dump(&fine), b"\x04\x08f\x0b1.5\x00\xff\xfe");
}

#[test]
fn envelope_ivars_refuse_encoding_tags_on_textual_values() {
    for json in [
        r#"{"__type":"str","__value":"a","__ivars":[["E",true]]}"#,
        r#"{"__type":"bytes","__value":"YQ==","__ivars":[["E",false]]}"#,
        r#"{"__type":"regexp","__value":["YQ==",0],"__ivars":[["encoding","UTF-8"]]}"#,
    ] {
        assert!(serde_json::from_str::<Arena<'static>>(json).is_err(), "{json}");
    }
}

#[test]
fn oversized_bignum_round_trips_as_sign_and_bytes() {
    for negative in [false, true] {
        let mut arena = Arena::builder();
        let big = arena.push_bignum(negative, vec![1; 4097]);
        arena.set_root(big);

        let json = serde_json::to_string(&arena).unwrap();
        assert!(json.contains(r#""__base64":true"#), "{json}");
        let back = serde_json::from_str::<Arena<'static>>(&json).unwrap();
        assert_eq!(
            ValueRef::new(&back, back.root()).as_bignum_bytes(),
            Some((negative, &[1u8; 4097][..]))
        );
    }
}

#[test]
fn malformed_bignum_bytes_are_rejected() {
    // Base64 of "" and of "*": no sign byte, and a sign byte that is neither `+` nor `-`.
    for text in ["", "Kg=="] {
        let json = format!(r#"{{"__type":"bignum","__value":"{text}","__base64":true}}"#);
        assert!(serde_json::from_str::<Arena<'static>>(&json).is_err(), "{json}");
    }
}

#[test]
fn float_with_nul_and_mantissa_is_rejected_on_deserialize() {
    let Err(err) = from_json(r#"{"__type":"float","__value":"1.5\u0000a","mantissa":[1]}"#) else {
        panic!("expected error");
    };
    let err = err.to_string();
    assert!(err.contains("NUL"), "{err}");
}

#[test]
fn envelope_flag_and_field_combinations_are_validated() {
    for (json, expected) in [
        (
            r#"{"__type":"symbol","__flags":["user_class"],"__class":"Foo","__value":"a"}"#,
            r#""user_class" is only valid on"#,
        ),
        (
            r#"{"__type":"str","__flags":["user_class"],"__value":"a"}"#,
            r#"need a "__class""#,
        ),
        (
            r#"{"__type":"hash","__flags":["identity"],"__value":[]}"#,
            r#""identity" needs "user_class" on a "hash""#,
        ),
        (
            r#"{"__type":"array","__default":1,"__value":[]}"#,
            r#""__default" is only valid on a "hash""#,
        ),
        (
            r#"{"__type":"bytes","__encoding":"UTF-8","__value":"YQ=="}"#,
            r#""__encoding" is only valid on"#,
        ),
        (
            r#"{"__type":"class","__flags":["old_module"],"__value":"C"}"#,
            r#""old_module" is only valid on a "module""#,
        ),
        (
            r#"{"__type":"str","mantissa":[1],"__value":"a"}"#,
            r#""mantissa" is only valid on a "float""#,
        ),
        (
            r#"{"__type":"symbol","__class":"C","__value":"a"}"#,
            r#"needs the "user_class" or "user_defined" flag"#,
        ),
        (
            r#"{"__type":"symbol","__value":"a","__extensions":["Ext"]}"#,
            r#"cannot have "__extensions""#,
        ),
        (
            r#"{"__type":"symbol","__value":"a","__ivars":[["@a",1]]}"#,
            r#"cannot have "__ivars""#,
        ),
    ] {
        let Err(err) = from_json(json) else {
            panic!("expected error for {json}");
        };
        let err = err.to_string();
        assert!(err.contains(expected), "{json}: {err}");
    }
}

/// Ruby 1.9 reads `0X` as a whole number, so a mantissa follows it there and on no later Ruby. The envelope has no
/// version, so it refuses such a float: the dump would not read back the same on the default Ruby.
#[test]
fn a_mantissa_only_an_older_ruby_takes_is_refused_by_the_envelope() {
    let bytes = b"\x04\x08f\x0d0X\x00\x80\xff\xffom";
    let arena = marshal_rs::load_as(bytes, marshal_rs::RubyVersion::V1_9_2).expect("loads");

    let json = serde_json::to_string(&arena).expect("serializes");
    assert!(serde_json::from_str::<marshal_rs::Arena<'static>>(&json).is_err());

    let dumped = marshal_rs::dump(&arena);
    let back = marshal_rs::load_as(&dumped, marshal_rs::RubyVersion::V1_9_2).expect("loads");
    assert_eq!(marshal_rs::dump(&back), bytes);
}

#[test]
fn nested_name_objects_are_rejected() {
    for json in [
        r#"{"__type":"object","__class":{"__name":{"__name":"A"}},"__members":[]}"#,
        r#"{"__type":"object","__class":{"__name":"A","__encoding":{"__encoding":"UTF-8"}},"__members":[]}"#,
    ] {
        assert!(error_of(json).contains("a bare name object has only"), "{json}");
    }
}

#[test]
#[cfg_attr(miri, ignore = "too slow under Miri")]
fn linked_float_mantissa_tail_counts_against_serialization_budget() {
    let mut arena = Arena::builder();
    let mut text = b"1.5\0".to_vec();
    text.resize(text.len() + 4096, 1);
    let float = arena.push_float(text);
    let links = vec![float; 5000];
    let array = arena.push_array(&links).unwrap();
    arena.set_root(array);

    let err = serde_json::to_string(&arena).unwrap_err().to_string();
    assert!(err.contains("too much data to serialize"), "{err}");
}

#[test]
fn a_second_payload_key_is_rejected() {
    for json in [
        r#"{"__type":"array","__members":[],"__value":[]}"#,
        r#"{"__type":"array","__value":[1],"__value":[2]}"#,
        r#"{"__type":"object","__class":"A","__members":[],"__members":[]}"#,
    ] {
        let Err(error) = from_json(json) else {
            panic!("{json}: accepted");
        };
        let error = error.to_string();
        assert!(error.contains("only one"), "{json}: {error}");
    }
}
