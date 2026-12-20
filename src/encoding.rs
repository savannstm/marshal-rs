//! Ruby's declared string/regexp text encodings, represented as a compact
//! `u8` id instead of the encoding name string.
//!
//! This crate never transcodes: [`crate::arena::Kind::Str`]/
//! [`crate::arena::Kind::Regexp`] bytes are exactly what was on the wire, in
//! whatever encoding they were declared as. Converting them is the
//! embedder's job.
//!
//! IDs here are this crate's own fixed table, not Ruby's internal encoding
//! index (which isn't stable across Ruby versions). A name outside
//! [`ENCODING_NAMES`] still round-trips correctly via [`ENCODING_CUSTOM`].
//!
//! ```
//! use marshal_rs::encoding::{encoding_id, encoding_name};
//!
//! let id = encoding_id(b"Shift_JIS").unwrap();
//! assert_eq!(encoding_name(id), Some(&b"Shift_JIS"[..]));
//! ```

/// Escape id: this value's encoding name isn't in [`ENCODING_NAMES`] - look
/// it up in `Arena::custom_encodings` instead.
pub const ENCODING_CUSTOM: u8 = u8::MAX;

/// `ASCII-8BIT`'s id - Ruby's "binary, no declared text encoding" tag, and
/// what a `Kind::Bytes` value (no `E`/`encoding` ivar at all) implicitly
/// means.
///
/// Also the zero value a fresh `Node` starts with, so an
/// untagged `Kind::Regexp`'s encoding byte defaults to it for free.
pub const ENCODING_ASCII_8BIT: u8 = 0;

/// `US-ASCII`'s id - what Ruby's `:E => false` ivar means.
pub const ENCODING_US_ASCII: u8 = 66;

/// `UTF-8`'s id - what Ruby's `:E => true` ivar means.
pub const ENCODING_UTF_8: u8 = 74;

/// Fixed name<->id table, generated from `Encoding.list` on Ruby 4.0 (a
/// strict superset of every encoding present back to at least Ruby 1.9.2 -
/// verified directly).
///
/// Append new names to the end only - never reorder or remove an entry - so
/// an id already stored in an `Arena` (or produced by another process
/// linking this crate) keeps meaning the same encoding.
pub const ENCODING_NAMES: [&[u8]; 103] = [
    b"ASCII-8BIT",
    b"Big5",
    b"Big5-HKSCS",
    b"Big5-UAO",
    b"CESU-8",
    b"CP50220",
    b"CP50221",
    b"CP51932",
    b"CP850",
    b"CP852",
    b"CP855",
    b"CP949",
    b"CP950",
    b"CP951",
    b"EUC-JIS-2004",
    b"EUC-JP",
    b"EUC-KR",
    b"EUC-TW",
    b"Emacs-Mule",
    b"GB12345",
    b"GB18030",
    b"GB1988",
    b"GB2312",
    b"GBK",
    b"IBM037",
    b"IBM437",
    b"IBM720",
    b"IBM737",
    b"IBM775",
    b"IBM852",
    b"IBM855",
    b"IBM857",
    b"IBM860",
    b"IBM861",
    b"IBM862",
    b"IBM863",
    b"IBM864",
    b"IBM865",
    b"IBM866",
    b"IBM869",
    b"ISO-2022-JP",
    b"ISO-2022-JP-2",
    b"ISO-2022-JP-KDDI",
    b"ISO-8859-1",
    b"ISO-8859-10",
    b"ISO-8859-11",
    b"ISO-8859-13",
    b"ISO-8859-14",
    b"ISO-8859-15",
    b"ISO-8859-16",
    b"ISO-8859-2",
    b"ISO-8859-3",
    b"ISO-8859-4",
    b"ISO-8859-5",
    b"ISO-8859-6",
    b"ISO-8859-7",
    b"ISO-8859-8",
    b"ISO-8859-9",
    b"KOI8-R",
    b"KOI8-U",
    b"MacJapanese",
    b"SJIS-DoCoMo",
    b"SJIS-KDDI",
    b"SJIS-SoftBank",
    b"Shift_JIS",
    b"TIS-620",
    b"US-ASCII",
    b"UTF-16",
    b"UTF-16BE",
    b"UTF-16LE",
    b"UTF-32",
    b"UTF-32BE",
    b"UTF-32LE",
    b"UTF-7",
    b"UTF-8",
    b"UTF8-DoCoMo",
    b"UTF8-KDDI",
    b"UTF8-MAC",
    b"UTF8-SoftBank",
    b"Windows-1250",
    b"Windows-1251",
    b"Windows-1252",
    b"Windows-1253",
    b"Windows-1254",
    b"Windows-1255",
    b"Windows-1256",
    b"Windows-1257",
    b"Windows-1258",
    b"Windows-31J",
    b"Windows-874",
    b"eucJP-ms",
    b"macCentEuro",
    b"macCroatian",
    b"macCyrillic",
    b"macGreek",
    b"macIceland",
    b"macRoman",
    b"macRomania",
    b"macThai",
    b"macTurkish",
    b"macUkraine",
    b"stateless-ISO-2022-JP",
    b"stateless-ISO-2022-JP-KDDI",
];

