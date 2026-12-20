//! A stackless, pull-based Marshal tokenizer over a byte slice.
//!
//! Each [`Reader::next`] call yields one [`Token`]; the caller sequences nested values using their declared lengths.
//! An `Ivar` wrapper's pairs come after the wrapped value, so read the value first, then [`Reader::next_ivar_count`].
//!
//! ```
//! use marshal_rs::{FixedSymbolTable, Reader, Span, Token};
//!
//! let mut slots = [Span { offset: 0, len: 0 }; 8];
//! let mut symbols = FixedSymbolTable::new(&mut slots);
//! let mut reader = Reader::new(b"\x04\x08[\x07i\x06T", &mut symbols)?;
//! assert_eq!(reader.next()?, Token::BeginArray(2));
//! assert_eq!(reader.next()?, Token::Fixnum(1));
//! assert_eq!(reader.next()?, Token::True);
//! # Ok::<(), marshal_rs::ReadError>(())
//! ```

use crate::wire::{self, RubyVersion, Tag};
use core::fmt;

/// A byte span into the input buffer, used by [`SymbolTable`] implementations
/// to record where a symbol's bytes live without copying them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Span {
    pub offset: u32,
    pub len: u32,
}

/// Storage for the symbol table that `SymLink` back-references index into.
/// Implemented for a fixed slice ([`FixedSymbolTable`]) and, under `alloc`, for `Vec<Span>`.
pub trait SymbolTable {
    /// # Errors
    ///
    /// Returns a [`ReadError`] if the table has no room for the span.
    fn push(&mut self, span: Span) -> Result<u32, ReadError>;
    fn get(&self, idx: u32) -> Option<Span>;
}

/// A [`SymbolTable`] over a caller-provided slice. Returns [`ReadError::SymbolTableFull`] when it runs out.
pub struct FixedSymbolTable<'b> {
    slots: &'b mut [Span],
    len: usize,
}

impl<'b> FixedSymbolTable<'b> {
    #[must_use]
    pub const fn new(slots: &'b mut [Span]) -> Self {
        Self { slots, len: 0 }
    }
}

impl SymbolTable for FixedSymbolTable<'_> {
    #[inline]
    fn push(&mut self, span: Span) -> Result<u32, ReadError> {
        let Some(slot) = self.slots.get_mut(self.len) else {
            return Err(ReadError::SymbolTableFull);
        };
        *slot = span;
        self.len += 1;
        Ok((self.len - 1) as u32)
    }

    #[inline]
    fn get(&self, idx: u32) -> Option<Span> {
        self.slots.get(..self.len)?.get(idx as usize).copied()
    }
}

#[cfg(feature = "alloc")]
impl SymbolTable for alloc::vec::Vec<Span> {
    #[inline]
    fn push(&mut self, span: Span) -> Result<u32, ReadError> {
        let idx = self.len() as u32;
        Self::push(self, span);
        Ok(idx)
    }

    #[inline]
    // Plain `self.get` would resolve to this trait method (u32 index), so the slice is needed.
    // Stable clippy doesn't know this nightly lint, so `unknown_lints` covers that case.
    #[allow(unknown_lints, clippy::unnecessary_as_slice)]
    fn get(&self, idx: u32) -> Option<Span> {
        self.as_slice().get(idx as usize).copied()
    }
}

