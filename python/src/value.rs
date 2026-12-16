//! Inspect and edit values in their owning arena.
//!
//! ```python
//! import marshal_rs as mrs
//! arena = mrs.load(bytes.fromhex("04 08 69 06"))
//! arena.root.set_fixnum(42)
//! assert arena.root.as_int() == 42
//! ```

use crate::{
    Arena, checked,
    error::{EnvelopeError, invalid, require},
};
use marshal_rs::ValueRef;
use pyo3::{
    exceptions::PyValueError,
    prelude::*,
    types::{PyBytes, PyDict, PyInt},
};

/// A live handle identified by its arena and node id.
#[pyclass(frozen, module = "marshal_rs")]
pub struct Value {
    #[pyo3(get)]
    arena: Py<Arena>,
    #[pyo3(get)]
    id: u32,
}

impl Value {
    pub fn new(owner: &Bound<'_, Arena>, id: u32) -> Self {
        Self {
            arena: owner.clone().unbind(),
            id,
        }
    }
    pub fn in_arena(&self, owner: &Bound<'_, Arena>) -> PyResult<u32> {
        if !self.arena.is(owner) {
            return Err(PyValueError::new_err("value belongs to another arena"));
        }
        Ok(self.id)
    }
    fn child(&self, py: Python<'_>, v: ValueRef<'_, '_>) -> Self {
        Self::new(self.arena.bind(py), v.id())
    }
}

#[pymethods]
impl Value {
    fn __eq__<'py>(&self, py: Python<'py>, other: &Bound<'py, PyAny>) -> Bound<'py, PyAny> {
        let Ok(other) = other.cast::<Self>() else {
            return py.NotImplemented().into_bound(py);
        };
        let other = other.get();
        let eq = self.arena.is(&other.arena) && self.id == other.id;
        pyo3::types::PyBool::new(py, eq).to_owned().into_any()
    }
    fn __hash__(&self) -> usize {
        self.arena.as_ptr() as usize ^ self.id as usize
    }

    const fn __bool__(&self) -> bool {
        true
    }