/// Looks up a Ruby encoding name's id in [`ENCODING_NAMES`]. `None` means
/// "not a known name" - callers fall back to [`ENCODING_CUSTOM`] plus
/// storing the raw name themselves.
#[must_use]
pub fn encoding_id(name: &[u8]) -> Option<u8> {
    ENCODING_NAMES.iter().position(|&n| n == name).map(|i| i as u8)
}

const _: () = assert!(ENCODING_NAMES.len() < ENCODING_CUSTOM as usize);

/// Ruby's other names for its encodings, without those of encodings that are not ASCII-compatible.
const ALIASES: [&str; 64] = [
    "BINARY",
    "CP437",
    "CP720",
    "CP737",
    "CP775",
    "IBM850",
    "CP857",
    "CP860",
    "CP861",
    "CP862",
    "CP863",
    "CP864",
    "CP865",
    "CP866",
    "CP869",
    "CP1258",
    "Big5-HKSCS:2008",
    "eucJP",
    "euc-jp-ms",
    "EUC-JISX0213",
    "eucKR",
    "eucTW",
    "EUC-CN",
    "eucCN",
    "CP936",
    "ISO8859-1",
    "ISO8859-2",
    "ISO8859-3",
    "ISO8859-4",
    "ISO8859-5",
    "ISO8859-6",
    "CP1256",
    "ISO8859-7",
    "ISO8859-8",
    "CP1255",
    "ISO8859-9",
    "ISO8859-10",
    "ISO8859-11",
    "CP874",
    "ISO8859-13",
    "ISO8859-14",
    "ISO8859-15",
    "ISO8859-16",
    "CP878",
    "MacJapan",
    "ASCII",
    "ANSI_X3.4-1968",
    "646",
    "CP65001",
    "UTF-8-MAC",
    "UTF-8-HFS",
    "CP932",
    "csWindows31J",
    "SJIS",
    "PCK",
    "CP1250",
    "CP1251",
    "CP1252",
    "CP1253",
    "CP1254",
    "CP1257",
    "locale",
    "external",
    "filesystem",
];

/// The encodings in [`ENCODING_NAMES`] that are not ASCII-compatible.
const WIDE_OR_STATEFUL: [&str; 13] = [
    "UTF-16BE",
    "UTF-16LE",
    "UTF-32BE",
    "UTF-32LE",
    "UTF-16",
    "UTF-32",
    "IBM037",
    "ISO-2022-JP",
    "ISO-2022-JP-2",
    "CP50220",
    "CP50221",
    "UTF-7",
    "ISO-2022-JP-KDDI",
];

/// Whether Ruby 3.3 and later find an encoding by `name` that it can put on a class or module reference.
pub(crate) fn names_class_encoding(name: &[u8]) -> bool {
    let is = |known: &[u8]| known.eq_ignore_ascii_case(name);
    ALIASES.iter().any(|alias| is(alias.as_bytes()))
        || ENCODING_NAMES.iter().any(|&known| is(known)) && !WIDE_OR_STATEFUL.iter().any(|wide| is(wide.as_bytes()))
}

