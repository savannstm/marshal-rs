//! The token layer: pull one token at a time from a stream, and write tokens back.
//!
//! ```js
//! const reader = new api.TokenReader(Uint8Array.of(4, 8, 105, 6));
//! console.log(reader.next());
//! reader.free();
//! ```

use crate::read_error;
use js_sys::{Object, Reflect, Uint8Array};
use marshal_rs::{Reader, ResumableReader, Token, writer::Writer};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const TOKEN_TYPES: &str = r#"
/** One token of a stream. Containers are followed by the values they announce. */
export type MarshalToken =
  | { type: "nil" | "true" | "false" | "ivar" }
  | { type: "fixnum"; value: number }
  | { type: "bignum"; negative: boolean; magnitude: Uint8Array }
  | { type: "float" | "string" | "symbol"; data: Uint8Array }
  | { type: "link"; index: number }
  | { type: "regexp"; data: Uint8Array; options: number }
  | { type: "class" | "module" | "oldModule"; name: Uint8Array }
  | { type: "userMarshal" | "data" | "userClass" | "extended"; name: Uint8Array }
  | { type: "userDefined"; name: Uint8Array; data: Uint8Array }
  | { type: "array"; length: number }
  | { type: "hash"; length: number; hasDefault: boolean }
  | { type: "struct" | "object"; name: Uint8Array; length: number };
"#;

fn object(kind: &str, fields: &[(&str, JsValue)]) -> JsValue {
    let object = Object::new();
    // Setting a property on an object that was just created cannot throw.
    Reflect::set(&object, &"type".into(), &kind.into()).ok();
    for (name, value) in fields {
        Reflect::set(&object, &(*name).into(), value).ok();
    }
    object.into()
}

fn bytes(value: &[u8]) -> JsValue {
    Uint8Array::from(value).into()
}

fn token_object(token: Token<'_>) -> JsValue {
    match token {
        Token::Nil => object("nil", &[]),
        Token::True => object("true", &[]),
        Token::False => object("false", &[]),
        Token::Fixnum(value) => object("fixnum", &[("value", value.into())]),
        Token::Bignum { negative, magnitude_le } => object(
            "bignum",
            &[("negative", negative.into()), ("magnitude", bytes(magnitude_le))],
        ),
        Token::Float(text) => object("float", &[("data", bytes(text))]),
        Token::Str(data) => object("string", &[("data", bytes(data))]),
        Token::Symbol(data) => object("symbol", &[("data", bytes(data))]),
        Token::Link(index) => object("link", &[("index", index.into())]),
        Token::Regexp { source, options } => object("regexp", &[("data", bytes(source)), ("options", options.into())]),
        Token::Class(name) => object("class", &[("name", bytes(name))]),
        Token::Module(name) => object("module", &[("name", bytes(name))]),
        Token::OldModule(name) => object("oldModule", &[("name", bytes(name))]),
        Token::BeginArray(len) => object("array", &[("length", len.into())]),
        Token::BeginHash { len, has_default } => {
            object("hash", &[("length", len.into()), ("hasDefault", has_default.into())])
        }
        Token::BeginStruct { class, len } => object("struct", &[("name", bytes(class)), ("length", len.into())]),
        Token::BeginObject { class, len } => object("object", &[("name", bytes(class)), ("length", len.into())]),
        Token::UserDefined { class, data } => object("userDefined", &[("name", bytes(class)), ("data", bytes(data))]),
        Token::BeginUserMarshal { class } => object("userMarshal", &[("name", bytes(class))]),
        Token::BeginData { class } => object("data", &[("name", bytes(class))]),
        Token::BeginUClass { class } => object("userClass", &[("name", bytes(class))]),
        Token::BeginExtended { module } => object("extended", &[("name", bytes(module))]),
        Token::BeginIvar => object("ivar", &[]),
    }
}

/// A pull reader over a copy of a stream. It keeps no values, only the symbols seen.
#[wasm_bindgen]
pub struct TokenReader {
    buf: Vec<u8>,
    inner: ResumableReader,
}

