//! Arrays use a tagged object with `__type` and `__value`.
//!
//! ```js
//! const array = api.load(Uint8Array.of(4, 8, 91, 6, 105, 6));
//! array.__value[0] = 42;
//! const saved = api.dump(array);
//! ```
#![allow(
    clippy::cast_precision_loss,
    clippy::missing_const_for_fn,
    clippy::needless_pass_by_value
)]

use js_sys::Reflect;
use marshal_rs::{
    Arena, ReadError, RubyVersion,
    ser::{BinaryMode, Envelope},
};
use serde::Serialize;
use wasm_bindgen::prelude::*;

mod tokens;
pub use tokens::*;

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
/** A Marshal value: `nil`, a boolean and a fixnum are bare JS values, everything else an envelope. */
export type MarshalValue = null | boolean | number | MarshalEnvelope;

/** A name: a string, or its bytes when they are not valid UTF-8 (Ruby 1.8 allowed any). A name whose
 * encoding tag is not the default one is `{ __name, __encoding }` instead. */
export type MarshalName = string | Uint8Array | { __name: string | Uint8Array; __encoding: string | Uint8Array };

/** A tagged Marshal value. Omit optional fields instead of setting them to `undefined`. */
export interface MarshalEnvelope {
    __type:
        | "bignum" | "float" | "bytes" | "str" | "symbol" | "regexp" | "array" | "hash"
        | "struct" | "object" | "class" | "module" | "user_marshal" | "data";
    __class?: MarshalName;
    __flags?: ("old_module" | "user_class" | "user_defined" | "identity")[];
    __extensions?: MarshalName[];
    __ivars?: [MarshalName, MarshalValue][];
    __encoding?: string | Uint8Array;
    /** Input only: on a text `__value` (`str`, `float`, `symbol`, `class`, `module`), says the text is base64 of binary bytes.
     * `load` never sets it: binary text comes back as a `Uint8Array`. */
    __base64?: boolean;
    /** Payload by `__type`; `bytes` and binary regexp sources are `Uint8Array`s. `dump` also takes a regexp source as
     * base64 text. */
    __value?: string | Uint8Array | MarshalValue | MarshalValue[] | [MarshalValue, MarshalValue][] | [string | Uint8Array, number];
    __members?: [MarshalName, MarshalValue][];
    __default?: MarshalValue;
    /** On a `float`: the mantissa bytes Ruby 1.9.2 and earlier add after its text. Omitted when there are none. */
    mantissa?: number[];
}

/** A Ruby whose conventions the functions can follow, as their `version` argument. */
export type RubyVersion = "1.8.1" | "1.8.7" | "1.9.2" | "1.9.3" | "2.7" | "3.3" | "3.4" | "4.0";

/** What `load`, `loadMany` and `dump` throw. */
export interface MarshalError extends Error {
    /** `unexpected_eof`, `invalid_header`, `invalid_tag`, `symbol_table_full`, `unknown_symbol_link`,
     * `unknown_object_link`, `length_overflow`, `negative_length`, `trailing_data`, `empty_name`, `unsupported`,
     * `unknown_version`, `invalid_envelope` when `dump` is given something that is not an envelope, or
     * `unconvertible` when the target Ruby cannot load the value, or `unserializable` when `load` reads a valid stream
     * that has no JS form: a value that refers back to itself, nesting over 256 levels, or a document far larger than
     * the stream (use `TokenReader` for such files). */
    code: string;
    /** Byte offset into the failing stream, for `unexpected_eof`, `invalid_tag`, `trailing_data`, `empty_name` and `negative_length`. */
    offset?: number;
}
"#;

/// An `Error` carrying a machine-readable `code` and, where there is one, the byte `offset`.
fn marshal_error(code: &str, offset: Option<usize>, message: &str) -> JsValue {
    let error = js_sys::Error::new(message);
    // Setting a property on a fresh `Error` cannot fail.
    let _ = Reflect::set(&error, &"code".into(), &code.into());
    if let Some(offset) = offset {
        let _ = Reflect::set(&error, &"offset".into(), &JsValue::from_f64(offset as f64));
    }
    error.into()
}

fn read_error(error: &ReadError) -> JsValue {
    marshal_error(error.code(), error.offset(), &error.to_string())
}

fn envelope_error(error: impl core::fmt::Display) -> JsValue {
    marshal_error("invalid_envelope", None, &error.to_string())
}

/// Serializes `arena` to JS: plain objects (not `Map`s) for envelopes, `Uint8Array`s for binary payloads.
fn to_js(arena: &Arena<'_>) -> Result<JsValue, JsValue> {
    // Plain objects, not `Map`s, so consumers can write `value.__type`; `nil` as `null`, not `undefined`.
    let serializer = serde_wasm_bindgen::Serializer::new()
        .serialize_maps_as_objects(true)
        .serialize_missing_as_null(true);
    Envelope {
        arena,
        binary: BinaryMode::Bytes,
    }
    .serialize(&serializer)
    .map_err(|error| marshal_error("unserializable", None, &error.to_string()))
}

