//! Build and serialize a graph of Ruby objects.
//!
//! ```python
//! import marshal_rs as mrs
//! arena = mrs.Arena()
//! arena.root = arena.push_int(42)
//! print(mrs.dump(arena))
//! ```

use crate::{
    Value, checked,
    error::{EnvelopeError, convert, invalid, require},
    version_id,
};
use marshal_rs::{
    Arena as Graph, RubyVersion,
    ser::{BinaryMode, Envelope},
};
use pyo3::{
    exceptions::{PyIndexError, PyValueError},
    prelude::*,
    types::{PyBytes, PyInt},
};

/// An owned Ruby Marshal graph. A fresh arena has a nil root.
#[pyclass(module = "marshal_rs")]
pub struct Arena(
    pub Graph<'static>,
    // Declared after the graph, so it drops after it: a loaded graph borrows its payloads from these bytes.
    #[allow(dead_code)] Option<Py<PyBytes>>,
);

impl Arena {
    pub const fn owned(graph: Graph<'static>) -> Self {
        Self(graph, None)
    }

    /// A graph loaded from `input`, kept alive beside it instead of copying every payload out.
    pub fn borrowing(graph: Graph<'_>, input: Py<PyBytes>) -> Self {
        // SAFETY: the graph only borrows from `input`'s buffer, which belongs to an immutable `bytes` object that
        // never moves; this struct holds a reference to the object and drops the graph before it.
        let graph = unsafe { core::mem::transmute::<Graph<'_>, Graph<'static>>(graph) };
        Self(graph, Some(input))
    }
}

#[pymethods]
impl Arena {
    #[new]
    #[pyo3(signature=(version=None))]
    fn new(version: Option<&str>) -> PyResult<Self> {
        Ok(Self::owned(
            version
                .map(version_id)
                .transpose()?
                .map_or_else(Graph::builder, Graph::builder_for),
        ))
    }

