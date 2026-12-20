//! Marshal wire-format constants and the packed-integer codec. `no_std` and allocation-free.
//!
//! [`encode_int`] and [`decode_int`] convert packed integers, and [`Tag`] names each value's lead byte.
//!
//! ```
//! use marshal_rs::wire::{decode_int, encode_int, packed_int_tail_len};
//!
//! let mut buffer = [0; 5];
//! let bytes = encode_int(300, &mut buffer);
//! assert_eq!(bytes, [2, 0x2c, 0x01]);
//!
//! let lead = bytes[0] as i8;
//! assert_eq!(packed_int_tail_len(lead), 2);
//! assert_eq!(decode_int(lead, &bytes[1..]), 300);
//! ```

/// Marshal format version this crate reads and writes (4.8).
pub const MAJOR_VERSION: u8 = 4;
pub const MINOR_VERSION: u8 = 8;

/// The largest length, count or index a stream can hold: a packed `i32`. The builders panic on a longer payload, so
/// bindings check against this first.
pub const MAX_LEN: usize = i32::MAX as usize;

/// Whether `len` can be written as a length, count or index. The one check every binding makes before calling a
/// [`crate::writer::Writer`] method, which panics otherwise.
#[must_use]
pub const fn fits_len(len: usize) -> bool {
    len <= MAX_LEN
}

/// A Ruby whose conventions a load or a build can follow. Every one reads and writes format 4.8.
///
/// 2.7 stands for 2.7.8, and 3.3 and later for the latest patch release of that branch.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum RubyVersion {
    V1_8_1,
    V1_8_7,
    V1_9_2,
    V1_9_3,
    V2_7,
    V3_3,
    V3_4,
    #[default]
    V4_0,
}

impl RubyVersion {
    /// Every version, oldest first. New versions are appended: the C API takes an index into this list.
    pub const ALL: [Self; 8] = [
        Self::V1_8_1,
        Self::V1_8_7,
        Self::V1_9_2,
        Self::V1_9_3,
        Self::V2_7,
        Self::V3_3,
        Self::V3_4,
        Self::V4_0,
    ];

    /// The version's name as the bindings spell it: `1.8.1`, `2.7`, `4.0`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::V1_8_1 => "1.8.1",
            Self::V1_8_7 => "1.8.7",
            Self::V1_9_2 => "1.9.2",
            Self::V1_9_3 => "1.9.3",
            Self::V2_7 => "2.7",
            Self::V3_3 => "3.3",
            Self::V3_4 => "3.4",
            Self::V4_0 => "4.0",
        }
    }

    /// The version [`Self::name`] gives that name to.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|version| version.name() == name)
    }

    /// Ruby 1.8: strings and symbols have no encodings.
    #[inline]
    pub(crate) const fn is_1_8(self) -> bool {
        matches!(self, Self::V1_8_1 | Self::V1_8_7)
    }

    #[inline]
    pub(crate) const fn is_1_9(self) -> bool {
        matches!(self, Self::V1_9_2 | Self::V1_9_3)
    }
}

/// A Marshal type tag. Built only via [`Tag::from_byte`], so it is always one of the defined bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Tag {
    Nil = b'0',
    True = b'T',
    False = b'F',
    Fixnum = b'i',
    Extended = b'e',
    UClass = b'C',
    Object = b'o',
    Data = b'd',
    UserDef = b'u',
    UserMarshal = b'U',
    Float = b'f',
    Bignum = b'l',
    String = b'"',
    Regexp = b'/',
    Array = b'[',
    Hash = b'{',
    HashDefault = b'}',
    Struct = b'S',
    ModuleOld = b'M',
    Class = b'c',
    Module = b'm',
    Symbol = b':',
    SymLink = b';',
    Ivar = b'I',
    Link = b'@',
}

impl Tag {
    #[inline]
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            b'0' => Self::Nil,
            b'T' => Self::True,
            b'F' => Self::False,
            b'i' => Self::Fixnum,
            b'e' => Self::Extended,
            b'C' => Self::UClass,
            b'o' => Self::Object,
            b'd' => Self::Data,
            b'u' => Self::UserDef,
            b'U' => Self::UserMarshal,
            b'f' => Self::Float,
            b'l' => Self::Bignum,
            b'"' => Self::String,
            b'/' => Self::Regexp,
            b'[' => Self::Array,
            b'{' => Self::Hash,
            b'}' => Self::HashDefault,
            b'S' => Self::Struct,
            b'M' => Self::ModuleOld,
            b'c' => Self::Class,
            b'm' => Self::Module,
            b':' => Self::Symbol,
            b';' => Self::SymLink,
            b'I' => Self::Ivar,
            b'@' => Self::Link,
            _ => return None,
        })
    }

    #[inline]
    #[must_use]
    pub const fn byte(self) -> u8 {
        self as u8
    }
}

/// Bignum positive sign byte.
pub const SIGN_POSITIVE: u8 = b'+';
/// Bignum negative sign byte.
pub const SIGN_NEGATIVE: u8 = b'-';

/// Regexp option bits, as packed into the single flags byte after a Regexp's
/// source string.
pub const REGEXP_IGNORE_CASE: u8 = 1 << 0;
pub const REGEXP_EXTENDED: u8 = 1 << 1;
pub const REGEXP_MULTILINE: u8 = 1 << 2;

/// Decodes a packed integer from its leading byte and `tail`. Callers must size `tail` via [`packed_int_tail_len`].
#[inline]
#[must_use]
pub fn decode_int(lead: i8, tail: &[u8]) -> i32 {
    match lead {
        0 => 0,
        1..=4 => {
            let size = lead as usize;
            let mut buf = [0u8; 4];
            buf[..size].copy_from_slice(&tail[..size]);
            i32::from_le_bytes(buf)
        }
        -4..=-1 => {
            let size = lead.unsigned_abs() as usize;
            let mut buf = [0xffu8; 4];
            buf[..size].copy_from_slice(&tail[..size]);
            i32::from_le_bytes(buf)
        }
        _ => {
            if lead > 0 {
                i32::from(lead) - 5
            } else {
                i32::from(lead) + 5
            }
        }
    }
}

/// Extra bytes [`decode_int`] needs after `lead`.
#[inline]
#[must_use]
pub const fn packed_int_tail_len(lead: i8) -> usize {
    match lead {
        1..=4 => lead as usize,
        -4..=-1 => (-lead) as usize,
        _ => 0,
    }
}

/// Encode a Marshal packed integer into `buf` (which must be at least 5
/// bytes), returning the slice actually written.
#[inline]
#[must_use]
pub fn encode_int(value: i32, buf: &mut [u8; 5]) -> &[u8] {
    if value == 0 {
        buf[0] = 0;
        return &buf[..1];
    }
    if (1..123).contains(&value) {
        buf[0] = (value + 5) as u8;
        return &buf[..1];
    }
    if (-123..0).contains(&value) {
        buf[0] = (value - 5) as u8;
        return &buf[..1];
    }

    let mut v = value;
    let mut i = 1usize;
    loop {
        buf[i] = (v & 0xff) as u8;
        v >>= 8;
        if v == 0 {
            buf[0] = i as u8;
            break;
        }
        if v == -1 {
            buf[0] = (-(i as i32)) as u8;
            break;
        }
        i += 1;
    }
    &buf[..=i]
}