fn from_js(value: JsValue) -> Result<Arena<'static>, JsValue> {
    serde_wasm_bindgen::from_value(value).map_err(envelope_error)
}

fn ruby_version(name: &str) -> Result<RubyVersion, JsValue> {
    RubyVersion::from_name(name).ok_or_else(|| {
        let message = format!("unknown Ruby version {name:?}");
        marshal_error("unknown_version", None, &message)
    })
}

/// Parses a Marshal byte stream into its JSON-shaped envelope (see [`marshal_rs::ser`]). With a `version`, reads it
/// as that Ruby does (see [`marshal_rs::load_as`]).
///
/// # Errors
///
/// Throws a `MarshalError` if `bytes` isn't exactly one well-formed Marshal 4.8 stream, or one `version` refuses.
#[wasm_bindgen(unchecked_return_type = "MarshalValue")]
pub fn load(bytes: &[u8], version: Option<String>) -> Result<JsValue, JsValue> {
    let arena = match version {
        Some(version) => marshal_rs::load_as(bytes, ruby_version(&version)?),
        None => marshal_rs::load(bytes),
    };
    to_js(&arena.map_err(|error| read_error(&error))?)
}

/// Parses every Marshal stream concatenated in `bytes` - such as an RPG Maker save file - into an
/// array of envelopes. `version` is as in `load`.
///
/// # Errors
///
/// Throws a `MarshalError` if any of the streams isn't well formed, or is one `version` refuses.
#[wasm_bindgen(js_name = loadMany, unchecked_return_type = "MarshalValue[]")]
pub fn load_many(bytes: &[u8], version: Option<String>) -> Result<Vec<JsValue>, JsValue> {
    let arenas = match version {
        Some(version) => marshal_rs::load_many_as(bytes, ruby_version(&version)?),
        None => marshal_rs::load_many(bytes),
    };
    arenas.map_err(|error| read_error(&error))?.iter().map(to_js).collect()
}

/// Appends to `out` the Marshal bytes of an envelope, rewritten for `target` if there is one.
fn marshal(
    value: JsValue,
    target: Option<RubyVersion>,
    encoding: Option<&str>,
    out: &mut Vec<u8>,
) -> Result<(), JsValue> {
    let mut arena = from_js(value)?;
    if let Some(target) = target {
        arena
            .convert_to(target, encoding.filter(|s| !s.is_empty()).map(str::as_bytes))
            .map_err(|error| marshal_error("unconvertible", None, &error.to_string()))?;
    }
    marshal_rs::dump::dump_into(&arena, out);
    Ok(())
}

/// Serializes a JSON-shaped envelope value (see [`marshal_rs::ser`]) back to Marshal bytes.
///
/// With a `version`, writes what that Ruby writes (see [`marshal_rs::Arena::convert_to`]; the envelope is read as
/// Ruby 4.0 data), giving untagged strings and non-ASCII names the `encoding`, if there is one.
///
/// # Errors
///
/// Throws a `MarshalError` if `value` isn't shaped like a `marshal-rs` envelope (`invalid_envelope`), or `version`
/// cannot load it (`unconvertible`).
#[wasm_bindgen]
pub fn dump(
    #[wasm_bindgen(unchecked_param_type = "MarshalValue")] value: JsValue,
    version: Option<String>,
    encoding: Option<String>,
) -> Result<Vec<u8>, JsValue> {
    let target = version.as_deref().map(ruby_version).transpose()?;
    let mut out = Vec::new();
    marshal(value, target, encoding.as_deref(), &mut out)?;
    Ok(out)
}

/// Serializes envelopes back to Marshal bytes and concatenates them: the inverse of `loadMany`. `version` and
/// `encoding` are as in `dump`.
///
/// # Errors
///
/// As `dump`, for any of the values.
#[wasm_bindgen(js_name = dumpMany)]
pub fn dump_many(
    #[wasm_bindgen(unchecked_param_type = "MarshalValue[]")] values: Vec<JsValue>,
    version: Option<String>,
    encoding: Option<String>,
) -> Result<Vec<u8>, JsValue> {
    let target = version.as_deref().map(ruby_version).transpose()?;
    let mut out = Vec::new();
    for value in values {
        marshal(value, target, encoding.as_deref(), &mut out)?;
    }
    Ok(out)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{RubyVersion, ruby_version};

    #[test]
    fn maps_binding_version_strings_to_ruby_versions() {
        assert!(matches!(ruby_version("1.8.1"), Ok(RubyVersion::V1_8_1)));
        assert!(matches!(ruby_version("1.9.2"), Ok(RubyVersion::V1_9_2)));
        assert!(matches!(ruby_version("4.0"), Ok(RubyVersion::V4_0)));
    }
}
