#![cfg_attr(not(test), no_std)]
#![cfg_attr(feature = "alloc", doc = include_str!("../README.md"))]

#[cfg(feature = "alloc")]
extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod reader;
pub mod wire;
pub mod writer;

#[cfg(feature = "alloc")]
pub mod arena;
#[cfg(feature = "alloc")]
pub mod bignum;
#[cfg(feature = "alloc")]
pub mod convert;
#[cfg(feature = "alloc")]
pub mod dump;
#[cfg(feature = "alloc")]
pub mod encoding;
#[cfg(feature = "alloc")]
mod float;
#[cfg(feature = "alloc")]
pub mod load;
#[cfg(feature = "alloc")]
pub mod value;

#[cfg(feature = "serde")]
mod base64;
#[cfg(feature = "serde")]
pub mod ser;

pub use reader::{FixedSymbolTable, ReadError, Reader, ReaderState, Span, SymbolEncoding, SymbolTable, Token};
pub use wire::{RubyVersion, Tag};
pub use writer::{Sink, WriteError, Writer};

#[cfg(feature = "alloc")]
pub use arena::{Arena, Flags, Kind, SymId, ValueId};
#[cfg(feature = "alloc")]
pub use convert::ConvertError;
#[cfg(feature = "alloc")]
pub use dump::dump;
#[cfg(feature = "alloc")]
pub use encoding::{
    ENCODING_ASCII_8BIT, ENCODING_CUSTOM, ENCODING_US_ASCII, ENCODING_UTF_8, default_symbol_encoding, encoding_id,
    encoding_name,
};
#[cfg(feature = "alloc")]
pub use load::{load, load_as, load_many, load_many_as};
#[cfg(feature = "alloc")]
pub use reader::ResumableReader;
#[cfg(feature = "serde")]
pub use ser::ArenaSeed;
#[cfg(feature = "alloc")]
pub use value::ValueRef;