/// The name a known id was assigned from, or `None` for [`ENCODING_CUSTOM`]
/// (look up the side table instead) or any other id outside the table.
#[must_use]
pub fn encoding_name(id: u8) -> Option<&'static [u8]> {
    ENCODING_NAMES.get(id as usize).copied()
}

/// The encoding tag a symbol gets when nothing says otherwise.
///
/// [`ENCODING_UTF_8`] for non-ASCII bytes that are UTF-8, and [`ENCODING_ASCII_8BIT`] - no tag at all, which is
/// how Ruby writes an ASCII symbol and a binary one - for everything else. This is the one place bytes are checked
/// to pick a tag; it never rejects anything.
#[must_use]
pub const fn default_symbol_encoding(bytes: &[u8]) -> u8 {
    if bytes.is_ascii() || core::str::from_utf8(bytes).is_err() {
        ENCODING_ASCII_8BIT
    } else {
        ENCODING_UTF_8
    }
}

/// How an encoding forms its characters, for [`is_valid_in`].
#[derive(Clone, Copy)]
enum Layout {
    /// Every byte string is valid: `ASCII-8BIT`, the single-byte encodings, and the dummy ones.
    Any,
    Ascii,
    Utf8,
    Cesu8,
    Utf16Be,
    Utf16Le,
    Utf32Be,
    Utf32Le,
    ShiftJis,
    EucJp,
    EucKr,
    EucTw,
    Big5,
    /// What Ruby 1.9 takes for the Big5 extensions: lead bytes from 0x87, not 0xA1.
    Big5Extended,
    Gbk,
    Cp949,
    Gb18030,
    EmacsMule,
}

/// The names Ruby finds each multi-byte encoding by, aliases included; any other name is [`Layout::Any`]. `locale`,
/// `external` and `filesystem` name the process's encodings in Ruby, which are UTF-8 everywhere these are compared.
const LAYOUTS: &[(&[u8], Layout)] = &[
    (b"US-ASCII", Layout::Ascii),
    (b"ASCII", Layout::Ascii),
    (b"646", Layout::Ascii),
    (b"ANSI_X3.4-1968", Layout::Ascii),
    (b"UTF-8", Layout::Utf8),
    (b"CP65001", Layout::Utf8),
    (b"locale", Layout::Utf8),
    (b"external", Layout::Utf8),
    (b"filesystem", Layout::Utf8),
    (b"UTF8-MAC", Layout::Utf8),
    (b"UTF-8-MAC", Layout::Utf8),
    (b"UTF-8-HFS", Layout::Utf8),
    (b"UTF8-DoCoMo", Layout::Utf8),
    (b"UTF8-KDDI", Layout::Utf8),
    (b"UTF8-SoftBank", Layout::Utf8),
    (b"CESU-8", Layout::Cesu8),
    (b"UTF-16BE", Layout::Utf16Be),
    (b"UCS-2BE", Layout::Utf16Be),
    (b"UTF-16LE", Layout::Utf16Le),
    (b"UTF-32BE", Layout::Utf32Be),
    (b"UCS-4BE", Layout::Utf32Be),
    (b"UTF-32LE", Layout::Utf32Le),
    (b"UCS-4LE", Layout::Utf32Le),
    (b"Shift_JIS", Layout::ShiftJis),
    (b"Windows-31J", Layout::ShiftJis),
    (b"CP932", Layout::ShiftJis),
    (b"csWindows31J", Layout::ShiftJis),
    (b"SJIS", Layout::ShiftJis),
    (b"PCK", Layout::ShiftJis),
    (b"MacJapanese", Layout::ShiftJis),
    (b"MacJapan", Layout::ShiftJis),
    (b"SJIS-DoCoMo", Layout::ShiftJis),
    (b"SJIS-KDDI", Layout::ShiftJis),
    (b"SJIS-SoftBank", Layout::ShiftJis),
    (b"EUC-JP", Layout::EucJp),
    (b"eucJP", Layout::EucJp),
    (b"eucJP-ms", Layout::EucJp),
    (b"euc-jp-ms", Layout::EucJp),
    (b"CP51932", Layout::EucJp),
    (b"EUC-JIS-2004", Layout::EucJp),
    (b"EUC-JISX0213", Layout::EucJp),
    (b"EUC-KR", Layout::EucKr),
    (b"eucKR", Layout::EucKr),
    (b"GB2312", Layout::EucKr),
    (b"EUC-CN", Layout::EucKr),
    (b"eucCN", Layout::EucKr),
    (b"GB12345", Layout::EucKr),
    (b"EUC-TW", Layout::EucTw),
    (b"eucTW", Layout::EucTw),
    (b"Big5", Layout::Big5),
    (b"Big5-HKSCS", Layout::Big5),
    (b"Big5-HKSCS:2008", Layout::Big5),
    (b"Big5-UAO", Layout::Big5),
    (b"CP950", Layout::Big5),
    (b"CP951", Layout::Big5),
    (b"GBK", Layout::Gbk),
    (b"CP936", Layout::Gbk),
    (b"CP949", Layout::Cp949),
    (b"GB18030", Layout::Gb18030),
    (b"Emacs-Mule", Layout::EmacsMule),
    (b"stateless-ISO-2022-JP", Layout::EmacsMule),
    (b"stateless-ISO-2022-JP-KDDI", Layout::EmacsMule),
];

