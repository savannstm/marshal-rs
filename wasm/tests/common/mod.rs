use wasm_bindgen_test::wasm_bindgen_test;

/// The functions without their optional arguments.
mod plain {
    use wasm_bindgen::JsValue;

    pub fn load(bytes: &[u8]) -> Result<JsValue, JsValue> {
        marshal_rs_wasm::load(bytes, None)
    }

    pub fn load_many(bytes: &[u8]) -> Result<Vec<JsValue>, JsValue> {
        marshal_rs_wasm::load_many(bytes, None)
    }

    pub fn dump(value: JsValue) -> Result<Vec<u8>, JsValue> {
        marshal_rs_wasm::dump(value, None, None)
    }

    pub fn dump_many(values: Vec<JsValue>) -> Result<Vec<u8>, JsValue> {
        marshal_rs_wasm::dump_many(values, None, None)
    }
}

/// `[1, "two", 3.0, [4], {9 => 10}]`: a Fixnum, an encoding-tagged Str, a Float, a nested Array and a Hash.
const MIXED_ARRAY: &[u8] = b"\x04\x08[\x0ai\x06I\"\x08two\x06:\x06ETf\x063[\x06i\x09{\x06i\x0ai\x0b";

#[wasm_bindgen_test]
fn value_round_trips_through_the_wasm_boundary() {
    let value = plain::load(MIXED_ARRAY).unwrap();
    let round_tripped = plain::dump(value).unwrap();
    assert_eq!(round_tripped, MIXED_ARRAY);
}

#[wasm_bindgen_test]
fn a_malformed_stream_throws() {
    assert!(plain::load(b"\x04\x090").is_err());
}

use js_sys::{JSON, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};

fn get(object: &JsValue, key: &str) -> JsValue {
    Reflect::get(object, &key.into()).unwrap()
}

#[wasm_bindgen_test]
fn a_file_of_several_streams_loads_and_dumps_as_an_array() {
    let bytes = b"\x04\x08i\x06\x04\x08[\x06T\x04\x080";
    let values = plain::load_many(bytes).unwrap();
    assert_eq!(values.len(), 3);
    assert_eq!(plain::dump_many(values).unwrap(), bytes);
    assert!(plain::load_many(b"\x04\x08i\x06\x04").is_err());
}

