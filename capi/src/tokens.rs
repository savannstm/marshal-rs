//! The token layer: pull one token at a time from a stream, and write tokens into a buffer you own.
//!
//! ```c
//! MrsReader* reader = mrs_reader_new(input, sizeof input, NULL);
//! MrsToken token;
//! bool ok = reader && mrs_reader_next(reader, &token);
//! mrs_reader_free(reader);
//! ```

use super::{MrsError, bytes_arg};
use alloc::boxed::Box;
use core::{ptr, slice};
use marshal_rs::{
    Reader, ResumableReader, Token,
    writer::{SliceSink, WriteError, Writer},
};

/// What an `MrsToken` is, and which of its fields are set.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MrsTokenKind {
    #[default]
    Nil = 0,
    True = 1,
    False = 2,
    /// `value`.
    Fixnum = 3,
    /// `negative`, and the little-endian magnitude in `data`.
    Bignum = 4,
    /// The float's text in `data`.
    Float = 5,
    /// `data`. Its encoding follows as instance variables when an `Ivar` preceded it.
    String = 6,
    /// `data`, with symbol links already resolved.
    Symbol = 7,
    /// `count` is the index of an earlier object.
    Link = 8,
    /// The source in `data`, and `options`.
    Regexp = 9,
    /// `name`.
    Class = 10,
    /// `name`.
    Module = 11,
    /// `name`.
    OldModule = 12,
    /// `count` values follow.
    Array = 13,
    /// `count` key/value pairs follow, then the default value if `has_default`.
    Hash = 14,
    /// `name`; `count` symbol/value pairs follow.
    Struct = 15,
    /// `name`; `count` symbol/value pairs follow.
    Object = 16,
    /// `name` and the `_dump` bytes in `data`. Nothing follows.
    UserDefined = 17,
    /// `name`; one value follows.
    UserMarshal = 18,
    /// `name`; one value follows.
    Data = 19,
    /// `name`; one value follows.
    UserClass = 20,
    /// The module's `name`; the extended value follows.
    Extended = 21,
    /// One value follows. Once it is read whole, call `mrs_reader_next_ivar_count`.
    Ivar = 22,
}

/// One token. `name` and `data` borrow from the reader's input and are `NULL` when unused.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MrsToken {
    pub kind: MrsTokenKind,
    pub value: i32,
    pub count: u32,
    pub negative: bool,
    pub has_default: bool,
    pub options: u8,
    pub name: *const u8,
    pub name_len: usize,
    pub data: *const u8,
    pub data_len: usize,
}

impl MrsToken {
    const fn new(kind: MrsTokenKind) -> Self {
        Self {
            kind,
            value: 0,
            count: 0,
            negative: false,
            has_default: false,
            options: 0,
            name: ptr::null(),
            name_len: 0,
            data: ptr::null(),
            data_len: 0,
        }
    }

    const fn name(mut self, name: &[u8]) -> Self {
        self.name = name.as_ptr();
        self.name_len = name.len();
        self
    }

    const fn data(mut self, data: &[u8]) -> Self {
        self.data = data.as_ptr();
        self.data_len = data.len();
        self
    }

    const fn count(mut self, count: u32) -> Self {
        self.count = count;
        self
    }
}

