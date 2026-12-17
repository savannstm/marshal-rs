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
use pyo3::{PyTraverseError, PyVisit, exceptions::PyValueError, prelude::*, types::PyBytes};

/// Low-level byte emitter. Links and container lengths are supplied by the caller.
#[pyclass(module = "marshal_rs")]
pub struct Writer {
    bytes: Vec<u8>,
    capacity: Option<usize>,
    sink: Option<Py<PyAny>>,
}

impl Sink for Writer {
    type Error = PyErr;
    fn write(&mut self, bytes: &[u8]) -> PyResult<()> {
        if self.capacity.is_some_and(|cap| bytes.len() > cap - self.bytes.len()) {
            return Err(WriteError::new_err("output buffer capacity exceeded"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
}

impl Writer {
    /// Runs `write`, leaving nothing of a token that does not fit or that the sink refuses. A sink gets the whole
    /// token in one call, so it never holds half of one that failed before it.
    fn emit(&mut self, write: impl FnOnce(&mut Emit<&mut Self>) -> PyResult<()>) -> PyResult<()> {
        let len = self.bytes.len();
        write(&mut Emit::new(&mut *self)).inspect_err(|_| self.bytes.truncate(len))?;
        let Some(sink) = &self.sink else {
            return Ok(());
        };
        // With a sink, `bytes` holds only the token just written.
        let token = core::mem::take(&mut self.bytes);
        if token.is_empty() {
            return Ok(());
        }
        Python::attach(|py| {
            let written = sink
                .bind(py)
                .call_method1("write", (PyBytes::new(py, &token),))?
                .extract::<usize>()?;
            if written == token.len() {
                Ok(())
            } else {
                Err(WriteError::new_err("sink did not take all the bytes"))
            }
        })
    }
}

// `Emit::write_nil` and the like are not general enough over the borrow `emit` takes.
#[allow(clippy::redundant_closure_for_method_calls)]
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
        self.emit(|out| out.write_header())
    }
    fn write_byte(&mut self, byte: u8) -> PyResult<()> {
        self.emit(|out| out.write_byte(byte))
    }
    fn write_bytes(&mut self, bytes: &[u8]) -> PyResult<()> {
        self.emit(|out| out.write_bytes(bytes))
    }
    fn write_tag(&mut self, tag: u8) -> PyResult<()> {
        self.emit(|out| out.write_tag(Tag::from_byte(tag).ok_or_else(|| PyValueError::new_err("unknown Marshal tag"))?))
    }
    fn write_int(&mut self, value: i32) -> PyResult<()> {
        self.emit(|out| out.write_int(value))
    }
    fn write_len(&mut self, len: u32) -> PyResult<()> {
        crate::checked_len(len as usize)?;
        self.emit(|out| out.write_len(len))
    }
    fn write_chunk(&mut self, bytes: &[u8]) -> PyResult<()> {
        self.emit(|out| out.write_chunk(checked(bytes)?))
    }
    fn write_nil(&mut self) -> PyResult<()> {
        self.emit(|out| out.write_nil())
    }
    fn write_bool(&mut self, value: bool) -> PyResult<()> {
        self.emit(|out| out.write_bool(value))
    }
    fn write_fixnum(&mut self, value: i32) -> PyResult<()> {
        self.emit(|out| out.write_fixnum(value))
    }
    fn write_bignum(&mut self, negative: bool, magnitude_le: &[u8]) -> PyResult<()> {
        self.emit(|out| out.write_bignum(negative, checked(magnitude_le)?))
    }
    fn write_float(&mut self, ascii: &[u8]) -> PyResult<()> {
        self.emit(|out| out.write_float(checked(ascii)?))
    }
    fn write_string_bytes(&mut self, bytes: &[u8]) -> PyResult<()> {
        self.emit(|out| out.write_string_bytes(checked(bytes)?))
    }
    fn write_regexp(&mut self, source: &[u8], options: u8) -> PyResult<()> {
        self.emit(|out| out.write_regexp(checked(source)?, options))
    }
    fn write_class_name(&mut self, bytes: &[u8]) -> PyResult<()> {
        self.emit(|out| out.write_class_name(checked(bytes)?))
    }
    fn write_module_name(&mut self, bytes: &[u8], old: bool) -> PyResult<()> {
        self.emit(|out| out.write_module_name(checked(bytes)?, old))
    }
    fn write_symbol_new(&mut self, bytes: &[u8]) -> PyResult<()> {
        self.emit(|out| out.write_symbol_new(checked(bytes)?))
    }
    fn write_symbol_link(&mut self, idx: u32) -> PyResult<()> {
        crate::checked_len(idx as usize)?;
        self.emit(|out| out.write_symbol_link(idx))
    }
    fn write_object_link(&mut self, idx: u32) -> PyResult<()> {
        crate::checked_len(idx as usize)?;
        self.emit(|out| out.write_object_link(idx))
    }
    fn write_array_header(&mut self, len: u32) -> PyResult<()> {
        crate::checked_len(len as usize)?;
        self.emit(|out| out.write_array_header(len))
    }
    fn write_hash_header(&mut self, len: u32, has_default: bool) -> PyResult<()> {
        crate::checked_len(len as usize)?;
        self.emit(|out| out.write_hash_header(len, has_default))
    }
    fn write_ivar_wrap_tag(&mut self) -> PyResult<()> {
        self.emit(|out| out.write_ivar_wrap_tag())
    }
    fn write_extended_tag(&mut self) -> PyResult<()> {
        self.emit(|out| out.write_extended_tag())
    }
    fn write_uclass_tag(&mut self) -> PyResult<()> {
        self.emit(|out| out.write_uclass_tag())
    }
}