    #[getter]
    fn kind<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        static KIND: pyo3::sync::PyOnceLock<Py<PyAny>> = pyo3::sync::PyOnceLock::new();
        let kind = ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).kind();
        let cls = KIND.get_or_try_init(py, || py.import("marshal_rs")?.getattr("Kind").map(Bound::unbind))?;
        cls.bind(py).call1((kind as u8,))
    }

    #[getter]
    fn class_id(&self, py: Python<'_>) -> PyResult<Option<u32>> {
        Ok(self.arena.try_borrow(py)?.0.class_of(self.id))
    }

    fn extension_ids(&self, py: Python<'_>) -> PyResult<Vec<u32>> {
        Ok(self.arena.try_borrow(py)?.0.extensions_of(self.id).collect())
    }

    fn extensions<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyBytes>>> {
        let arena = self.arena.try_borrow(py)?;
        Ok(ValueRef::new(&arena.0, self.id)
            .extensions()
            .map(|b| PyBytes::new(py, b))
            .collect())
    }

    fn custom_encoding<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyBytes>>> {
        let arena = self.arena.try_borrow(py)?;
        let value = ValueRef::new(&arena.0, self.id);
        let name = (value.encoding_id() == Some(marshal_rs::ENCODING_CUSTOM))
            .then(|| value.encoding_name())
            .flatten();
        Ok(name.map(|b| PyBytes::new(py, b)))
    }

    /// Serialize this subtree with Base64 binary payloads.
    fn to_envelope(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let arena = self.arena.try_borrow(py)?;
        pythonize::pythonize(py, &ValueRef::new(&arena.0, self.id))
            .map(Bound::unbind)
            .map_err(|e| EnvelopeError::new_err(e.to_string()))
    }

    /// Return the complete Python integer, including arbitrarily large bignums.
    fn as_int<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        let arena = self.arena.try_borrow(py)?;
        let value = ValueRef::new(&arena.0, self.id);
        if let Some(n) = value.as_i64() {
            return Ok(Some(n.into_pyobject(py)?.into_any()));
        }
        let Some((negative, bytes)) = value.as_bignum_bytes() else {
            return Ok(None);
        };
        let number = py
            .get_type::<PyInt>()
            .call_method1("from_bytes", (PyBytes::new(py, bytes), "little"))?;
        Ok(Some(if negative { number.neg()? } else { number }))
    }

    fn is_nil(&self, py: Python<'_>) -> PyResult<bool> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).is_nil())
    }
    fn class_name<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyBytes>>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .class_name()
            .map(|b| PyBytes::new(py, b)))
    }
    fn is_user_class(&self, py: Python<'_>) -> PyResult<bool> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).is_user_class())
    }
    fn compare_by_identity(&self, py: Python<'_>) -> PyResult<bool> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).compare_by_identity())
    }
    fn as_bool(&self, py: Python<'_>) -> PyResult<Option<bool>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).as_bool())
    }
    fn as_i64(&self, py: Python<'_>) -> PyResult<Option<i64>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).as_i64())
    }
    fn as_bignum_bytes<'py>(&self, py: Python<'py>) -> PyResult<Option<(bool, Bound<'py, PyBytes>)>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .as_bignum_bytes()
            .map(|(sign, b)| (sign, PyBytes::new(py, b))))
    }
    fn as_bigint_decimal(&self, py: Python<'_>) -> PyResult<Option<String>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).as_bigint_decimal())
    }
    fn as_f64(&self, py: Python<'_>) -> PyResult<Option<f64>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).as_f64())
    }
    fn as_float_text(&self, py: Python<'_>) -> PyResult<Option<Vec<u8>>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).as_float_text())
    }
    fn as_bytes<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyBytes>>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .as_bytes()
            .map(|b| PyBytes::new(py, b)))
    }
    fn as_str(&self, py: Python<'_>) -> PyResult<Option<String>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .as_str()
            .map(str::to_owned))
    }
    fn encoding_id(&self, py: Python<'_>) -> PyResult<Option<u8>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).encoding_id())
    }
    fn encoding_name<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyBytes>>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .encoding_name()
            .map(|b| PyBytes::new(py, b)))
    }
    fn symbol_tag(&self, py: Python<'_>) -> PyResult<Option<u8>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).symbol_tag())
    }
    fn as_symbol_bytes<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyBytes>>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .as_symbol_bytes()
            .map(|b| PyBytes::new(py, b)))
    }
    fn as_regexp<'py>(&self, py: Python<'py>) -> PyResult<Option<(Bound<'py, PyBytes>, u8)>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .as_regexp()
            .map(|(b, opt)| (PyBytes::new(py, b), opt)))
    }
    fn as_path<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyBytes>>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .as_path()
            .map(|b| PyBytes::new(py, b)))
    }
    fn is_old_module(&self, py: Python<'_>) -> PyResult<bool> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).is_old_module())
    }
    fn is_data(&self, py: Python<'_>) -> PyResult<bool> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).is_data())
    }
    fn is_user_marshal(&self, py: Python<'_>) -> PyResult<bool> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).is_user_marshal())
    }
    fn is_user_defined(&self, py: Python<'_>) -> PyResult<bool> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).is_user_defined())
    }
    fn __len__(&self, py: Python<'_>) -> PyResult<usize> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).len())
    }
    fn is_empty(&self, py: Python<'_>) -> PyResult<bool> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id).is_empty())
    }

    fn body(&self, py: Python<'_>) -> PyResult<Option<Self>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .body()
            .map(|v| self.child(py, v)))
    }
    fn default_value(&self, py: Python<'_>) -> PyResult<Option<Self>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .default_value()
            .map(|v| self.child(py, v)))
    }
    fn at(&self, py: Python<'_>, index: usize) -> PyResult<Option<Self>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .at(index)
            .map(|v| self.child(py, v)))
    }
    fn lookup_symbol(&self, py: Python<'_>, name: &str) -> PyResult<Option<Self>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .lookup_symbol(name)
            .map(|v| self.child(py, v)))
    }

    /// Look up a member by text or bytes, with or without the leading @.
    fn get(&self, py: Python<'_>, name: &Bound<'_, PyAny>) -> PyResult<Option<Self>> {
        let arena = self.arena.try_borrow(py)?;
        let value = ValueRef::new(&arena.0, self.id);
        Ok(if let Ok(bytes) = name.cast::<PyBytes>() {
            value.get_bytes(bytes.as_bytes())
        } else {
            value.get(name.extract()?)
        }
        .map(|v| self.child(py, v)))
    }

    /// Find the first matching hash entry, including keys from another arena.
    fn lookup(&self, py: Python<'_>, key: &Self) -> PyResult<Option<Self>> {
        let arena = self.arena.try_borrow(py)?;
        let other = key.arena.try_borrow(py)?;
        Ok(ValueRef::new(&arena.0, self.id)
            .lookup(ValueRef::new(&other.0, key.id))
            .map(|v| self.child(py, v)))
    }

    fn symbol_index<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let result = PyDict::new(py);
        let arena = self.arena.try_borrow(py)?;
        for (name, v) in ValueRef::new(&arena.0, self.id).symbol_index() {
            result.set_item(PyBytes::new(py, name), self.child(py, v))?;
        }
        Ok(result)
    }

    fn entry_at(&self, py: Python<'_>, index: usize) -> PyResult<Option<(Self, Self)>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .entry_at(index)
            .map(|(k, v)| (self.child(py, k), self.child(py, v))))
    }

    fn member_at<'py>(&self, py: Python<'py>, index: usize) -> PyResult<Option<(Bound<'py, PyBytes>, Self)>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .member_at(index)
            .map(|(k, v)| (PyBytes::new(py, k), self.child(py, v))))
    }

    fn extra_ivars<'py>(&self, py: Python<'py>) -> PyResult<Vec<(Bound<'py, PyBytes>, Self)>> {
        Ok(ValueRef::new(&self.arena.try_borrow(py)?.0, self.id)
            .extra_ivars()
            .map(|(k, v)| (PyBytes::new(py, k), self.child(py, v)))
            .collect())
    }

    fn array<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        items_helper(slf.py())?.call1((slf.getattr("at")?,))
    }
    fn entries<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        items_helper(slf.py())?.call1((slf.getattr("entry_at")?,))
    }
    fn members<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        items_helper(slf.py())?.call1((slf.getattr("member_at")?,))
    }

    fn set_user_class(&self, py: Python<'_>, class_: &[u8]) -> PyResult<()> {
        require(
            self.arena
                .try_borrow_mut(py)?
                .0
                .set_user_class(self.id, checked(class_)?.to_vec()),
        )
    }
    fn set_compare_by_identity(&self, py: Python<'_>) -> PyResult<()> {
        require(self.arena.try_borrow_mut(py)?.0.set_compare_by_identity(self.id))
    }
    fn clear_user_class(&self, py: Python<'_>) -> PyResult<()> {
        require(self.arena.try_borrow_mut(py)?.0.clear_user_class(self.id))
    }
    fn set_user_defined(&self, py: Python<'_>, class_: &[u8]) -> PyResult<()> {
        require(
            self.arena
                .try_borrow_mut(py)?
                .0
                .set_user_defined(self.id, checked(class_)?.to_vec()),
        )
    }
    fn push_extension(&self, py: Python<'_>, module: &[u8]) -> PyResult<()> {
        require(
            self.arena
                .try_borrow_mut(py)?
                .0
                .push_extension(self.id, checked(module)?.to_vec()),
        )
    }
    fn push_extra_ivar(&self, py: Python<'_>, name: &[u8], value: &Self) -> PyResult<()> {
        require(self.arena.try_borrow_mut(py)?.0.push_extra_ivar(
            self.id,
            checked(name)?,
            value.in_arena(self.arena.bind(py))?,
        ))
    }
    fn set_encoding(&self, py: Python<'_>, encoding_id: u8) -> PyResult<()> {
        require(self.arena.try_borrow_mut(py)?.0.set_encoding(self.id, encoding_id))
    }
    fn set_encoding_name(&self, py: Python<'_>, name: &[u8]) -> PyResult<()> {
        require(
            self.arena
                .try_borrow_mut(py)?
                .0
                .set_encoding_name(self.id, checked(name)?),
        )
    }
    /// Replace a fixnum in place and return its old value.
    fn set_fixnum(&self, py: Python<'_>, value: i32) -> PyResult<i32> {
        self.arena
            .try_borrow_mut(py)?
            .0
            .set_fixnum_value(self.id, value)
            .ok_or_else(invalid)
    }
    fn set_bytes_content(&self, py: Python<'_>, data: &[u8]) -> PyResult<u32> {
        self.arena
            .try_borrow_mut(py)?
            .0
            .set_bytes_content(self.id, checked(data)?.to_vec())
            .ok_or_else(invalid)
    }
    fn set_string_text(&self, py: Python<'_>, text: String) -> PyResult<u32> {
        checked(text.as_bytes())?;
        self.arena
            .try_borrow_mut(py)?
            .0
            .set_string_text(self.id, text)
            .ok_or_else(invalid)
    }
    fn set_str_content(&self, py: Python<'_>, data: &[u8]) -> PyResult<u32> {
        self.arena
            .try_borrow_mut(py)?
            .0
            .set_str_content(self.id, checked(data)?.to_vec())
            .ok_or_else(invalid)
    }
    fn set_str_with_encoding(&self, py: Python<'_>, data: &[u8], encoding_id: u8) -> PyResult<u32> {
        self.arena
            .try_borrow_mut(py)?
            .0
            .set_str_with_encoding(self.id, checked(data)?.to_vec(), encoding_id)
            .ok_or_else(invalid)
    }
    fn take_bytes_content(&self, py: Python<'_>) -> PyResult<Vec<u8>> {
        self.arena
            .try_borrow_mut(py)?
            .0
            .take_bytes_content(self.id)
            .ok_or_else(invalid)
    }
    fn take_bignum_magnitude(&self, py: Python<'_>) -> PyResult<Vec<u8>> {
        self.arena
            .try_borrow_mut(py)?
            .0
            .take_bignum_magnitude(self.id)
            .ok_or_else(invalid)
    }
    fn take_regexp_source(&self, py: Python<'_>) -> PyResult<Vec<u8>> {
        self.arena
            .try_borrow_mut(py)?
            .0
            .take_regexp_source(self.id)
            .ok_or_else(invalid)
    }
    /// Return the path and replace the node with nil.
    fn take_class_path(&self, py: Python<'_>) -> PyResult<Vec<u8>> {
        self.arena
            .try_borrow_mut(py)?
            .0
            .take_class_path(self.id)
            .ok_or_else(invalid)
    }
    /// Return the path and replace the node with nil.
    fn take_module_path(&self, py: Python<'_>) -> PyResult<Vec<u8>> {
        self.arena
            .try_borrow_mut(py)?
            .0
            .take_module_path(self.id)
            .ok_or_else(invalid)
    }
    fn set_array_value(&self, py: Python<'_>, index: usize, value: &Self) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_array_value(self.id, index, value.in_arena(self.arena.bind(py))?)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_array_string(&self, py: Python<'_>, index: usize, value: String) -> PyResult<Self> {
        checked(value.as_bytes())?;
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_array_string(self.id, index, value)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_array_bytes(&self, py: Python<'_>, index: usize, value: &[u8]) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_array_bytes(self.id, index, checked(value)?.to_vec())
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_array_symbol(&self, py: Python<'_>, index: usize, value: &[u8]) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_array_symbol(self.id, index, checked(value)?.to_vec())
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_array_fixnum(&self, py: Python<'_>, index: usize, value: i32) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_array_fixnum(self.id, index, value)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_array_bool(&self, py: Python<'_>, index: usize, value: bool) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_array_bool(self.id, index, value)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_member_value(&self, py: Python<'_>, name: &[u8], value: &Self) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_member_value(self.id, checked(name)?, value.in_arena(self.arena.bind(py))?)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_member_string(&self, py: Python<'_>, name: &[u8], value: String) -> PyResult<Self> {
        checked(value.as_bytes())?;
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_member_string(self.id, checked(name)?, value)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_member_bytes(&self, py: Python<'_>, name: &[u8], value: &[u8]) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_member_bytes(self.id, checked(name)?, checked(value)?.to_vec())
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_member_symbol(&self, py: Python<'_>, name: &[u8], value: &[u8]) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_member_symbol(self.id, checked(name)?, checked(value)?.to_vec())
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_member_fixnum(&self, py: Python<'_>, name: &[u8], value: i32) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_member_fixnum(self.id, checked(name)?, value)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_member_bool(&self, py: Python<'_>, name: &[u8], value: bool) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_member_bool(self.id, checked(name)?, value)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_hash_key(&self, py: Python<'_>, index: usize, value: &Self) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_hash_key(self.id, index, value.in_arena(self.arena.bind(py))?)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_hash_value(&self, py: Python<'_>, index: usize, value: &Self) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_hash_value(self.id, index, value.in_arena(self.arena.bind(py))?)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
    fn set_hash_default(&self, py: Python<'_>, value: &Self) -> PyResult<Self> {
        let id = self
            .arena
            .try_borrow_mut(py)?
            .0
            .set_hash_default(self.id, value.in_arena(self.arena.bind(py))?)
            .ok_or_else(invalid)?;
        Ok(Self::new(self.arena.bind(py), id))
    }
}

fn items_helper(py: Python<'_>) -> PyResult<&Bound<'_, PyAny>> {
    static ITEMS: pyo3::sync::PyOnceLock<Py<PyAny>> = pyo3::sync::PyOnceLock::new();
    Ok(ITEMS
        .get_or_try_init(py, || py.import("marshal_rs")?.getattr("_items").map(Bound::unbind))?
        .bind(py))
}