/// Whether `bytes` are characters of the encoding Ruby finds by `name` (case-insensitively, as Ruby looks names up),
/// as Ruby's `String#valid_encoding?` says. A name Ruby does not know counts as binary, which anything is.
#[must_use]
pub(crate) fn is_valid_in(bytes: &[u8], name: &[u8]) -> bool {
    let layout = LAYOUTS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map_or(Layout::Any, |&(_, layout)| layout);
    is_laid_out(bytes, layout)
}

fn is_laid_out(bytes: &[u8], layout: Layout) -> bool {
    match layout {
        Layout::Any => true,
        Layout::Ascii => bytes.is_ascii(),
        Layout::Utf8 => core::str::from_utf8(bytes).is_ok(),
        _ => {
            let mut rest = bytes;
            while !rest.is_empty() {
                let Some(len) = char_len(layout, rest) else {
                    return false;
                };
                rest = &rest[len..];
            }
            true
        }
    }
}

/// Whether Ruby `version`, 1.9 or later, takes `bytes` as a symbol of the encoding `name`. Ruby 2.7 takes any bytes
/// in US-ASCII, UTF-16 and UTF-32.
#[must_use]
pub(crate) fn takes_symbol(version: crate::wire::RubyVersion, bytes: &[u8], name: &[u8]) -> bool {
    let unchecked = version == crate::wire::RubyVersion::V2_7
        && LAYOUTS.iter().any(|&(known, layout)| {
            matches!(
                layout,
                Layout::Ascii | Layout::Utf16Be | Layout::Utf16Le | Layout::Utf32Be | Layout::Utf32Le
            ) && known.eq_ignore_ascii_case(name)
        });
    let extended = version.is_1_9()
        && [b"Big5-HKSCS".as_slice(), b"Big5-UAO", b"CP951"]
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name));
    if extended {
        return is_laid_out(bytes, Layout::Big5Extended);
    }
    unchecked || is_valid_in(bytes, name)
}