impl From<Token<'_>> for MrsToken {
    fn from(token: Token<'_>) -> Self {
        use MrsTokenKind as Kind;
        match token {
            Token::Nil => Self::new(Kind::Nil),
            Token::True => Self::new(Kind::True),
            Token::False => Self::new(Kind::False),
            Token::Fixnum(value) => Self {
                value,
                ..Self::new(Kind::Fixnum)
            },
            Token::Bignum { negative, magnitude_le } => Self {
                negative,
                ..Self::new(Kind::Bignum).data(magnitude_le)
            },
            Token::Float(text) => Self::new(Kind::Float).data(text),
            Token::Str(bytes) => Self::new(Kind::String).data(bytes),
            Token::Symbol(bytes) => Self::new(Kind::Symbol).data(bytes),
            Token::Link(index) => Self::new(Kind::Link).count(index),
            Token::Regexp { source, options } => Self {
                options,
                ..Self::new(Kind::Regexp).data(source)
            },
            Token::Class(name) => Self::new(Kind::Class).name(name),
            Token::Module(name) => Self::new(Kind::Module).name(name),
            Token::OldModule(name) => Self::new(Kind::OldModule).name(name),
            Token::BeginArray(len) => Self::new(Kind::Array).count(len),
            Token::BeginHash { len, has_default } => Self {
                has_default,
                ..Self::new(Kind::Hash).count(len)
            },
            Token::BeginStruct { class, len } => Self::new(Kind::Struct).name(class).count(len),
            Token::BeginObject { class, len } => Self::new(Kind::Object).name(class).count(len),
            Token::UserDefined { class, data } => Self::new(Kind::UserDefined).name(class).data(data),
            Token::BeginUserMarshal { class } => Self::new(Kind::UserMarshal).name(class),
            Token::BeginData { class } => Self::new(Kind::Data).name(class),
            Token::BeginUClass { class } => Self::new(Kind::UserClass).name(class),
            Token::BeginExtended { module } => Self::new(Kind::Extended).name(module),
            Token::BeginIvar => Self::new(Kind::Ivar),
        }
    }
}

/// A pull reader over a stream in the caller's memory. It keeps no values, only the symbols seen.
pub struct MrsReader {
    buf: *const u8,
    len: usize,
    inner: ResumableReader,
}

impl MrsReader {
    /// Runs one read from where the last one ended. A failed reader stays failed.
    fn read<T>(&mut self, read: impl FnOnce(&mut Reader<'_, '_>) -> Result<T, marshal_rs::ReadError>) -> Option<T> {
        // SAFETY: `mrs_reader_new` validated `(buf, len)` and the caller keeps it alive and unchanged.
        let buf = unsafe { bytes_arg(self.buf, self.len) }?;
        self.inner.step(buf, read).ok()
    }
}

/// Starts reading `buf`, which must outlive the reader and stay unchanged. Returns `NULL`, with the
/// reason in `out_error` if it is not `NULL`, unless `buf` starts with a Marshal header.
///
/// # Safety
///
/// `buf` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_reader_new(buf: *const u8, len: usize, out_error: *mut MrsError) -> *mut MrsReader {
    // SAFETY: caller contract; `load_bytes_arg` rejects `NULL` with `len > 0` and `len > MAX_LEN`.
    let started = unsafe { crate::load_bytes_arg(buf, len) }.and_then(|bytes| ResumableReader::new(bytes, None));
    let (reader, error) = match started {
        Ok(inner) => (Box::into_raw(Box::new(MrsReader { buf, len, inner })), MrsError::Ok),
        Err(error) => (ptr::null_mut(), error.into()),
    };
    unsafe { crate::put(out_error, error) };
    reader
}

/// Releases a reader. `NULL` is a no-op.
///
/// # Safety
///
/// `reader` must have come from `mrs_reader_new` and not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_reader_free(reader: *mut MrsReader) {
    if !reader.is_null() {
        drop(unsafe { Box::from_raw(reader) });
    }
}

/// Reads the next token into `out` and returns `true`. There is no end-of-stream token: the caller
/// counts the values each container announces. Returns `false` on a bad stream or a `NULL` argument.
///
/// # Safety
///
/// `reader` must be `NULL` or live, and `out` `NULL` or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_reader_next(reader: *mut MrsReader, out: *mut MrsToken) -> bool {
    let (Some(reader), false) = (unsafe { reader.as_mut() }, out.is_null()) else {
        return false;
    };
    reader
        .read(|reader| reader.next().map(MrsToken::from))
        .map(|token| unsafe { out.write(token) })
        .is_some()
}