impl TokenReader {
    fn read<T>(
        &mut self,
        read: impl FnOnce(&mut Reader<'_, '_>) -> Result<T, marshal_rs::ReadError>,
    ) -> Result<T, JsValue> {
        self.inner.step(&self.buf, read).map_err(|error| read_error(&error))
    }
}

#[wasm_bindgen]
impl TokenReader {
    /// # Errors
    ///
    /// Throws a `MarshalError` unless `bytes` starts with a Marshal header.
    #[wasm_bindgen(constructor)]
    pub fn new(buf: Vec<u8>) -> Result<Self, JsValue> {
        let inner = ResumableReader::new(&buf, None).map_err(|error| read_error(&error))?;
        Ok(Self { buf, inner })
    }

    /// The next token. There is no end-of-stream token: the caller counts the values each container
    /// announces.
    ///
    /// # Errors
    ///
    /// Throws a `MarshalError` on a bad stream.
    #[wasm_bindgen(unchecked_return_type = "MarshalToken")]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<JsValue, JsValue> {
        self.read(|reader| reader.next().map(token_object))
    }

    /// How many instance-variable pairs follow the value an `ivar` token wraps.
    ///
    /// # Errors
    ///
    /// Throws a `MarshalError` on a bad stream.
    #[wasm_bindgen(js_name = nextIvarCount)]
    #[allow(clippy::redundant_closure_for_method_calls)]
    pub fn next_ivar_count(&mut self) -> Result<u32, JsValue> {
        self.read(|reader| reader.next_ivar_count())
    }
}

/// Writes tokens one at a time. Symbol and object links are up to the caller, as in Marshal itself.
#[wasm_bindgen]
pub struct TokenWriter {
    writer: Writer<Vec<u8>>,
}

#[wasm_bindgen]
impl TokenWriter {
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self {
            writer: Writer::new(Vec::new()),
        }
    }

    /// What has been written. The writer is used up.
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        self.writer.into_inner()
    }
}

impl Default for TokenWriter {
    fn default() -> Self {
        Self::new()
    }
}

fn check_u32_len(len: u32) -> Result<u32, JsValue> {
    if !marshal_rs::wire::fits_len(len as usize) {
        return Err(crate::marshal_error("length_overflow", None, "length exceeds i32::MAX"));
    }
    Ok(len)
}

fn check_slice(bytes: &[u8]) -> Result<(), JsValue> {
    if !marshal_rs::wire::fits_len(bytes.len()) {
        return Err(crate::marshal_error("length_overflow", None, "length exceeds i32::MAX"));
    }
    Ok(())
}