#[wasm_bindgen_test]
fn errors_carry_a_code_and_an_offset() {
    let error = plain::load(b"\x04\x080x").unwrap_err();
    assert_eq!(get(&error, "code").as_string().as_deref(), Some("trailing_data"));
    assert_eq!(get(&error, "offset").as_f64(), Some(3.0));

    let error = plain::load(b"\x04\x09").unwrap_err();
    assert_eq!(get(&error, "code").as_string().as_deref(), Some("invalid_header"));

    let not_an_envelope = JSON::parse(r#"{"__value":[1]}"#).unwrap();
    let error = plain::dump(not_an_envelope).unwrap_err();
    assert_eq!(get(&error, "code").as_string().as_deref(), Some("invalid_envelope"));

    // A value that refers back to itself is valid Marshal with no JS form.
    let error = plain::load(b"\x04\x08[\x06@\x00").unwrap_err();
    assert_eq!(get(&error, "code").as_string().as_deref(), Some("unserializable"));
}

#[wasm_bindgen_test]
fn binary_payloads_are_uint8arrays_both_ways() {
    // "\xff\xfe" as binary bytes
    let value = plain::load(b"\x04\x08\"\x07\xff\xfe").unwrap();
    let payload = get(&value, "__value");
    assert!(payload.is_instance_of::<Uint8Array>());
    assert_eq!(payload.unchecked_into::<Uint8Array>().to_vec(), [0xff, 0xfe]);
    assert_eq!(plain::dump(value).unwrap(), b"\x04\x08\"\x07\xff\xfe");

    // a base64 string is accepted too
    let from_text = JSON::parse(r#"{"__type":"bytes","__value":"//4="}"#).unwrap();
    assert_eq!(plain::dump(from_text).unwrap(), b"\x04\x08\"\x07\xff\xfe");
}

#[wasm_bindgen_test]
fn envelope_keys_may_come_in_any_order() {
    let value = JSON::parse(r#"{"__value":[1,2],"__type":"array"}"#).unwrap();
    assert_eq!(plain::dump(value).unwrap(), b"\x04\x08[\x07i\x06i\x07");
}

#[wasm_bindgen_test]
fn marshal_dump_wrappers_round_trip() {
    let bytes = b"\x04\x08U:\x08Fooo:\x08Bar\x00";
    let value = plain::load(bytes).unwrap();
    assert_eq!(get(&value, "__type").as_string().as_deref(), Some("user_marshal"));
    assert_eq!(
        get(&get(&value, "__value"), "__class").as_string().as_deref(),
        Some("Bar")
    );
    assert_eq!(plain::dump(value).unwrap(), bytes);
}

#[wasm_bindgen_test]
fn a_name_that_is_not_utf8_round_trips() {
    let bytes = b"\x04\x08:\x07\xff\xfe";
    let value = plain::load(bytes).unwrap();
    assert_eq!(plain::dump(value).unwrap(), bytes);
}

#[wasm_bindgen_test]
fn nesting_up_to_the_limit_fits_in_the_wasm_stack() {
    let depth = 250;
    let mut bytes = b"\x04\x08".to_vec();
    for _ in 0..depth {
        bytes.extend_from_slice(b"[\x06");
    }
    bytes.push(b'0');
    let value = plain::load(&bytes).unwrap();
    assert_eq!(plain::dump(value).unwrap(), bytes);
    // one past the limit is an error, not a trap
    let mut too_deep = b"\x04\x08".to_vec();
    for _ in 0..300 {
        too_deep.extend_from_slice(b"[\x06");
    }
    too_deep.push(b'0');
    assert!(plain::load(&too_deep).is_err());
}

#[wasm_bindgen_test]
fn nil_is_null_and_survives_json() {
    // `{ default => nil }` holding nothing, a Hash whose default is `nil`.
    let bytes = b"\x04\x08}\x000";
    assert!(plain::load(b"\x04\x080").unwrap().is_null());
    let value = plain::load(bytes).unwrap();
    assert!(get(&value, "__default").is_null());
    let text = JSON::stringify(&value).unwrap();
    let back = JSON::parse(&String::from(text)).unwrap();
    assert_eq!(plain::dump(back).unwrap(), bytes);
}

#[wasm_bindgen_test]
fn buffered_envelopes_nested_to_the_limit_fit_in_the_wasm_stack() {
    // `__type` last on every level, so each one is buffered and replayed.
    let depth = 255;
    let json = format!(
        "{}0{}",
        r#"{"__value":["#.repeat(depth),
        r#"],"__type":"array"}"#.repeat(depth)
    );
    let mut bytes = b"\x04\x08".to_vec();
    for _ in 0..depth {
        bytes.extend_from_slice(b"[\x06");
    }
    bytes.extend_from_slice(b"i\x00");
    assert_eq!(plain::dump(JSON::parse(&json).unwrap()).unwrap(), bytes);
}

#[wasm_bindgen_test]
fn a_version_decides_what_loads_and_what_is_written() {
    // `extend` on nil: every Ruby loads it, plain `load` does not.
    let bytes = b"\x04\x08e:\x08Ext0";
    assert!(plain::load(bytes).is_err());
    assert!(marshal_rs_wasm::load(bytes, Some("4.0".into())).is_ok());
    assert_eq!(
        marshal_rs_wasm::load_many(bytes, Some("1.8.7".into())).unwrap().len(),
        1
    );

    let value = plain::load(b"\x04\x08I\"\x07\xc3\xa9\x06:\x06ET").unwrap();
    let old = marshal_rs_wasm::dump(value.clone(), Some("1.8.7".into()), None).unwrap();
    assert_eq!(old, b"\x04\x08\"\x07\xc3\xa9");
    let back = marshal_rs_wasm::load(&old, Some("1.8.7".into())).unwrap();
    let new = marshal_rs_wasm::dump_many(vec![back.clone()], Some("4.0".into()), Some("UTF-8".into())).unwrap();
    assert_eq!(new, plain::dump(value).unwrap());
    // An empty encoding string leaves untagged non-ASCII bytes untagged, like `None`.
    let untagged = marshal_rs_wasm::dump(back, Some("4.0".into()), Some(String::new())).unwrap();
    assert_eq!(untagged, old);

    let error = marshal_rs_wasm::load(b"\x04\x080", Some("2.0".into())).unwrap_err();
    assert_eq!(get(&error, "code").as_string().as_deref(), Some("unknown_version"));
    let empty_symbol = plain::load(b"\x04\x08:\x00").unwrap();
    let error = marshal_rs_wasm::dump(empty_symbol, Some("1.8.1".into()), None).unwrap_err();
    assert_eq!(get(&error, "code").as_string().as_deref(), Some("unconvertible"));
}

#[wasm_bindgen_test]
fn token_reader_and_writer_round_trip_and_check_errors() {
    let mut writer = marshal_rs_wasm::TokenWriter::new();
    writer.header();
    writer.array_header(2).unwrap();
    writer.fixnum(1);
    writer.symbol(b"a").unwrap();
    assert!(writer.array_header(0x8000_0000).is_err());
    let bytes = writer.finish();
    assert_eq!(bytes, b"\x04\x08[\x07i\x06:\x06a");

    let mut reader = marshal_rs_wasm::TokenReader::new(bytes).unwrap();
    let arr = reader.next().unwrap();
    assert_eq!(get(&arr, "type").as_string().as_deref(), Some("array"));
    let num = reader.next().unwrap();
    assert_eq!(get(&num, "type").as_string().as_deref(), Some("fixnum"));
    let sym = reader.next().unwrap();
    assert_eq!(get(&sym, "type").as_string().as_deref(), Some("symbol"));

    let err1 = reader.next().unwrap_err();
    assert_eq!(get(&err1, "code").as_string().as_deref(), Some("unexpected_eof"));
    let err2 = reader.next().unwrap_err();
    assert_eq!(get(&err2, "code").as_string().as_deref(), Some("unexpected_eof"));
}

#[wasm_bindgen_test]
fn an_ivar_count_follows_the_value_it_wraps() {
    let mut reader = marshal_rs_wasm::TokenReader::new(b"\x04\x08I\"\x06a\x06:\x06ET".to_vec()).unwrap();
    let kind = |token: &JsValue| get(token, "type").as_string().unwrap();
    assert_eq!(kind(&reader.next().unwrap()), "ivar");
    assert_eq!(kind(&reader.next().unwrap()), "string");
    assert_eq!(reader.next_ivar_count().unwrap(), 1);
    assert_eq!(kind(&reader.next().unwrap()), "symbol");
    assert_eq!(kind(&reader.next().unwrap()), "true");
}

#[wasm_bindgen_test]
fn every_token_the_writer_writes_reads_back() {
    let mut writer = marshal_rs_wasm::TokenWriter::new();
    writer.header();
    writer.array_header(8).unwrap();
    writer.nil();
    writer.bool(true);
    writer.bignum(false, &[0, 0, 0, 0, 1]).unwrap();
    writer.float(b"1.5").unwrap();
    writer.string(b"a").unwrap();
    writer.regexp(b"a", 0).unwrap();
    writer.hash_header(0, false).unwrap();
    writer.object_link(1).unwrap();
    let mut reader = marshal_rs_wasm::TokenReader::new(writer.finish()).unwrap();
    for expected in [
        "array", "nil", "true", "bignum", "float", "string", "regexp", "hash", "link",
    ] {
        assert_eq!(
            get(&reader.next().unwrap(), "type").as_string().as_deref(),
            Some(expected)
        );
    }
}

#[wasm_bindgen_test]
fn a_regexp_source_may_be_base64_text() {
    let regexp = JSON::parse(r#"{"__type":"regexp","__value":["YWI=",0]}"#).unwrap();
    assert_eq!(plain::dump(regexp).unwrap(), b"\x04\x08/\x07ab\x00");
}