/// A single Marshal wire-format event, borrowing its byte payloads from the
/// buffer the [`Reader`] was constructed with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Token<'a> {
    Nil,
    True,
    False,
    Fixnum(i32),
    Bignum {
        negative: bool,
        magnitude_le: &'a [u8],
    },
    /// Original float text, verbatim (`"inf"`, `"-0.0"`, ...).
    Float(&'a [u8]),
    Str(&'a [u8]),
    /// A symbol's bytes - already resolved whether it was a fresh `Symbol`
    /// or a `SymLink` back-reference; the caller never sees link indices for
    /// symbols.
    Symbol(&'a [u8]),
    /// An object-link back-reference: an index into the caller's own
    /// positional value table (the `Reader` does not track object identity).
    Link(u32),
    Regexp {
        source: &'a [u8],
        options: u8,
    },
    Class(&'a [u8]),
    Module(&'a [u8]),
    OldModule(&'a [u8]),
    /// Followed by `len` values.
    BeginArray(u32),
    /// Followed by `len` key/value pairs, then one extra default-value token
    /// if `has_default`.
    BeginHash {
        len: u32,
        has_default: bool,
    },
    /// Followed by `len` (symbol, value) member pairs.
    BeginStruct {
        class: &'a [u8],
        len: u32,
    },
    /// Followed by `len` (symbol, value) instance-variable pairs, inline
    /// (unlike [`Token::BeginIvar`], `Object`'s ivars are not a separate
    /// wrapper).
    BeginObject {
        class: &'a [u8],
        len: u32,
    },
    /// Self-contained: the `_dump`-produced bytes, not a recursive value.
    UserDefined {
        class: &'a [u8],
        data: &'a [u8],
    },
    /// Followed by one wrapped value (the `_dump_data`/`marshal_dump` result).
    BeginUserMarshal {
        class: &'a [u8],
    },
    BeginData {
        class: &'a [u8],
    },
    /// A built-in-type subclass instance; followed by one wrapped value.
    BeginUClass {
        class: &'a [u8],
    },
    /// A `Module#extend`ed object; followed by one wrapped value.
    BeginExtended {
        module: &'a [u8],
    },
    /// Followed by one wrapped value; once that value (and everything it
    /// contains) is fully consumed, call [`Reader::next_ivar_count`].
    BeginIvar,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadError {
    UnexpectedEof {
        offset: usize,
    },
    InvalidHeader,
    /// A byte that is no type tag, or a known tag where a symbol must be (such as a nested `I`).
    InvalidTag {
        byte: u8,
        offset: usize,
    },
    SymbolTableFull,
    UnknownSymbolLink {
        idx: u32,
    },
    UnknownObjectLink {
        idx: u32,
    },
    LengthOverflow,
    /// A length or count is negative. Ruby reads a negative instance-variable count as no pairs and loads such a
    /// stream; no valid stream has one, so this crate refuses it.
    NegativeLength {
        value: i32,
        offset: usize,
    },
    /// A complete value was read, but bytes follow it - see `load_many` for files that hold several.
    TrailingData {
        offset: usize,
    },
    /// A construct the format allows but this crate does not implement (e.g. a symbol with a non-encoding ivar).
    Unsupported(&'static str),
    /// A class or module name is empty. Ruby cannot look one up, so it refuses such a stream too.
    EmptyName {
        offset: usize,
    },
}

impl ReadError {
    /// A stable `snake_case` name for the variant, shared by the WASM and Python bindings.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnexpectedEof { .. } => "unexpected_eof",
            Self::InvalidHeader => "invalid_header",
            Self::InvalidTag { .. } => "invalid_tag",
            Self::SymbolTableFull => "symbol_table_full",
            Self::UnknownSymbolLink { .. } => "unknown_symbol_link",
            Self::UnknownObjectLink { .. } => "unknown_object_link",
            Self::LengthOverflow => "length_overflow",
            Self::NegativeLength { .. } => "negative_length",
            Self::TrailingData { .. } => "trailing_data",
            Self::Unsupported(_) => "unsupported",
            Self::EmptyName { .. } => "empty_name",
        }
    }

    /// The byte offset the error carries, for the variants that have one.
    #[must_use]
    pub const fn offset(&self) -> Option<usize> {
        match *self {
            Self::UnexpectedEof { offset }
            | Self::InvalidTag { offset, .. }
            | Self::NegativeLength { offset, .. }
            | Self::TrailingData { offset }
            | Self::EmptyName { offset } => Some(offset),
            _ => None,
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::UnexpectedEof { offset } => write!(f, "unexpected end of input at byte {offset}"),
            Self::InvalidHeader => f.write_str("not a Marshal 4.8 byte stream (bad 2-byte header)"),
            Self::InvalidTag { byte, offset } => write!(f, "unexpected type tag {byte:#04x} at byte {offset}"),
            Self::SymbolTableFull => f.write_str("symbol table capacity exceeded"),
            Self::UnknownSymbolLink { idx } => write!(f, "symbol link {idx} has no matching symbol"),
            Self::UnknownObjectLink { idx } => write!(f, "object link {idx} has no matching object"),
            Self::LengthOverflow => f.write_str("declared length exceeds remaining input"),
            Self::NegativeLength { value, offset } => write!(f, "negative length {value} at byte {offset}"),
            Self::TrailingData { offset } => write!(f, "unexpected data after the value, at byte {offset}"),
            Self::Unsupported(msg) => write!(f, "unsupported construct: {msg}"),
            Self::EmptyName { offset } => write!(f, "empty class or module name at byte {offset}"),
        }
    }
}

impl core::error::Error for ReadError {}

/// How a symbol declared its encoding. Ruby writes a symbol with a non-ASCII name inside `TYPE_IVAR`, with the
/// encoding as its one instance variable; an ASCII or binary symbol is written bare.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SymbolEncoding<'a> {
    /// No instance variable: US-ASCII for an ASCII name, ASCII-8BIT otherwise.
    Bare,
    /// `E => true`.
    Utf8,
    /// `E => false`.
    UsAscii,
    /// `encoding => "<name>"`, with the name written here. That string is an object like any other, so it takes a
    /// slot in the object-link table (right after whatever object the symbol belongs to).
    Named(&'a [u8]),
    /// `encoding => @n`: the name is the string an earlier object, `n` in the object-link table, holds.
    NamedLink(u32),
}

/// A reader checkpoint independent of the lifetimes of the input and symbol table.
pub struct ReaderState {
    pos: usize,
    last_symbol: u32,
    encoding: SymbolEncoding<'static>,
    name: Option<Span>,
    wrapped: bool,
    version: Option<RubyVersion>,
}

impl ReaderState {
    #[inline]
    #[must_use]
    pub const fn position(&self) -> usize {
        self.pos
    }

    #[inline]
    #[must_use]
    pub const fn remaining(&self, buf: &[u8]) -> usize {
        buf.len().saturating_sub(self.pos)
    }

    #[inline]
    #[must_use]
    pub const fn last_symbol(&self) -> u32 {
        self.last_symbol
    }

    #[inline]
    #[must_use]
    pub const fn last_symbol_wrapped(&self) -> bool {
        self.wrapped
    }

    #[inline]
    #[must_use]
    pub fn last_symbol_encoding<'a>(&self, buf: &'a [u8]) -> SymbolEncoding<'a> {
        self.name.map_or(self.encoding, |span| {
            let start = span.offset as usize;
            SymbolEncoding::Named(&buf[start..start + span.len as usize])
        })
    }

    #[inline]
    pub const fn set_version(&mut self, version: RubyVersion) {
        self.version = Some(version);
    }
}

/// A stackless pull-parser over a Marshal 4.8 byte stream.
pub struct Reader<'a, 'b> {
    buf: &'a [u8],
    pos: usize,
    symbols: &'b mut dyn SymbolTable,
    last_symbol: u32,
    last_encoding: SymbolEncoding<'a>,
    last_wrapped: bool,
    version: Option<RubyVersion>,
    /// Names the last symbol's wrapper gave and then overrode: see [`Reader::shadowed_names`].
    #[cfg(feature = "alloc")]
    shadowed: alloc::vec::Vec<&'a [u8]>,
}

/// A [`Reader`] that outlives its borrows.
///
/// It holds a symbol table and a [`ReaderState`] that each [`Self::step`] resumes from and saves again. It keeps no
/// input, so every call is given the same buffer. After a failed read it stays failed, since its position is then
/// inside a token.
#[cfg(feature = "alloc")]
pub struct ResumableReader {
    symbols: alloc::vec::Vec<Span>,
    capacity: usize,
    state: ReaderState,
    failed: Option<ReadError>,
}

/// The symbol table of a [`ResumableReader`]: a `Vec` that refuses to grow past a limit.
#[cfg(feature = "alloc")]
struct Capped<'t> {
    spans: &'t mut alloc::vec::Vec<Span>,
    capacity: usize,
}

#[cfg(feature = "alloc")]
impl SymbolTable for Capped<'_> {
    #[inline]
    fn push(&mut self, span: Span) -> Result<u32, ReadError> {
        if self.spans.len() >= self.capacity {
            return Err(ReadError::SymbolTableFull);
        }
        SymbolTable::push(self.spans, span)
    }

    #[inline]
    fn get(&self, idx: u32) -> Option<Span> {
        SymbolTable::get(self.spans, idx)
    }
}

#[cfg(feature = "alloc")]
impl ResumableReader {
    /// Starts after the header of `buf`, keeping at most `capacity` symbols (any number for `None`).
    ///
    /// # Errors
    ///
    /// Returns a [`ReadError`] if `buf` has no valid header.
    pub fn new(buf: &[u8], capacity: Option<usize>) -> Result<Self, ReadError> {
        let mut symbols = alloc::vec::Vec::new();
        let state = Reader::new(buf, &mut symbols)?.checkpoint();
        Ok(Self {
            symbols,
            capacity: capacity.unwrap_or(usize::MAX),
            state,
            failed: None,
        })
    }

    /// The first error a step returned, if any.
    #[inline]
    #[must_use]
    pub const fn failed(&self) -> Option<ReadError> {
        self.failed
    }

    #[inline]
    #[must_use]
    pub const fn state(&self) -> &ReaderState {
        &self.state
    }

    #[inline]
    pub const fn state_mut(&mut self) -> &mut ReaderState {
        &mut self.state
    }

    /// Runs `op` from where the last step ended, on the `buf` the reader was made with.
    ///
    /// # Errors
    ///
    /// Returns the error of `op`, or the first one again after a failure.
    pub fn step<T>(
        &mut self,
        buf: &[u8],
        op: impl FnOnce(&mut Reader<'_, '_>) -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        if let Some(error) = self.failed {
            return Err(error);
        }
        let mut table = Capped {
            spans: &mut self.symbols,
            capacity: self.capacity,
        };
        let result = Reader::resume(buf, &mut table, &self.state).and_then(|mut reader| {
            let value = op(&mut reader)?;
            self.state = reader.checkpoint();
            Ok(value)
        });
        if let Err(error) = result {
            self.failed = Some(error);
        }
        result
    }
}

impl<'a, 'b> Reader<'a, 'b> {
    /// Save the cursor, leaving the buffer and symbol table with the caller.
    #[must_use]
    pub fn checkpoint(&self) -> ReaderState {
        let mut name = None;
        let encoding = match self.last_encoding {
            SymbolEncoding::Named(bytes) => {
                // Invariant: `Named` is only set from `read_chunk` on `self.buf`, so the name lies inside `buf` (the
                // pointer difference is in range) and, as `new` caps `buf` at `i32::MAX` bytes, both casts fit in `u32`.
                name = Some(Span {
                    offset: (bytes.as_ptr() as usize - self.buf.as_ptr() as usize) as u32,
                    len: bytes.len() as u32,
                });
                SymbolEncoding::Bare
            }
            SymbolEncoding::NamedLink(idx) => SymbolEncoding::NamedLink(idx),
            SymbolEncoding::Bare => SymbolEncoding::Bare,
            SymbolEncoding::Utf8 => SymbolEncoding::Utf8,
            SymbolEncoding::UsAscii => SymbolEncoding::UsAscii,
        };
        ReaderState {
            pos: self.pos,
            last_symbol: self.last_symbol,
            encoding,
            name,
            wrapped: self.last_wrapped,
            version: self.version,
        }
    }

    /// Resume on the same input and symbol table used at the checkpoint.
    ///
    /// # Errors
    ///
    /// Returns a [`ReadError`] if the header is invalid or `state` does not fit `buf`.
    pub fn resume(buf: &'a [u8], symbols: &'b mut dyn SymbolTable, state: &ReaderState) -> Result<Self, ReadError> {
        let mut reader = Self::new(buf, symbols)?;
        // The saved name is a span of the input too, which a state of another buffer may not fit.
        let name_fits = state
            .name
            .is_none_or(|span| (span.offset as usize).saturating_add(span.len as usize) <= buf.len());
        if state.pos > buf.len() || !name_fits {
            return Err(ReadError::LengthOverflow);
        }
        reader.pos = state.pos;
        reader.last_symbol = state.last_symbol;
        reader.last_encoding = state.last_symbol_encoding(buf);
        reader.last_wrapped = state.wrapped;
        reader.version = state.version;
        Ok(reader)
    }

    /// Validates the 2-byte `\x04\x08` header and returns a reader positioned
    /// just after it. `symbols` must be empty: spans left from another stream would answer this one's links.
    ///
    /// # Errors
    ///
    /// Returns a [`ReadError`] if the header is invalid.
    pub fn new(buf: &'a [u8], symbols: &'b mut dyn SymbolTable) -> Result<Self, ReadError> {
        let Some(&[major, minor]) = buf.first_chunk::<2>() else {
            return Err(ReadError::InvalidHeader);
        };
        if major != wire::MAJOR_VERSION || minor != wire::MINOR_VERSION {
            return Err(ReadError::InvalidHeader);
        }
        // Lengths are packed `i32`s and symbol spans use `u32` offsets, so a larger buffer could not be
        // addressed correctly.
        if buf.len() > i32::MAX as usize {
            return Err(ReadError::LengthOverflow);
        }
        Ok(Self {
            buf,
            pos: 2,
            symbols,
            last_symbol: 0,
            last_encoding: SymbolEncoding::Bare,
            last_wrapped: false,
            version: None,
            #[cfg(feature = "alloc")]
            shadowed: alloc::vec::Vec::new(),
        })
    }

    /// Reads the rest of the stream as Ruby `version` does, for what the tokens themselves can tell: a bignum's
    /// sign byte, negative instance variable counts (read as none), and the symbols that Ruby refuses. Without
    /// this, any sign byte but `+` is negative and a negative count is an error.
    #[inline]
    pub const fn set_version(&mut self, version: RubyVersion) {
        self.version = Some(version);
    }

    #[inline]
    #[must_use]
    pub const fn position(&self) -> usize {
        self.pos
    }

    /// Symbol-table index of the symbol the last token resolved: a `Symbol` token, or the class, module or
    /// name inside one. A back-reference reuses an earlier index, so a per-symbol value can be found by index
    /// instead of by comparing bytes. Meaningless before the first such token.
    #[inline]
    #[must_use]
    pub const fn last_symbol(&self) -> u32 {
        self.last_symbol
    }

    /// How the symbol the last token resolved declared its encoding (see [`Reader::last_symbol`]). A
    /// back-reference to a symbol read earlier is [`SymbolEncoding::Bare`] here: the encoding belongs to the
    /// first occurrence.
    #[inline]
    #[must_use]
    pub const fn last_symbol_encoding(&self) -> SymbolEncoding<'a> {
        self.last_encoding
    }

    /// The `encoding` strings of the last symbol's wrapper that a later instance variable overrode, in stream order.
    /// Each is still an object with a slot in the object-link table.
    #[cfg(feature = "alloc")]
    pub(crate) fn shadowed_names(&self) -> &[&'a [u8]] {
        &self.shadowed
    }

    /// Whether the symbol the last token resolved was inside a `TYPE_IVAR` with no instance variables, as Ruby 1.9
    /// writes a binary symbol, or inside any `TYPE_IVAR` if it is not ASCII.
    #[inline]
    #[must_use]
    pub const fn last_symbol_wrapped(&self) -> bool {
        self.last_wrapped
    }

    /// Bytes not yet consumed.
    #[inline]
    #[must_use]
    pub const fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    #[inline]
    const fn eof(&self) -> ReadError {
        ReadError::UnexpectedEof { offset: self.pos }
    }

    #[inline]
    fn read_byte(&mut self) -> Result<u8, ReadError> {
        let byte = *self.buf.get(self.pos).ok_or_else(|| self.eof())?;
        self.pos += 1;
        Ok(byte)
    }

    #[inline]
    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], ReadError> {
        let end = self.pos.checked_add(len).ok_or(ReadError::LengthOverflow)?;
        let bytes = self.buf.get(self.pos..end).ok_or_else(|| self.eof())?;
        self.pos = end;
        Ok(bytes)
    }

    #[inline]
    fn read_int(&mut self) -> Result<i32, ReadError> {
        let lead = self.read_byte()? as i8;
        let tail_len = wire::packed_int_tail_len(lead);
        let tail = self.read_bytes(tail_len)?;
        let value = wire::decode_int(lead, tail);
        // Four bytes whose sign disagrees with the lead's go past 32 bits. Ruby reads them into a C `long`, which is
        // 64 bits on Linux and macOS and 32 on Windows, so the value depends on the platform.
        if lead == 4 && value < 0 || lead == -4 && value >= 0 {
            return Err(ReadError::Unsupported(
                "a four-byte integer past 32 bits, which Ruby reads differently on each platform",
            ));
        }
        Ok(value)
    }

    /// Reads a non-negative length that must fit in the remaining input, so a hostile length never reaches `with_capacity`.
    #[inline]
    fn read_len(&mut self) -> Result<u32, ReadError> {
        let offset = self.pos;
        let n = self.read_int()?;
        if n < 0 {
            return Err(ReadError::NegativeLength { value: n, offset });
        }
        if n as usize > self.buf.len().saturating_sub(self.pos) {
            return Err(ReadError::LengthOverflow);
        }
        Ok(n as u32)
    }

    /// An instance variable count. Every Ruby reads a negative one as none; see [`Reader::set_version`].
    #[inline]
    fn read_count(&mut self) -> Result<u32, ReadError> {
        match self.read_len() {
            Err(ReadError::NegativeLength { .. }) if self.version.is_some() => Ok(0),
            count => count,
        }
    }

    /// Reads a symlink or object-link index. Only non-negativity is checked here; range is checked on resolution.
    #[inline]
    fn read_index(&mut self) -> Result<u32, ReadError> {
        let n = self.read_int()?;
        if n < 0 {
            return Err(ReadError::LengthOverflow);
        }
        Ok(n as u32)
    }

    #[inline]
    fn read_chunk(&mut self) -> Result<&'a [u8], ReadError> {
        let len = self.read_len()?;
        self.read_bytes(len as usize)
    }

    /// A class or module name written as a plain chunk (`c`, `m`, `M`). It must not be empty.
    fn read_path(&mut self) -> Result<&'a [u8], ReadError> {
        let offset = self.pos;
        let name = self.read_chunk()?;
        if name.is_empty() {
            return Err(ReadError::EmptyName { offset });
        }
        Ok(name)
    }

    /// A class or module name written as a symbol or symlink, at a class position. It must not be empty.
    fn read_class(&mut self) -> Result<&'a [u8], ReadError> {
        let offset = self.pos;
        let name = self.next_symbol()?;
        if name.is_empty() {
            return Err(ReadError::EmptyName { offset });
        }
        Ok(name)
    }

    fn read_tag(&mut self) -> Result<Tag, ReadError> {
        let offset = self.pos;
        let byte = self.read_byte()?;
        Tag::from_byte(byte).ok_or(ReadError::InvalidTag { byte, offset })
    }

    /// Reads a `Symbol` or `SymLink` tag, returning its bytes. A non-ASCII symbol's `TYPE_IVAR` encoding
    /// wrapper is read here too; see [`Reader::last_symbol_encoding`].
    fn read_unique(&mut self) -> Result<&'a [u8], ReadError> {
        self.last_encoding = SymbolEncoding::Bare;
        self.last_wrapped = false;
        #[cfg(feature = "alloc")]
        self.shadowed.clear();
        let tag = self.read_tag()?;
        if tag != Tag::Ivar {
            let bytes = self.read_symbol_body(tag)?;
            self.check_bare(tag, bytes)?;
            return Ok(bytes);
        }
        let inner = self.read_tag()?;
        let bytes = self.read_symbol_body(inner)?;
        let symbol = self.last_symbol;
        let mut encoding = SymbolEncoding::Bare;
        let count = self.read_count()?;
        for _ in 0..count {
            let name_tag = self.read_tag()?;
            let name = self.read_symbol_body(name_tag)?;
            self.check_bare(name_tag, name)?;
            // Ruby 2.7 and later freeze symbols, and 1.9 cannot set the encoding of one it already made.
            if inner == Tag::SymLink {
                let refused = self.version.is_some_and(|version| {
                    version >= RubyVersion::V2_7 || (version.is_1_9() && matches!(name, b"E" | b"encoding"))
                });
                if refused {
                    return Err(ReadError::Unsupported(
                        "Ruby cannot set an instance variable through a symbol link",
                    ));
                }
            }
            // Ruby 1.9 and later look an encoding name up as a C string, which must be a string without a NUL.
            let c_string = self.version.is_some_and(|version| !version.is_1_8());
            #[cfg(feature = "alloc")]
            if let SymbolEncoding::Named(overridden) = encoding {
                self.shadowed.push(overridden);
            }
            encoding = match (self.read_tag()?, name) {
                (Tag::True, b"E") => SymbolEncoding::Utf8,
                (Tag::False, b"E") => SymbolEncoding::UsAscii,
                (Tag::String, b"encoding") => {
                    let name = self.read_chunk()?;
                    if c_string && name.contains(&0) {
                        return Err(ReadError::Unsupported("encoding name with a NUL byte"));
                    }
                    SymbolEncoding::Named(name)
                }
                (Tag::Link, b"encoding") => SymbolEncoding::NamedLink(self.read_index()?),
                (Tag::True | Tag::False | Tag::Nil, b"encoding") if c_string => {
                    return Err(ReadError::Unsupported("encoding name that is not a string"));
                }
                // Any other flag-like value is dropped, and so is the encoding before it: Ruby takes the encoding
                // from the last instance variable only. Anything else is an object that would take a slot in the
                // object-link table, which this reader does not track.
                (Tag::True | Tag::False | Tag::Nil, _) => SymbolEncoding::Bare,
                _ => {
                    return Err(ReadError::Unsupported(
                        "symbol with an instance variable other than its encoding",
                    ));
                }
            };
        }
        self.last_symbol = symbol;
        self.last_encoding = encoding;
        // A non-ASCII symbol keeps its wrapper even if nothing in it gave an encoding: Ruby 1.9 cannot read it bare.
        self.last_wrapped = count == 0 || !bytes.is_ascii();
        Ok(bytes)
    }

    /// Refuses a new symbol written without a wrapper if the version cannot read it that way.
    fn check_bare(&self, tag: Tag, bytes: &[u8]) -> Result<(), ReadError> {
        if tag == Tag::Symbol && self.version.is_some_and(RubyVersion::is_1_9) && !bytes.is_ascii() {
            return Err(ReadError::Unsupported(
                "Ruby 1.9 cannot read a non-ASCII symbol with no encoding",
            ));
        }
        Ok(())
    }

    /// Reads the rest of a `Symbol`/`SymLink` whose `tag` was already read.
    fn read_symbol_body(&mut self, tag: Tag) -> Result<&'a [u8], ReadError> {
        match tag {
            Tag::Symbol => {
                let bytes = self.read_chunk()?;
                let span = Span {
                    offset: (self.pos - bytes.len()) as u32,
                    len: bytes.len() as u32,
                };
                self.last_symbol = self.symbols.push(span)?;
                Ok(bytes)
            }
            Tag::SymLink => {
                let idx = self.read_index()?;
                let span = self.symbols.get(idx).ok_or(ReadError::UnknownSymbolLink { idx })?;
                self.last_symbol = idx;
                // The table is the caller's, so its span may belong to some other buffer.
                let start = span.offset as usize;
                start
                    .checked_add(span.len as usize)
                    .and_then(|end| self.buf.get(start..end))
                    .ok_or(ReadError::UnknownSymbolLink { idx })
            }
            other => Err(ReadError::InvalidTag {
                byte: other.byte(),
                offset: self.pos - 1,
            }),
        }
    }

    /// Reads a symbol where the format requires one (a member or instance-variable name), resolving
    /// a `SymLink` and accepting the encoding wrapper Ruby puts around non-ASCII names.
    ///
    /// # Errors
    ///
    /// Returns a [`ReadError`] if the input is truncated or malformed.
    pub fn next_symbol(&mut self) -> Result<&'a [u8], ReadError> {
        if self.version.is_some_and(RubyVersion::is_1_8) && self.buf.get(self.pos) == Some(&Tag::Ivar.byte()) {
            return Err(ReadError::Unsupported(
                "Ruby 1.8 cannot read a class or instance variable name with an encoding",
            ));
        }
        self.read_unique()
    }

    /// Reads the ivar-count + pairs that follow an [`Token::BeginIvar`]'s
    /// fully-resolved wrapped value. The caller then reads that many
    /// (symbol, value) pairs itself via [`Reader::next`].
    ///
    /// # Errors
    ///
    /// Returns a [`ReadError`] if the input is truncated or malformed.
    pub fn next_ivar_count(&mut self) -> Result<u32, ReadError> {
        self.read_count()
    }

    /// Reads the next token. There is no end-of-stream token; the caller tracks how many are due.
    ///
    /// # Errors
    ///
    /// Returns a [`ReadError`] if the input is truncated or malformed.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Token<'a>, ReadError> {
        match self.read_tag()? {
            Tag::Nil => Ok(Token::Nil),
            Tag::True => Ok(Token::True),
            Tag::False => Ok(Token::False),
            Tag::Fixnum => Ok(Token::Fixnum(self.read_int()?)),
            Tag::Link => Ok(Token::Link(self.read_index()?)),
            Tag::Symbol | Tag::SymLink => {
                self.pos -= 1;
                Ok(Token::Symbol(self.read_unique()?))
            }
            Tag::Bignum => {
                // Without a version, any byte but `+` is negative, as Ruby 1.8.7 and 1.9.3 read it.
                let sign = self.read_byte()?;
                let negative = match self.version {
                    Some(version) if version >= RubyVersion::V3_4 => {
                        if sign != wire::SIGN_POSITIVE && sign != wire::SIGN_NEGATIVE {
                            return Err(ReadError::Unsupported(
                                "Ruby 3.4 and later refuse this bignum sign byte",
                            ));
                        }
                        sign == wire::SIGN_NEGATIVE
                    }
                    Some(version) if version >= RubyVersion::V2_7 => sign == wire::SIGN_NEGATIVE,
                    _ => sign != wire::SIGN_POSITIVE,
                };
                let word_len = self.read_len()? as usize;
                let byte_len = word_len.checked_mul(2).ok_or(ReadError::LengthOverflow)?;
                let magnitude_le = self.read_bytes(byte_len)?;
                Ok(Token::Bignum { negative, magnitude_le })
            }
            Tag::Float => Ok(Token::Float(self.read_chunk()?)),
            Tag::String => Ok(Token::Str(self.read_chunk()?)),
            Tag::Regexp => {
                let source = self.read_chunk()?;
                let options = self.read_byte()?;
                Ok(Token::Regexp { source, options })
            }
            Tag::Class => Ok(Token::Class(self.read_path()?)),
            Tag::Module => Ok(Token::Module(self.read_path()?)),
            Tag::ModuleOld => Ok(Token::OldModule(self.read_path()?)),
            Tag::Array => Ok(Token::BeginArray(self.read_len()?)),
            Tag::Hash => Ok(Token::BeginHash {
                len: self.read_len()?,
                has_default: false,
            }),
            Tag::HashDefault => Ok(Token::BeginHash {
                len: self.read_len()?,
                has_default: true,
            }),
            Tag::Struct => {
                let class = self.read_class()?;
                let len = self.read_len()?;
                Ok(Token::BeginStruct { class, len })
            }
            Tag::Object => {
                let class = self.read_class()?;
                let len = self.read_count()?;
                Ok(Token::BeginObject { class, len })
            }
            Tag::UserDef => {
                let class = self.read_class()?;
                let data = self.read_chunk()?;
                Ok(Token::UserDefined { class, data })
            }
            Tag::UserMarshal => Ok(Token::BeginUserMarshal {
                class: self.read_class()?,
            }),
            Tag::Data => Ok(Token::BeginData {
                class: self.read_class()?,
            }),
            Tag::UClass => Ok(Token::BeginUClass {
                class: self.read_class()?,
            }),
            Tag::Extended => Ok(Token::BeginExtended {
                module: self.read_class()?,
            }),
            // A symbol wrapped in its encoding is one token, not a wrapper around one.
            Tag::Ivar
                if matches!(
                    self.buf.get(self.pos).copied().and_then(Tag::from_byte),
                    Some(Tag::Symbol | Tag::SymLink)
                ) =>
            {
                self.pos -= 1;
                Ok(Token::Symbol(self.read_unique()?))
            }
            Tag::Ivar => Ok(Token::BeginIvar),
        }
    }
}