/// The length of the character `bytes` starts with in `layout`, if it is whole and valid.
fn char_len(layout: Layout, bytes: &[u8]) -> Option<usize> {
    Some(match layout {
        Layout::Any | Layout::Ascii | Layout::Utf8 => unreachable!("is_valid_in checks these whole"),
        Layout::Cesu8 => match bytes {
            [0x00..=0x7F, ..] => 1,
            [0xC2..=0xDF, 0x80..=0xBF, ..] => 2,
            // A surrogate pair, each half written as three bytes.
            [0xED, 0xA0..=0xAF, 0x80..=0xBF, 0xED, 0xB0..=0xBF, 0x80..=0xBF, ..] => 6,
            [0xE0, 0xA0..=0xBF, 0x80..=0xBF, ..]
            | [0xE1..=0xEC | 0xEE..=0xEF, 0x80..=0xBF, 0x80..=0xBF, ..]
            | [0xED, 0x80..=0x9F, 0x80..=0xBF, ..] => 3,
            _ => return None,
        },
        Layout::Utf16Be | Layout::Utf16Le => {
            let unit = |at: usize| {
                let pair = [*bytes.get(at)?, *bytes.get(at + 1)?];
                Some(if matches!(layout, Layout::Utf16Be) {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                })
            };
            match unit(0)? {
                0xD800..=0xDBFF if matches!(unit(2)?, 0xDC00..=0xDFFF) => 4,
                0xD800..=0xDFFF => return None,
                _ => 2,
            }
        }
        Layout::Utf32Be | Layout::Utf32Le => {
            let quad: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
            let code = if matches!(layout, Layout::Utf32Be) {
                u32::from_be_bytes(quad)
            } else {
                u32::from_le_bytes(quad)
            };
            char::from_u32(code)?;
            4
        }
        Layout::ShiftJis => match bytes {
            [0x00..=0x7F | 0xA1..=0xDF, ..] => 1,
            [0x81..=0x9F | 0xE0..=0xFC, 0x40..=0x7E | 0x80..=0xFC, ..] => 2,
            _ => return None,
        },
        Layout::EucJp => match bytes {
            [0x00..=0x7F, ..] => 1,
            [0xA1..=0xFE | 0x8E, 0xA1..=0xFE, ..] => 2,
            [0x8F, 0xA1..=0xFE, 0xA1..=0xFE, ..] => 3,
            _ => return None,
        },
        Layout::EucKr => match bytes {
            [0x00..=0x7F, ..] => 1,
            [0xA1..=0xFE, 0xA1..=0xFE, ..] => 2,
            _ => return None,
        },
        Layout::EucTw => match bytes {
            [0x00..=0x7F, ..] => 1,
            [0xA1..=0xFE, 0xA1..=0xFE, ..] => 2,
            [0x8E, 0xA1..=0xB0, 0xA1..=0xFE, 0xA1..=0xFE, ..] => 4,
            _ => return None,
        },
        Layout::Big5 => match bytes {
            [0x00..=0x7F, ..] => 1,
            [0xA1..=0xFE, 0x40..=0x7E | 0xA1..=0xFE, ..] => 2,
            _ => return None,
        },
        Layout::Big5Extended => match bytes {
            [0x00..=0x7F, ..] => 1,
            [0x87..=0xFE, 0x40..=0x7E | 0xA1..=0xFE, ..] => 2,
            _ => return None,
        },
        Layout::Gbk => match bytes {
            [0x00..=0x80, ..] => 1,
            [0x81..=0xFE, 0x40..=0x7E | 0x80..=0xFE, ..] => 2,
            _ => return None,
        },
        Layout::Cp949 => match bytes {
            [0x00..=0x80, ..] => 1,
            [0x81..=0xFE, 0x41..=0x5A | 0x61..=0x7A | 0x81..=0xFE, ..] => 2,
            _ => return None,
        },
        Layout::Gb18030 => match bytes {
            [0x00..=0x7F, ..] => 1,
            [0x81..=0xFE, 0x40..=0x7E | 0x80..=0xFE, ..] => 2,
            [0x81..=0xFE, 0x30..=0x39, 0x81..=0xFE, 0x30..=0x39, ..] => 4,
            _ => return None,
        },
        Layout::EmacsMule => match bytes {
            [0x00..=0x7F, ..] => 1,
            [0x81..=0x8F, 0xA0..=0xFF, ..] => 2,
            [0x90..=0x99, 0xA0..=0xFF, 0xA0..=0xFF, ..] | [0x9A..=0x9B, 0xE0..=0xEF, 0xA0..=0xFF, ..] => 3,
            [0x9C, 0xF0..=0xF4, 0xA0..=0xFF, 0xA0..=0xFF, ..] | [0x9D, 0xF5..=0xFE, 0xA0..=0xFF, 0xA0..=0xFF, ..] => 4,
            _ => return None,
        },
    })
}
