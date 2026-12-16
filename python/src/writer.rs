//! Write a Marshal stream into a bounded buffer.
//!
//! ```python
//! from marshal_rs import Writer
//! writer = Writer(capacity=16)
//! writer.write_header()
//! writer.write_fixnum(1)
//! print(writer.written())
//! ```

use crate::{checked, error::WriteError};
use marshal_rs::{Sink, Tag, Writer as Emit};
use pyo3::{
    PyTraverseError, PyVisit,
    exceptions::PyValueError,
    prelude::*,
    types::{PyBytes, PyMemoryView, PySlice},
};

/// Low-level byte emitter. Links and container lengths are supplied by the caller.
#[pyclass(module = "marshal_rs")]
pub struct Writer {
    bytes: Vec<u8>,
    capacity: Option<usize>,
    sink: Option<Py<PyAny>>,
}

impl Sink for &mut Writer {
    type Error = PyErr;
    fn write(&mut self, bytes: &[u8]) -> PyResult<()> {
        if let Some(sink) = &self.sink {
            if bytes.is_empty() {
                return Ok(());
            }
            return Python::attach(|py| {
                let sink = sink.bind(py);
                let buf = PyBytes::new(py, bytes);
                let n = sink.call_method1("write", (&buf,))?.extract::<usize>()?;
                if n == 0 || n > bytes.len() {
                    return Err(WriteError::new_err("sink returned an invalid byte count"));
                }
                if n == bytes.len() {
                    return Ok(());
                }
                let view = PyMemoryView::from(&buf)?;
                let mut offset = n;
                let total = bytes.len();
                while offset < total {
                    let slice =
                        view.call_method1("__getitem__", (PySlice::new(py, offset as isize, total as isize, 1),))?;
                    let n = sink.call_method1("write", (slice,))?.extract::<usize>()?;
                    if n == 0 || n > total - offset {
                        return Err(WriteError::new_err("sink returned an invalid byte count"));
                    }
                    offset += n;
                }
                Ok(())
            });
        }
        if self.capacity.is_some_and(|cap| bytes.len() > cap - self.bytes.len()) {
            return Err(WriteError::new_err("output buffer capacity exceeded"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
}

#[pymethods]
impl Writer {
    #[new]
    #[pyo3(signature=(*,capacity=None,sink=None))]
    fn new(capacity: Option<usize>, sink: Option<Py<PyAny>>) -> PyResult<Self> {
        if sink.is_some() && capacity.is_some() {
            return Err(PyValueError::new_err("choose either sink or capacity"));
        }
        Ok(Self {
            bytes: Vec::new(),
            capacity,
            sink,
        })
    }
    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        visit.call(&self.sink)
    }
    fn __clear__(&mut self) {
        self.sink = None;
    }

    /// Return the bytes emitted so far by an in-memory writer.
    fn written(&self) -> PyResult<&[u8]> {
        if self.sink.is_some() {
            return Err(PyValueError::new_err("output belongs to the sink"));
        }
        Ok(&self.bytes)
    }

    fn write_header(&mut self) -> PyResult<()> {
        Emit::new(self).write_header()
    }
    fn write_byte(&mut self, byte: u8) -> PyResult<()> {
        Emit::new(self).write_byte(byte)
    }
    fn write_bytes(&mut self, bytes: &[u8]) -> PyResult<()> {
        Emit::new(self).write_bytes(bytes)
    }
    fn write_tag(&mut self, tag: u8) -> PyResult<()> {
        Emit::new(self).write_tag(Tag::from_byte(tag).ok_or_else(|| PyValueError::new_err("unknown Marshal tag"))?)
    }
    fn write_int(&mut self, value: i32) -> PyResult<()> {
        Emit::new(self).write_int(value)
    }
    fn write_len(&mut self, len: u32) -> PyResult<()> {
        crate::checked_len(len as usize)?;
        Emit::new(self).write_len(len)
    }
    fn write_chunk(&mut self, bytes: &[u8]) -> PyResult<()> {
        Emit::new(self).write_chunk(checked(bytes)?)
    }
    fn write_nil(&mut self) -> PyResult<()> {
        Emit::new(self).write_nil()
    }
    fn write_bool(&mut self, value: bool) -> PyResult<()> {
        Emit::new(self).write_bool(value)
    }
    fn write_fixnum(&mut self, value: i32) -> PyResult<()> {
        Emit::new(self).write_fixnum(value)
    }
    fn write_bignum(&mut self, negative: bool, magnitude_le: &[u8]) -> PyResult<()> {
        Emit::new(self).write_bignum(negative, checked(magnitude_le)?)
    }
    fn write_float(&mut self, ascii: &[u8]) -> PyResult<()> {
        Emit::new(self).write_float(checked(ascii)?)
    }
    fn write_string_bytes(&mut self, bytes: &[u8]) -> PyResult<()> {
        Emit::new(self).write_string_bytes(checked(bytes)?)
    }
    fn write_regexp(&mut self, source: &[u8], options: u8) -> PyResult<()> {
        Emit::new(self).write_regexp(checked(source)?, options)
    }
    fn write_class_name(&mut self, bytes: &[u8]) -> PyResult<()> {
        Emit::new(self).write_class_name(checked(bytes)?)
    }
    fn write_module_name(&mut self, bytes: &[u8], old: bool) -> PyResult<()> {
        Emit::new(self).write_module_name(checked(bytes)?, old)
    }
    fn write_symbol_new(&mut self, bytes: &[u8]) -> PyResult<()> {
        Emit::new(self).write_symbol_new(checked(bytes)?)
    }
    fn write_symbol_link(&mut self, idx: u32) -> PyResult<()> {
        crate::checked_len(idx as usize)?;
        Emit::new(self).write_symbol_link(idx)
    }
    fn write_object_link(&mut self, idx: u32) -> PyResult<()> {
        crate::checked_len(idx as usize)?;
        Emit::new(self).write_object_link(idx)
    }
    fn write_array_header(&mut self, len: u32) -> PyResult<()> {
        crate::checked_len(len as usize)?;
        Emit::new(self).write_array_header(len)
    }
    fn write_hash_header(&mut self, len: u32, has_default: bool) -> PyResult<()> {
        crate::checked_len(len as usize)?;
        Emit::new(self).write_hash_header(len, has_default)
    }
    fn write_ivar_wrap_tag(&mut self) -> PyResult<()> {
        Emit::new(self).write_ivar_wrap_tag()
    }
    fn write_extended_tag(&mut self) -> PyResult<()> {
        Emit::new(self).write_extended_tag()
    }
    fn write_uclass_tag(&mut self) -> PyResult<()> {
        Emit::new(self).write_uclass_tag()
    }
}