    #[getter]
    fn version(&self) -> Option<&'static str> {
        self.0.version().map(RubyVersion::name)
    }

    #[getter]
    fn root(slf: &Bound<'_, Self>) -> PyResult<Value> {
        Ok(Value::new(slf, slf.try_borrow()?.0.root()))
    }

    #[setter]
    fn set_root(slf: &Bound<'_, Self>, value: &Value) -> PyResult<()> {
        require("set_root", slf.try_borrow_mut()?.0.set_root(value.in_arena(slf)?))
    }

    fn __len__(&self) -> usize {
        self.0.len()
    }

    #[allow(clippy::unused_self)]
    const fn __bool__(&self) -> bool {
        true
    }
    fn __contains__(&self, id: &Bound<'_, PyAny>) -> bool {
        id.extract::<u32>().is_ok_and(|id| self.0.contains(id))
    }

    fn __getitem__(slf: &Bound<'_, Self>, id: u32) -> PyResult<Value> {
        if !slf.try_borrow()?.0.contains(id) {
            return Err(PyIndexError::new_err("invalid value id"));
        }
        Ok(Value::new(slf, id))
    }

    #[getter]
    const fn mantissa_bytes(&self) -> Option<bool> {
        self.0.mantissa_bytes()
    }
    #[setter]
    const fn set_mantissa_bytes(&mut self, mode: Option<bool>) {
        self.0.set_mantissa_bytes(mode);
    }

    #[getter]
    fn symbol_count(&self) -> usize {
        self.0.symbol_count()
    }
    #[getter]
    fn blob_count(&self) -> usize {
        self.0.blob_count()
    }

    fn symbol_bytes(&self, index: u32) -> PyResult<&[u8]> {
        Ok(self.0.symbol_bytes(self.symbol_index(index)?))
    }
    fn symbol_str(&self, index: u32) -> PyResult<Option<&str>> {
        Ok(self.0.symbol_str(self.symbol_index(index)?))
    }
    fn symbol_encoding(&self, index: u32) -> PyResult<u8> {
        Ok(self.0.symbol_encoding(self.symbol_index(index)?))
    }
    fn symbol_custom_encoding(&self, index: u32) -> PyResult<Option<&[u8]>> {
        Ok(self.0.symbol_custom_encoding(self.symbol_index(index)?))
    }
    fn symbol_effective_encoding(&self, index: u32) -> PyResult<u8> {
        Ok(self.0.symbol_effective_encoding(self.symbol_index(index)?))
    }
    fn symbol_unusual_tag(&self, index: u32) -> PyResult<Option<&[u8]>> {
        Ok(self.0.symbol_unusual_tag(self.symbol_index(index)?))
    }
    fn blob(&self, index: u32) -> PyResult<&[u8]> {
        if index as usize >= self.0.blob_count() {
            return Err(PyIndexError::new_err("invalid blob index"));
        }
        Ok(self.0.blob(index))
    }

    /// Rewrite reachable values for another Ruby. Failures leave the arena unchanged.
    #[pyo3(signature=(version, *, untagged=None))]
    fn convert_to(&mut self, py: Python<'_>, version: &str, untagged: Option<&[u8]>) -> PyResult<()> {
        let target = version_id(version)?;
        let name = untagged.map(checked).transpose()?;
        py.detach(|| self.0.convert_to(target, name))
            .map_err(|e| convert(py, e))
    }

    /// Export a tagged document. Shared nodes expand and cycles raise `EnvelopeError`.
    #[pyo3(signature=(*,binary="bytes"))]
    fn to_envelope(&self, py: Python<'_>, binary: &str) -> PyResult<Py<PyAny>> {
        let binary = match binary {
            "bytes" => BinaryMode::Bytes,
            "base64" => BinaryMode::Base64,
            _ => return Err(PyValueError::new_err("expected 'bytes' or 'base64'")),
        };
        pythonize::pythonize(py, &Envelope { arena: &self.0, binary })
            .map(Bound::unbind)
            .map_err(|e| EnvelopeError::new_err(e.to_string()))
    }

    /// Build a new unversioned graph from a bytes or Base64 envelope.
    #[staticmethod]
    fn from_envelope(document: &Bound<'_, PyAny>) -> PyResult<Self> {
        pythonize::depythonize(document)
            .map(Self::owned)
            .map_err(|e| EnvelopeError::new_err(e.to_string()))
    }

    /// Choose Ruby fixnum or bignum without converting through a decimal string.
    fn push_int(slf: &Bound<'_, Self>, value: &Bound<'_, PyInt>) -> PyResult<Value> {
        if let Ok(n) = value.extract::<i32>() {
            return Self::push_fixnum(slf, n);
        }
        let negative = value.lt(0)?;
        let size = crate::checked_len(value.call_method0("bit_length")?.extract::<usize>()?.div_ceil(8))?;
        let bytes = value.abs()?.call_method1("to_bytes", (size, "little"))?;
        Self::push_bignum(slf, negative, bytes.extract()?)
    }

    fn push_nil(slf: &Bound<'_, Self>) -> PyResult<Value> {
        let id = slf.try_borrow_mut()?.0.push_nil();
        Ok(Value::new(slf, id))
    }

    fn push_bool(slf: &Bound<'_, Self>, value: bool) -> PyResult<Value> {
        let id = slf.try_borrow_mut()?.0.push_bool(value);
        Ok(Value::new(slf, id))
    }

    fn push_fixnum(slf: &Bound<'_, Self>, value: i32) -> PyResult<Value> {
        let id = slf.try_borrow_mut()?.0.push_fixnum(value);
        Ok(Value::new(slf, id))
    }

    fn push_bignum(slf: &Bound<'_, Self>, negative: bool, magnitude_le: &[u8]) -> PyResult<Value> {
        let id = slf
            .try_borrow_mut()?
            .0
            .push_bignum(negative, checked(magnitude_le)?.to_vec());
        Ok(Value::new(slf, id))
    }

    fn push_float(slf: &Bound<'_, Self>, ascii: &[u8]) -> PyResult<Value> {
        let id = slf.try_borrow_mut()?.0.push_float(checked(ascii)?.to_vec());
        Ok(Value::new(slf, id))
    }

    fn push_f64(slf: &Bound<'_, Self>, value: f64) -> PyResult<Value> {
        let id = slf.try_borrow_mut()?.0.push_f64(value);
        Ok(Value::new(slf, id))
    }

    fn push_bytes(slf: &Bound<'_, Self>, data: &[u8]) -> PyResult<Value> {
        let id = slf.try_borrow_mut()?.0.push_bytes(checked(data)?.to_vec());
        Ok(Value::new(slf, id))
    }

    /// Store text with the UTF-8 tag, or as untagged bytes for Ruby 1.8.
    fn push_string(slf: &Bound<'_, Self>, text: String) -> PyResult<Value> {
        checked(text.as_bytes())?;
        let id = slf.try_borrow_mut()?.0.push_string(text);
        Ok(Value::new(slf, id))
    }

    fn push_str_with_encoding(slf: &Bound<'_, Self>, data: &[u8], encoding_id: u8) -> PyResult<Value> {
        let id = slf
            .try_borrow_mut()?
            .0
            .push_str_with_encoding(checked(data)?.to_vec(), encoding_id)
            .ok_or_else(|| invalid("push_str_with_encoding"))?;
        Ok(Value::new(slf, id))
    }

    fn push_str_with_encoding_name(slf: &Bound<'_, Self>, data: &[u8], encoding_name: &[u8]) -> PyResult<Value> {
        let id = slf
            .try_borrow_mut()?
            .0
            .push_str_with_encoding_name(checked(data)?.to_vec(), checked(encoding_name)?);
        Ok(Value::new(slf, id))
    }

    fn push_symbol(slf: &Bound<'_, Self>, data: &[u8]) -> PyResult<Value> {
        let id = slf.try_borrow_mut()?.0.push_symbol(checked(data)?.to_vec());
        Ok(Value::new(slf, id))
    }

    fn push_symbol_with_encoding(slf: &Bound<'_, Self>, data: &[u8], encoding_id: u8) -> PyResult<Value> {
        let id = slf
            .try_borrow_mut()?
            .0
            .push_symbol_with_encoding(checked(data)?.to_vec(), encoding_id)
            .ok_or_else(|| invalid("push_symbol_with_encoding"))?;
        Ok(Value::new(slf, id))
    }

    fn push_symbol_with_encoding_name(slf: &Bound<'_, Self>, data: &[u8], encoding_name: &[u8]) -> PyResult<Value> {
        let id = slf
            .try_borrow_mut()?
            .0
            .push_symbol_with_encoding_name(checked(data)?.to_vec(), checked(encoding_name)?)
            .ok_or_else(|| invalid("push_symbol_with_encoding_name"))?;
        Ok(Value::new(slf, id))
    }

    fn push_regexp(slf: &Bound<'_, Self>, source: &[u8], options: u8) -> PyResult<Value> {
        let id = slf.try_borrow_mut()?.0.push_regexp(checked(source)?.to_vec(), options);
        Ok(Value::new(slf, id))
    }

    fn push_regexp_with_encoding_name(
        slf: &Bound<'_, Self>,
        source: &[u8],
        options: u8,
        encoding_name: &[u8],
    ) -> PyResult<Value> {
        let id = slf.try_borrow_mut()?.0.push_regexp_with_encoding_name(
            checked(source)?.to_vec(),
            options,
            checked(encoding_name)?,
        );
        Ok(Value::new(slf, id))
    }

    fn push_class(slf: &Bound<'_, Self>, path: &[u8]) -> PyResult<Value> {
        let id = slf
            .try_borrow_mut()?
            .0
            .push_class(checked(path)?.to_vec())
            .ok_or_else(|| invalid("push_class"))?;
        Ok(Value::new(slf, id))
    }
    #[pyo3(signature=(path,old=false))]
    fn push_module(slf: &Bound<'_, Self>, path: &[u8], old: bool) -> PyResult<Value> {
        let id = slf
            .try_borrow_mut()?
            .0
            .push_module(checked(path)?.to_vec(), old)
            .ok_or_else(|| invalid("push_module"))?;
        Ok(Value::new(slf, id))
    }

    fn push_user_marshal(slf: &Bound<'_, Self>, class_: &[u8], body: &Value) -> PyResult<Value> {
        let id = slf
            .try_borrow_mut()?
            .0
            .push_user_marshal(checked(class_)?.to_vec(), body.in_arena(slf)?)
            .ok_or_else(|| invalid("push_user_marshal"))?;
        Ok(Value::new(slf, id))
    }

    fn push_data(slf: &Bound<'_, Self>, class_: &[u8], body: &Value) -> PyResult<Value> {
        let id = slf
            .try_borrow_mut()?
            .0
            .push_data(checked(class_)?.to_vec(), body.in_arena(slf)?)
            .ok_or_else(|| invalid("push_data"))?;
        Ok(Value::new(slf, id))
    }

    fn push_array(slf: &Bound<'_, Self>, elements: &Bound<'_, PyAny>) -> PyResult<Value> {
        let cap = elements.len().unwrap_or(0).min(1024);
        let mut ids = Vec::with_capacity(cap);
        for item in elements.try_iter()? {
            ids.push(item?.cast::<Value>()?.get().in_arena(slf)?);
        }
        crate::checked_len(ids.len())?;
        let id = slf
            .try_borrow_mut()?
            .0
            .push_array(&ids)
            .ok_or_else(|| invalid("push_array"))?;
        Ok(Value::new(slf, id))
    }

    #[pyo3(signature=(pairs,default=None))]
    fn push_hash(slf: &Bound<'_, Self>, pairs: &Bound<'_, PyAny>, default: Option<&Value>) -> PyResult<Value> {
        let cap = pairs.len().unwrap_or(0).min(1024);
        let mut ids = Vec::with_capacity(cap);
        for pair in pairs.try_iter()? {
            let (key, value) = pair?.extract::<(Bound<'_, Value>, Bound<'_, Value>)>()?;
            ids.push((key.get().in_arena(slf)?, value.get().in_arena(slf)?));
        }
        crate::checked_len(ids.len())?;
        let default = default.map(|v| v.in_arena(slf)).transpose()?;
        let id = slf
            .try_borrow_mut()?
            .0
            .push_hash(&ids, default)
            .ok_or_else(|| invalid("push_hash"))?;
        Ok(Value::new(slf, id))
    }

    fn push_object(slf: &Bound<'_, Self>, class_: &[u8], members: &Bound<'_, PyAny>) -> PyResult<Value> {
        let members = member_ids(slf, members)?;
        let id = slf
            .try_borrow_mut()?
            .0
            .push_object(checked(class_)?.to_vec(), &members)
            .ok_or_else(|| invalid("push_object"))?;
        Ok(Value::new(slf, id))
    }
    fn push_struct(slf: &Bound<'_, Self>, class_: &[u8], members: &Bound<'_, PyAny>) -> PyResult<Value> {
        let members = member_ids(slf, members)?;
        let id = slf
            .try_borrow_mut()?
            .0
            .push_struct(checked(class_)?.to_vec(), &members)
            .ok_or_else(|| invalid("push_struct"))?;
        Ok(Value::new(slf, id))
    }
}

impl Arena {
    fn symbol_index(&self, index: u32) -> PyResult<u32> {
        if index as usize >= self.0.symbol_count() {
            return Err(PyIndexError::new_err("invalid symbol index"));
        }
        Ok(index)
    }
}

fn member_ids(slf: &Bound<'_, Arena>, members: &Bound<'_, PyAny>) -> PyResult<Vec<(Vec<u8>, u32)>> {
    let cap = members.len().unwrap_or(0).min(1024);
    let mut ids = Vec::with_capacity(cap);
    for pair in members.try_iter()? {
        let (name, value) = pair?.extract::<(Bound<'_, PyBytes>, Bound<'_, Value>)>()?;
        ids.push((checked(name.as_bytes())?.to_vec(), value.get().in_arena(slf)?));
    }
    crate::checked_len(ids.len())?;
    Ok(ids)
}
