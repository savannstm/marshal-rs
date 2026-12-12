//! The envelope through a binary format, which writes bytes as byte strings rather than base64 text. JSON never takes
//! those paths: a binary payload, a name that isn't UTF-8, and the error messages that name what a value should have been.

#![cfg(feature = "serde")]

use marshal_rs::{
    Arena, ValueRef, dump,
    ser::{BinaryMode, Envelope, MAX_NESTING},
};

fn to_cbor(arena: &Arena<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(
        &Envelope {
            arena,
            binary: BinaryMode::Bytes,
        },
        &mut out,
    )
    .expect("CBOR serialization failed");

    out
}

fn from_cbor(bytes: &[u8]) -> Arena<'static> {
    ciborium::from_reader(bytes).expect("CBOR deserialization failed")
}

/// Round-trips `arena` through CBOR, and checks that it dumps to the same Marshal bytes afterwards.
fn assert_round_trips(arena: &Arena<'_>) {
    let back = from_cbor(&to_cbor(arena));

    assert_eq!(dump(&back), dump(arena));
}

#[test]
fn binary_payloads_survive_cbor() {
    let mut arena = Arena::builder();
    let id = arena.push_bytes(vec![0, 1, 0xff]);
    arena.set_root(id);

    let back = from_cbor(&to_cbor(&arena));

    assert_eq!(ValueRef::root(&back).as_bytes(), Some(&[0u8, 1, 0xff][..]));
}

#[test]
fn text_that_is_not_utf8_survives_cbor_with_its_encoding() {
    let mut arena = Arena::builder();
    let id = arena.push_str_with_encoding_name(vec![0x82, 0xa0], b"Shift_JIS");
    arena.set_root(id);

    assert_round_trips(&arena);
}

#[test]
fn class_and_object_names_that_are_not_utf8_survive_cbor() {
    let mut arena = Arena::builder();
    let class = arena.push_class(vec![0xff, b'A']).expect("class name");
    let object = arena
        .push_object(vec![0xfe, b'B'], &[(b"@n".to_vec(), class)])
        .expect("object");
    arena.set_root(object);

    assert_round_trips(&arena);
}

