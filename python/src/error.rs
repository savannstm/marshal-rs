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
    match error {
        Read::InvalidTag { byte: b, .. } => byte = Some(b),
        Read::UnknownSymbolLink { idx } | Read::UnknownObjectLink { idx } => index = Some(idx),
        Read::NegativeLength { value: v, .. } => value = Some(v),
        Read::Unsupported(r) => reason = Some(r),
        _ => {}
    }
    let _ = attrs.setattr("code", error.code());
    let _ = attrs.setattr("offset", error.offset());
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

pub fn invalid(op: &str) -> PyErr {
    PyValueError::new_err(format!("{op}: invalid for this value, index, encoding or Ruby version"))
}

pub fn require(op: &str, ok: bool) -> PyResult<()> {
    if ok { Ok(()) } else { Err(invalid(op)) }
}