macro_rules! write_fn {
    ($($(#[$meta:meta])* $name:ident as $js:ident($($arg:ident: $ty:ty),*) => $method:ident;)*) => {
        #[wasm_bindgen]
        impl TokenWriter {
            $(
                $(#[$meta])*
                #[wasm_bindgen(js_name = $js)]
                pub fn $name(&mut self, $($arg: $ty),*) {
                    // Writing to a `Vec` cannot fail.
                    let Ok(()) = self.writer.$method($($arg),*);
                }
            )*
        }
    };
}

write_fn! {
    /// The `I` tag that wraps a value followed by its instance variables.
    ivar_wrap as writeIvarWrapTag() => write_ivar_wrap_tag;
    /// The `e` tag that precedes an `extend`ed module's name.
    extended as writeExtendedTag() => write_extended_tag;
    /// The `C` tag that precedes a built-in subclass's name.
    uclass as writeUClassTag() => write_uclass_tag;
    /// The two-byte stream header.
    header as writeHeader() => write_header;
    /// One raw byte, such as the type tag of a construct with no method of its own.
    byte as writeByte(value: u8) => write_byte;
    /// `nil`.
    nil as writeNil() => write_nil;
    /// `true` or `false`.
    bool as writeBool(value: bool) => write_bool;
    /// A small integer.
    fixnum as writeFixnum(value: i32) => write_fixnum;
}

/// `write_fn!` for a method that takes a byte slice (`$data`, one of its arguments), which a length above `i32::MAX`
/// would not fit.
macro_rules! write_bytes_fn {
    ($($(#[$meta:meta])* $name:ident as $js:ident($($arg:ident: $ty:ty),*) checks $data:ident => $method:ident;)*) => {
        #[wasm_bindgen]
        impl TokenWriter {
            $(
                $(#[$meta])*
                ///
                /// # Errors
                ///
                /// Throws a `MarshalError` (`length_overflow`) if the bytes are longer than `0x7fff_ffff`.
                #[wasm_bindgen(js_name = $js)]
                pub fn $name(&mut self, $($arg: $ty),*) -> Result<(), JsValue> {
                    check_slice($data)?;
                    // Writing to a `Vec` cannot fail.
                    let Ok(()) = self.writer.$method($($arg),*);
                    Ok(())
                }
            )*
        }
    };
}

write_bytes_fn! {
    /// A float from its Marshal text.
    float as writeFloat(text: &[u8]) checks text => write_float;
    /// A string's bytes, with no encoding.
    string as writeString(data: &[u8]) checks data => write_string_bytes;
    /// A symbol seen for the first time.
    symbol as writeSymbol(name: &[u8]) checks name => write_symbol_new;
    /// A class reference, by path.
    class as writeClass(path: &[u8]) checks path => write_class_name;
    /// A big integer from its little-endian magnitude.
    bignum as writeBignum(negative: bool, magnitude: &[u8]) checks magnitude => write_bignum;
    /// A module reference, by path; `old` writes the legacy tag.
    module as writeModule(path: &[u8], old: bool) checks path => write_module_name;
    /// A regexp's source and options.
    regexp as writeRegexp(source: &[u8], options: u8) checks source => write_regexp;
}

#[wasm_bindgen]
impl TokenWriter {
    /// A length or count, as a packed integer.
    ///
    /// # Errors
    ///
    /// Throws a `MarshalError` (`length_overflow`) if `value > 0x7fff_ffff`.
    #[wasm_bindgen(js_name = writeLength)]
    pub fn len(&mut self, value: u32) -> Result<(), JsValue> {
        let Ok(()) = self.writer.write_len(check_u32_len(value)?);
        Ok(())
    }

    /// A repeat of the symbol at `index` in order of first appearance.
    ///
    /// # Errors
    ///
    /// Throws a `MarshalError` (`length_overflow`) if `index > 0x7fff_ffff`.
    #[wasm_bindgen(js_name = writeSymbolLink)]
    pub fn symbol_link(&mut self, index: u32) -> Result<(), JsValue> {
        let Ok(()) = self.writer.write_symbol_link(check_u32_len(index)?);
        Ok(())
    }

    /// A repeat of the object at `index`.
    ///
    /// # Errors
    ///
    /// Throws a `MarshalError` (`length_overflow`) if `index > 0x7fff_ffff`.
    #[wasm_bindgen(js_name = writeObjectLink)]
    pub fn object_link(&mut self, index: u32) -> Result<(), JsValue> {
        let Ok(()) = self.writer.write_object_link(check_u32_len(index)?);
        Ok(())
    }

    /// The start of an array of `length` values.
    ///
    /// # Errors
    ///
    /// Throws a `MarshalError` (`length_overflow`) if `length > 0x7fff_ffff`.
    #[wasm_bindgen(js_name = writeArrayHeader)]
    pub fn array_header(&mut self, length: u32) -> Result<(), JsValue> {
        let Ok(()) = self.writer.write_array_header(check_u32_len(length)?);
        Ok(())
    }

    /// The start of a hash of `length` pairs, followed by its default value if `has_default`.
    ///
    /// # Errors
    ///
    /// Throws a `MarshalError` (`length_overflow`) if `length > 0x7fff_ffff`.
    #[wasm_bindgen(js_name = writeHashHeader)]
    pub fn hash_header(&mut self, length: u32, has_default: bool) -> Result<(), JsValue> {
        let Ok(()) = self.writer.write_hash_header(check_u32_len(length)?, has_default);
        Ok(())
    }
}
