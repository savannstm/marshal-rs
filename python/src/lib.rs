//! `CPython` bindings to Ruby Marshal.
//!
//! ```python
//! import marshal_rs as mrs
//! arena = mrs.load(bytes.fromhex("04 08 69 06"))
//! assert arena.root.as_int() == 1
//! ```

mod arena;
mod error;
mod reader;
mod value;
mod wire;
mod writer;

use arena::Arena;
use error::{ConvertError, EnvelopeError, MarshalError, ReadError, WriteError, read};
use value::Value;

use marshal_rs::{
    Kind, RubyVersion, Tag,
    arena::NO_SYM,
    bignum::{MAX_CONVERTIBLE_BYTES, MAX_CONVERTIBLE_DIGITS},
    encoding::{ENCODING_ASCII_8BIT, ENCODING_CUSTOM, ENCODING_NAMES, ENCODING_US_ASCII, ENCODING_UTF_8},
    ser::MAX_NESTING,
    value::MAX_EQ_DEPTH,
    wire::{
        MAJOR_VERSION, MINOR_VERSION, REGEXP_EXTENDED, REGEXP_IGNORE_CASE, REGEXP_MULTILINE, SIGN_NEGATIVE,
        SIGN_POSITIVE,
    },
};
use pyo3::{
    exceptions::{PyOverflowError, PyValueError},
    prelude::*,
    types::PyBytes,
};

/// How many `Kind`s there are. The match has no wildcard, so a new variant fails to compile until it is counted here
/// and the Python `Kind` enum is extended to match.
const fn kind_count() -> u8 {
    const fn last(kind: Kind) -> u8 {
        match kind {
            Kind::Nil => 0,
            Kind::True => 1,
            Kind::False => 2,
            Kind::Fixnum => 3,
            Kind::Bignum => 4,
            Kind::Float => 5,
            Kind::Bytes => 6,
            Kind::Str => 7,
            Kind::Symbol => 8,
            Kind::Regexp => 9,
            Kind::Array => 10,
            Kind::Hash => 11,
            Kind::Struct => 12,
            Kind::Object => 13,
            Kind::Class => 14,
            Kind::Module => 15,
        }
    }
    last(Kind::Module) + 1
}

fn version_id(name: &str) -> PyResult<RubyVersion> {
    RubyVersion::from_name(name).ok_or_else(|| PyValueError::new_err(format!("unknown Ruby version {name:?}")))
}

fn checked_len(len: usize) -> PyResult<usize> {
    if !marshal_rs::wire::fits_len(len) {
        return Err(PyOverflowError::new_err("Marshal length exceeds i32::MAX"));
    }
    Ok(len)
}

fn checked(bytes: &[u8]) -> PyResult<&[u8]> {
    checked_len(bytes.len())?;
    Ok(bytes)
}

/// Load one graph. Without a Ruby version, trailing bytes are errors.
#[pyfunction(signature=(data, *, version=None))]
fn load(py: Python<'_>, data: &Bound<'_, PyBytes>, version: Option<&str>) -> PyResult<Arena> {
    let ruby = version.map(version_id).transpose()?;
    let bytes = data.as_bytes();
    py.detach(|| ruby.map_or_else(|| marshal_rs::load(bytes), |v| marshal_rs::load_as(bytes, v)))
        .map(|arena| Arena::borrowing(arena, data.clone().unbind()))
        .map_err(|e| read(py, e))
}

/// Load every concatenated stream as a separate graph. Error offsets are stream-relative.
#[pyfunction(signature=(data, *, version=None))]
fn load_many(py: Python<'_>, data: &Bound<'_, PyBytes>, version: Option<&str>) -> PyResult<Vec<Arena>> {
    let ruby = version.map(version_id).transpose()?;
    let bytes = data.as_bytes();
    py.detach(|| ruby.map_or_else(|| marshal_rs::load_many(bytes), |v| marshal_rs::load_many_as(bytes, v)))
        .map(|arenas| {
            arenas
                .into_iter()
                .map(|arena| Arena::borrowing(arena, data.clone().unbind()))
                .collect()
        })
        .map_err(|e| read(py, e))
}