/// Reads how many instance-variable pairs follow the value an `Ivar` token wraps.
///
/// # Safety
///
/// `reader` must be `NULL` or live, and `out` `NULL` or writable.
#[unsafe(no_mangle)]
#[allow(clippy::redundant_closure_for_method_calls)]
pub unsafe extern "C" fn mrs_reader_next_ivar_count(reader: *mut MrsReader, out: *mut u32) -> bool {
    let (Some(reader), false) = (unsafe { reader.as_mut() }, out.is_null()) else {
        return false;
    };
    reader
        .read(|reader| reader.next_ivar_count())
        .map(|count| unsafe { out.write(count) })
        .is_some()
}

/// Why the last read returned `false`, or `MRS_ERROR_OK`.
///
/// # Safety
///
/// `reader` must be `NULL` or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_reader_error(reader: *const MrsReader) -> MrsError {
    unsafe { reader.as_ref() }
        .and_then(|reader| reader.inner.failed())
        .map_or(MrsError::Ok, MrsError::from)
}

/// Writes tokens into your buffer. Start it with `len` at `0`; the output is `data[0..len]`.
///
/// Each `mrs_write_*` returns `false`, leaving `len` as it was, when the token does not fit or an
/// argument is `NULL`. Symbol and object links are up to you, as in Marshal itself.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MrsWriter {
    pub data: *mut u8,
    pub capacity: usize,
    pub len: usize,
}

/// Appends what `write` emits, all of it or nothing.
unsafe fn emit(
    writer: *mut MrsWriter,
    write: impl FnOnce(&mut Writer<SliceSink<'_>>) -> Result<(), WriteError>,
) -> bool {
    // SAFETY: the callers' contract: `writer` is `NULL` or live, with `capacity` writable bytes at `data`.
    let Some(writer) = (unsafe { writer.as_mut() }) else {
        return false;
    };
    if writer.data.is_null() || writer.len > writer.capacity || writer.capacity > isize::MAX as usize {
        return false;
    }
    let free = unsafe { slice::from_raw_parts_mut(writer.data.add(writer.len), writer.capacity - writer.len) };
    let mut out = Writer::new(SliceSink::new(free));
    if write(&mut out).is_err() {
        return false;
    }
    writer.len += out.into_inner().written().len();
    true
}

/// The two-byte stream header.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
#[allow(clippy::redundant_closure_for_method_calls)]
pub unsafe extern "C" fn mrs_write_header(writer: *mut MrsWriter) -> bool {
    unsafe { emit(writer, |out| out.write_header()) }
}

/// One raw byte, such as the type tag of a construct with no function of its own.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_byte(writer: *mut MrsWriter, byte: u8) -> bool {
    unsafe { emit(writer, |out| out.write_byte(byte)) }
}

/// A length or count, as a packed integer.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_len(writer: *mut MrsWriter, len: u32) -> bool {
    if !marshal_rs::wire::fits_len(len as usize) {
        return false;
    }
    unsafe { emit(writer, |out| out.write_len(len)) }
}

/// `nil`.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
#[allow(clippy::redundant_closure_for_method_calls)]
pub unsafe extern "C" fn mrs_write_nil(writer: *mut MrsWriter) -> bool {
    unsafe { emit(writer, |out| out.write_nil()) }
}

/// `true` or `false`.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_bool(writer: *mut MrsWriter, value: bool) -> bool {
    unsafe { emit(writer, |out| out.write_bool(value)) }
}

/// A small integer.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_fixnum(writer: *mut MrsWriter, value: i32) -> bool {
    unsafe { emit(writer, |out| out.write_fixnum(value)) }
}

/// A big integer from its little-endian magnitude.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_bignum(
    writer: *mut MrsWriter,
    negative: bool,
    magnitude: *const u8,
    len: usize,
) -> bool {
    let Some(bytes) = (unsafe { bytes_arg(magnitude, len) }) else {
        return false;
    };
    unsafe { emit(writer, |out| out.write_bignum(negative, bytes)) }
}

/// A float from its Marshal text, such as `1.5` or `inf`.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_float(writer: *mut MrsWriter, text: *const u8, len: usize) -> bool {
    let Some(bytes) = (unsafe { bytes_arg(text, len) }) else {
        return false;
    };
    unsafe { emit(writer, |out| out.write_float(bytes)) }
}

