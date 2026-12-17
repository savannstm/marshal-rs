//! Encode packed integers, convert bignums and look up Ruby encodings.
//!
//! ```python
//! from marshal_rs import encode_int, decode_int
//! data = encode_int(300)
//! assert decode_int(data[0], data[1:]) == 300
//! ```

use marshal_rs::{bignum, encoding, wire};
use pyo3::{exceptions::PyValueError, prelude::*};

#[pyfunction]
pub fn encoding_id(name: &[u8]) -> Option<u8> {
    encoding::encoding_id(name)
}
#[pyfunction]
pub fn encoding_name(index: u8) -> Option<&'static [u8]> {
    encoding::encoding_name(index)
}
#[pyfunction]
pub const fn default_symbol_encoding(bytes: &[u8]) -> u8 {
    encoding::default_symbol_encoding(bytes)
}

#[pyfunction]
pub fn encode_int(value: i32) -> Vec<u8> {
    wire::encode_int(value, &mut [0; 5]).to_vec()
}

#[pyfunction]

pub const fn packed_int_tail_len(lead: u8) -> usize {
    wire::packed_int_tail_len(lead as i8)
}

#[pyfunction]

pub fn decode_int(lead: u8, tail: &[u8]) -> PyResult<i32> {
    if tail.len() < packed_int_tail_len(lead) {
        return Err(PyValueError::new_err("truncated packed integer"));
    }
    Ok(wire::decode_int(lead as i8, tail))
}
#[pyfunction]
pub fn decimal_to_le_bytes(text: &str) -> Option<(bool, Vec<u8>)> {
    bignum::decimal_to_le_bytes(text)
}
#[pyfunction]
pub fn le_bytes_to_decimal(py: Python<'_>, negative: bool, magnitude_le: &[u8]) -> Option<String> {
    // The conversion is quadratic: refuse what the core refuses everywhere else.
    (magnitude_le.len() <= bignum::MAX_CONVERTIBLE_BYTES)
        .then(|| py.detach(|| bignum::le_bytes_to_decimal(negative, magnitude_le)))
}