/// Encode the graph reachable from the root as Marshal 4.8 bytes.
#[pyfunction]
fn dump(py: Python<'_>, arena: &Arena) -> Vec<u8> {
    py.detach(|| marshal_rs::dump(&arena.0))
}

/// Concatenate independent dumps in iteration order.
#[pyfunction]
fn dump_many(arenas: &Bound<'_, PyAny>) -> PyResult<Vec<u8>> {
    let mut bytes = Vec::new();
    for item in arenas.try_iter()? {
        let item = item?;
        let arena = item.cast::<Arena>()?.try_borrow()?;
        let graph = &arena.0;
        item.py().detach(|| marshal_rs::dump::dump_into(graph, &mut bytes));
    }
    Ok(bytes)
}

#[pymodule(name = "_native")]
fn native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<Arena>()?;
    m.add_class::<Value>()?;
    m.add_class::<reader::Reader>()?;
    m.add_class::<writer::Writer>()?;
    m.add("MarshalError", py.get_type::<MarshalError>())?;
    m.add("ReadError", py.get_type::<ReadError>())?;
    m.add("ConvertError", py.get_type::<ConvertError>())?;
    m.add("WriteError", py.get_type::<WriteError>())?;
    m.add("EnvelopeError", py.get_type::<EnvelopeError>())?;
    m.add(
        "ENCODING_NAMES",
        pyo3::types::PyTuple::new(py, ENCODING_NAMES.map(|b| PyBytes::new(py, b)))?,
    )?;
    m.add("ENCODING_ASCII_8BIT", ENCODING_ASCII_8BIT)?;
    m.add("ENCODING_CUSTOM", ENCODING_CUSTOM)?;
    m.add("ENCODING_US_ASCII", ENCODING_US_ASCII)?;
    m.add("ENCODING_UTF_8", ENCODING_UTF_8)?;
    m.add("MAJOR_VERSION", MAJOR_VERSION)?;
    m.add("MINOR_VERSION", MINOR_VERSION)?;
    m.add("SIGN_POSITIVE", SIGN_POSITIVE)?;
    m.add("SIGN_NEGATIVE", SIGN_NEGATIVE)?;
    m.add("REGEXP_IGNORE_CASE", REGEXP_IGNORE_CASE)?;
    m.add("REGEXP_EXTENDED", REGEXP_EXTENDED)?;
    m.add("REGEXP_MULTILINE", REGEXP_MULTILINE)?;
    m.add("MAX_CONVERTIBLE_DIGITS", MAX_CONVERTIBLE_DIGITS)?;
    m.add("MAX_CONVERTIBLE_BYTES", MAX_CONVERTIBLE_BYTES)?;
    m.add("MAX_NESTING", MAX_NESTING)?;
    m.add("MAX_EQ_DEPTH", MAX_EQ_DEPTH)?;
    m.add("NO_SYM", NO_SYM)?;
    // What the Python enums in `marshal_rs/__init__.py` copy; `test_api.py` compares them.
    m.add("KIND_COUNT", kind_count())?;
    m.add(
        "TAG_BYTES",
        (0..=u8::MAX)
            .filter(|&byte| Tag::from_byte(byte).is_some())
            .collect::<Vec<_>>(),
    )?;
    m.add("RUBY_VERSIONS", RubyVersion::ALL.map(RubyVersion::name))?;
    m.add_function(wrap_pyfunction!(load, m)?)?;
    m.add_function(wrap_pyfunction!(load_many, m)?)?;
    m.add_function(wrap_pyfunction!(dump, m)?)?;
    m.add_function(wrap_pyfunction!(dump_many, m)?)?;
    m.add_function(wrap_pyfunction!(wire::encoding_id, m)?)?;
    m.add_function(wrap_pyfunction!(wire::encoding_name, m)?)?;
    m.add_function(wrap_pyfunction!(wire::default_symbol_encoding, m)?)?;
    m.add_function(wrap_pyfunction!(wire::encode_int, m)?)?;
    m.add_function(wrap_pyfunction!(wire::decode_int, m)?)?;
    m.add_function(wrap_pyfunction!(wire::packed_int_tail_len, m)?)?;
    m.add_function(wrap_pyfunction!(wire::decimal_to_le_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(wire::le_bytes_to_decimal, m)?)?;
    Ok(())
}