#[test]
fn a_value_of_the_wrong_type_is_an_error_that_says_what_was_expected() {
    let message = |json: &str| {
        serde_json::from_str::<Arena<'static>>(json)
            .map(drop)
            .unwrap_err()
            .to_string()
    };

    // A class name that is a number, not a name.
    assert!(message(r#"{"__type":"object","__class":5,"__members":[]}"#).contains("expected a name"));
    // A text payload that is a number, not text or bytes.
    assert!(message(r#"{"__type":"str","__value":5}"#).contains("expected a UTF-8 string or an array of bytes"));
    // A bytes payload that is a boolean, not base64 or an array of bytes.
    assert!(message(r#"{"__type":"bytes","__value":true}"#).contains("expected a base64 string or an array of bytes"));
}

#[test]
fn yaml_binary_values_arrive_as_owned_bytes() {
    // `!!binary` is YAML's byte string tag. `AAH/` is [0, 1, 0xff].
    let payload: Arena<'static> =
        yaml_serde::from_str("__type: bytes\n__value: !!binary AAH/\n").expect("YAML deserialization failed");
    assert_eq!(ValueRef::root(&payload).as_bytes(), Some(&[0u8, 1, 0xff][..]));
}

#[test]
fn a_name_given_as_a_cbor_number_is_rejected_through_the_binary_path() {
    let mut out = Vec::new();
    ciborium::into_writer(
        &serde_json::json!({"__type": "object", "__class": 5, "__members": []}),
        &mut out,
    )
    .expect("CBOR serialization failed");

    let error = ciborium::from_reader::<Arena<'static>, _>(out.as_slice())
        .map(drop)
        .unwrap_err();
    assert!(error.to_string().contains("expected a name"), "{error}");
}

/// The same bytes read through an owned `ciborium::Value`, so the loader works from a value tree rather than the input.
#[test]
fn owned_cbor_byte_strings_load_as_names_and_payloads() {
    let mut arena = Arena::builder();
    let class = arena.push_class(vec![0xff, b'A']).expect("class name");
    let payload = arena.push_bytes(vec![0, 1, 0xff]);
    let object = arena
        .push_object(vec![0xfe, b'B'], &[(b"@n".to_vec(), class), (b"@p".to_vec(), payload)])
        .expect("object");
    arena.set_root(object);

    let value: ciborium::Value = ciborium::from_reader(&to_cbor(&arena)[..]).expect("CBOR parses");
    let back: Arena<'static> = value.deserialized().expect("the owned value loads");

    assert_eq!(dump(&back), dump(&arena));
}

/// An envelope nested past the limit is refused on load, before its contents are read, so a hostile file can't drive
/// the loader into unbounded recursion.
#[test]
fn an_envelope_nested_past_the_limit_is_refused_on_load() {
    // 256 levels take about 1.9 MB of stack in a debug build, and more under ASan: more than the 2 MB default.
    let handle = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(refuses_an_envelope_nested_past_the_limit)
        .expect("spawn the test thread");
    if let Err(payload) = handle.join() {
        std::panic::resume_unwind(payload);
    }
}

fn refuses_an_envelope_nested_past_the_limit() {
    let text = |s: &str| ciborium::Value::Text(s.to_owned());

    let mut value = ciborium::Value::Array(Vec::new());
    for _ in 0..=MAX_NESTING {
        value = ciborium::Value::Map(vec![
            (text("__type"), text("array")),
            (text("__value"), ciborium::Value::Array(vec![value])),
        ]);
    }

    let Err(error) = value.deserialized::<Arena<'static>>() else {
        panic!("an envelope one level past the limit must not load");
    };

    assert!(error.to_string().contains("nested too deeply"), "{error}");
}

fn text(s: &str) -> ciborium::Value {
    ciborium::Value::Text(s.to_owned())
}

/// `levels` arrays, each an envelope whose `__value` comes before its `__type`, so every level is buffered and replayed.
fn out_of_order_arrays(levels: usize) -> ciborium::Value {
    let mut value = ciborium::Value::Integer(0.into());
    for _ in 0..levels {
        value = ciborium::Value::Map(vec![
            (text("__value"), ciborium::Value::Array(vec![value])),
            (text("__type"), text("array")),
        ]);
    }
    value
}

/// Runs `test` with a stack that can hold the recursion of a deeply nested envelope even in a debug build.
fn on_big_stack(test: fn()) {
    let handle = std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(test)
        .expect("spawn the test thread");
    if let Err(payload) = handle.join() {
        std::panic::resume_unwind(payload);
    }
}

#[test]
fn out_of_order_envelopes_have_the_same_depth_limit_as_ordered_ones() {
    on_big_stack(|| {
        let arena: Arena<'static> = out_of_order_arrays(MAX_NESTING)
            .deserialized()
            .expect("a buffered envelope at the limit loads");
        let mut depth = 0;
        let mut value = ValueRef::root(&arena);
        while let Some(inner) = value.at(0) {
            depth += 1;
            value = inner;
        }
        assert_eq!(depth, MAX_NESTING);

        let Err(error) = out_of_order_arrays(MAX_NESTING + 1).deserialized::<Arena<'static>>() else {
            panic!("a buffered envelope past the limit must not load");
        };
        assert!(error.to_string().contains("nested too deeply"), "{error}");
    });
}

#[test]
fn nesting_that_is_not_envelopes_is_bounded_while_buffering() {
    on_big_stack(|| {
        let mut ignored = ciborium::Value::Null;
        for _ in 0..MAX_NESTING * 4 {
            ignored = ciborium::Value::Array(vec![ignored]);
        }
        let value = ciborium::Value::Map(vec![(text("note"), ignored), (text("__type"), text("array"))]);

        let Err(error) = value.deserialized::<Arena<'static>>() else {
            panic!("buffering must stop somewhere");
        };
        assert!(error.to_string().contains("nested too deeply"), "{error}");
    });
}

#[test]
fn sorted_keys_of_deeply_nested_objects_load() {
    on_big_stack(|| {
        // `serde_json::Value` sorts keys, so `__type` comes after `__class` and `__members` on every level.
        let mut arena = Arena::builder();
        let mut id = arena.push_nil();
        for _ in 0..MAX_NESTING - 1 {
            id = arena.push_object(b"A".to_vec(), &[(b"@a".to_vec(), id)]).unwrap();
        }
        arena.set_root(id);

        let value = serde_json::to_value(&arena).unwrap();
        let back: Arena<'static> = serde_json::from_value(value).unwrap();
        assert_eq!(dump(&back), dump(&arena));
    });
}

#[test]
fn a_binary_payload_listed_before_its_type_loads() {
    let value = ciborium::Value::Map(vec![
        (text("__value"), ciborium::Value::Bytes(vec![0, 1, 0xff])),
        (text("__type"), text("bytes")),
    ]);
    let mut encoded = Vec::new();
    ciborium::into_writer(&value, &mut encoded).expect("CBOR serialization failed");

    let arena = from_cbor(&encoded);

    assert_eq!(ValueRef::root(&arena).as_bytes(), Some(&[0u8, 1, 0xff][..]));
}

#[test]
fn a_float_and_a_byte_string_in_an_ignored_key_are_buffered_and_dropped() {
    let value = ciborium::Value::Map(vec![
        (
            text("note"),
            ciborium::Value::Array(vec![ciborium::Value::Float(1.5), ciborium::Value::Bytes(vec![1])]),
        ),
        (text("__value"), ciborium::Value::Array(Vec::new())),
        (text("__type"), text("array")),
    ]);
    let mut encoded = Vec::new();
    ciborium::into_writer(&value, &mut encoded).expect("CBOR serialization failed");

    assert_eq!(ValueRef::root(&from_cbor(&encoded)).len(), 0);
}

#[test]
fn a_module_with_a_name_that_is_not_utf8_survives_cbor() {
    let mut arena = Arena::builder();
    let module = arena.push_module(b"M\xff".to_vec(), false).unwrap();
    arena.set_root(module);

    assert_round_trips(&arena);
}

/// CBOR writes `nil` as its null, which a self-describing reader reports as an absent option, not a unit.
#[test]
fn nil_survives_cbor_alone_and_inside_a_buffered_envelope() {
    let mut arena = Arena::builder();
    let nil = arena.push_nil();
    let array = arena.push_array(&[nil]).unwrap();
    arena.set_root(array);
    assert_round_trips(&arena);

    // A null inside an envelope whose `__type` comes last is buffered before it is read.
    let value = ciborium::Value::Map(vec![
        (text("__value"), ciborium::Value::Array(vec![ciborium::Value::Null])),
        (text("__type"), text("array")),
    ]);
    let back: Arena<'static> = value.deserialized().expect("a null inside a buffered envelope loads");
    assert!(ValueRef::root(&back).at(0).unwrap().is_nil());
}

/// An integer no `i64` or `u64` holds reaches a visitor as an `i128`, which the envelope has no place for, even in a key it ignores.
#[test]
fn an_integer_beyond_64_bits_in_a_buffered_envelope_is_an_error_that_says_what_was_expected() {
    let huge = ciborium::value::Integer::try_from(-(1i128 << 64)).expect("fits CBOR's integer range");
    let value = ciborium::Value::Map(vec![
        (text("note"), ciborium::Value::Integer(huge)),
        (text("__value"), ciborium::Value::Array(Vec::new())),
        (text("__type"), text("array")),
    ]);

    let Err(error) = value.deserialized::<Arena<'static>>() else {
        panic!("a 128-bit integer has no place in the envelope");
    };

    assert!(
        error
            .to_string()
            .contains("a value produced by marshal-rs's serde envelope"),
        "{error}"
    );
}

#[test]
fn cbor_float_envelope_accepts_byte_string_value() {
    let value = ciborium::Value::Map(vec![
        (text("__type"), text("float")),
        (text("__value"), ciborium::Value::Bytes(b"1.5".to_vec())),
    ]);
    let arena: Arena<'static> = value.deserialized().expect("CBOR float with byte string loads");
    assert_eq!(ValueRef::root(&arena).as_f64(), Some(1.5));
}