/// A string's bytes, with no encoding.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_string(writer: *mut MrsWriter, data: *const u8, len: usize) -> bool {
    let Some(bytes) = (unsafe { bytes_arg(data, len) }) else {
        return false;
    };
    unsafe { emit(writer, |out| out.write_string_bytes(bytes)) }
}

/// A regexp's source and `MRS_REGEXP_*` options.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_regexp(writer: *mut MrsWriter, source: *const u8, len: usize, options: u8) -> bool {
    let Some(bytes) = (unsafe { bytes_arg(source, len) }) else {
        return false;
    };
    unsafe { emit(writer, |out| out.write_regexp(bytes, options)) }
}

/// A symbol seen for the first time.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_symbol(writer: *mut MrsWriter, name: *const u8, len: usize) -> bool {
    let Some(bytes) = (unsafe { bytes_arg(name, len) }) else {
        return false;
    };
    unsafe { emit(writer, |out| out.write_symbol_new(bytes)) }
}

/// A repeat of the symbol at `index` in order of first appearance.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_symbol_link(writer: *mut MrsWriter, index: u32) -> bool {
    if !marshal_rs::wire::fits_len(index as usize) {
        return false;
    }
    unsafe { emit(writer, |out| out.write_symbol_link(index)) }
}

/// A repeat of the object at `index`.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_object_link(writer: *mut MrsWriter, index: u32) -> bool {
    if !marshal_rs::wire::fits_len(index as usize) {
        return false;
    }
    unsafe { emit(writer, |out| out.write_object_link(index)) }
}

/// The start of an array of `len` values.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_array_header(writer: *mut MrsWriter, len: u32) -> bool {
    if !marshal_rs::wire::fits_len(len as usize) {
        return false;
    }
    unsafe { emit(writer, |out| out.write_array_header(len)) }
}

/// The start of a hash of `len` pairs, followed by its default value if `has_default`.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_hash_header(writer: *mut MrsWriter, len: u32, has_default: bool) -> bool {
    if !marshal_rs::wire::fits_len(len as usize) {
        return false;
    }
    unsafe { emit(writer, |out| out.write_hash_header(len, has_default)) }
}

/// A class reference (`c`) with its path.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_class(writer: *mut MrsWriter, path: *const u8, len: usize) -> bool {
    let Some(bytes) = (unsafe { bytes_arg(path, len) }) else {
        return false;
    };
    unsafe { emit(writer, |out| out.write_class_name(bytes)) }
}

/// A module reference with its path; `old` writes the legacy tag.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`, and every byte
/// pointer argument must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mrs_write_module(writer: *mut MrsWriter, path: *const u8, len: usize, old: bool) -> bool {
    let Some(bytes) = (unsafe { bytes_arg(path, len) }) else {
        return false;
    };
    unsafe { emit(writer, |out| out.write_module_name(bytes, old)) }
}

/// The `I` tag that wraps a value followed by its instance variables.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`.
#[unsafe(no_mangle)]
#[allow(clippy::redundant_closure_for_method_calls)]
pub unsafe extern "C" fn mrs_write_ivar_wrap_tag(writer: *mut MrsWriter) -> bool {
    unsafe { emit(writer, |out| out.write_ivar_wrap_tag()) }
}

/// The `e` tag that precedes an `extend`ed module's name.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`.
#[unsafe(no_mangle)]
#[allow(clippy::redundant_closure_for_method_calls)]
pub unsafe extern "C" fn mrs_write_extended_tag(writer: *mut MrsWriter) -> bool {
    unsafe { emit(writer, |out| out.write_extended_tag()) }
}

/// The `C` tag that precedes a built-in subclass's name.
///
/// # Safety
///
/// `writer` must be `NULL` or live with `capacity` writable bytes at `data`.
#[unsafe(no_mangle)]
#[allow(clippy::redundant_closure_for_method_calls)]
pub unsafe extern "C" fn mrs_write_uclass_tag(writer: *mut MrsWriter) -> bool {
    unsafe { emit(writer, |out| out.write_uclass_tag()) }
}
