//! Map Marshal failures to Python exceptions.
//!
//! ```python
//! import marshal_rs as mrs
//! try:
//!     mrs.load(b"")
//! except mrs.ReadError as error:
//!     print(error)
//! ```

use marshal_rs::{ConvertError as Convert, ReadError as Read};
use pyo3::{create_exception, exceptions::PyValueError, prelude::*};

create_exception!(marshal_rs, MarshalError, PyValueError);
create_exception!(marshal_rs, ReadError, MarshalError);
create_exception!(marshal_rs, WriteError, MarshalError);
create_exception!(marshal_rs, ConvertError, MarshalError);
create_exception!(marshal_rs, EnvelopeError, MarshalError);

pub fn read(py: Python<'_>, error: Read) -> PyErr {
    let err = ReadError::new_err(error.to_string());
    let attrs = err.value(py);
    let (mut byte, mut index, mut value, mut reason) = (None, None, None, None);
    let (code, offset) = match error {
        Read::UnexpectedEof { offset } => ("unexpected_eof", Some(offset)),
        Read::InvalidHeader => ("invalid_header", None),
        Read::InvalidTag { byte: b, offset } => {
            byte = Some(b);
            ("invalid_tag", Some(offset))
        }
        Read::SymbolTableFull => ("symbol_table_full", None),
        Read::UnknownSymbolLink { idx } | Read::UnknownObjectLink { idx } => {
            index = Some(idx);
            (
                if matches!(error, Read::UnknownSymbolLink { .. }) {
                    "unknown_symbol_link"
                } else {
                    "unknown_object_link"
                },
                None,
            )
        }
        Read::LengthOverflow => ("length_overflow", None),
        Read::NegativeLength { value: v, offset } => {
            value = Some(v);
            ("negative_length", Some(offset))
        }
        Read::TrailingData { offset } => ("trailing_data", Some(offset)),
        Read::EmptyName { offset } => ("empty_name", Some(offset)),
        Read::Unsupported(r) => {
            reason = Some(r);
            ("unsupported", None)
        }
    };
    let _ = attrs.setattr("code", code);
    let _ = attrs.setattr("offset", offset);
    let _ = attrs.setattr("byte", byte);
    let _ = attrs.setattr("index", index);
    let _ = attrs.setattr("value", value);
    let _ = attrs.setattr("reason", reason);
    err
}

pub fn convert(py: Python<'_>, error: Convert) -> PyErr {
    let err = ConvertError::new_err(error.to_string());
    let _ = err.value(py).setattr("value", error.value);
    let _ = err.value(py).setattr("reason", error.reason);
    err
}

pub fn invalid() -> PyErr {
    PyValueError::new_err("invalid operation for this value, index, encoding or Ruby version")
}

pub fn require(ok: bool) -> PyResult<()> {
    if ok { Ok(()) } else { Err(invalid()) }
}
