//! Read one Marshal token at a time without building an arena.
//!
//! ```python
//! from marshal_rs import Reader
//! reader = Reader(bytes.fromhex("04 08 69 06"))
//! print(reader.next_token())
//! ```

use crate::{error::read, version_id};
use marshal_rs::{ReadError, Reader as Cursor, Span, SymbolEncoding, SymbolTable, Token, reader::ReaderState};
use pyo3::{PyTraverseError, PyVisit, exceptions::PyValueError, prelude::*, sync::PyOnceLock, types::PyBytes};
use std::cell::Cell;

struct Symbols {
    spans: Vec<Span>,
    capacity: Option<usize>,
    custom: Option<Py<PyAny>>,
}

struct Table<'a, 'py> {
    symbols: &'a mut Symbols,
    py: Python<'py>,
    error: Cell<Option<PyErr>>,
}

impl SymbolTable for Table<'_, '_> {
    fn push(&mut self, span: Span) -> Result<u32, ReadError> {
        if let Some(custom) = &self.symbols.custom {
            static SPAN: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
            let result = SPAN
                .get_or_try_init(self.py, || {
                    self.py.import("marshal_rs")?.getattr("Span").map(Bound::unbind)
                })
                .and_then(|class| class.bind(self.py).call1((span.offset, span.len)))
                .and_then(|arg| custom.bind(self.py).call_method1("push", (arg,)))
                .and_then(|id| id.extract());
            return result.map_err(|err| {
                self.error.set(Some(err));
                ReadError::SymbolTableFull
            });
        }
        if self.symbols.capacity == Some(self.symbols.spans.len()) {
            return Err(ReadError::SymbolTableFull);
        }
        SymbolTable::push(&mut self.symbols.spans, span)
    }

    fn get(&self, idx: u32) -> Option<Span> {
        let Some(custom) = &self.symbols.custom else {
            return SymbolTable::get(&self.symbols.spans, idx);
        };
        match custom
            .bind(self.py)
            .call_method1("get", (idx,))
            .and_then(|v| v.extract::<Option<(u32, u32)>>())
        {
            Ok(span) => span.map(|(offset, len)| Span { offset, len }),
            Err(err) => {
                self.error.set(Some(err));
                None
            }
        }
    }
}

/// A pull parser over immutable Marshal bytes. Read ivar counts explicitly after their wrapped value.
#[pyclass(module = "marshal_rs")]
pub struct Reader {
    data: Py<PyBytes>,
    state: ReaderState,
    symbols: Symbols,
}

impl Reader {
    fn with_cursor<T>(&mut self, py: Python<'_>, op: impl FnOnce(&mut Cursor<'_, '_>) -> PyResult<T>) -> PyResult<T> {
        let mut table = Table {
            symbols: &mut self.symbols,
            py,
            error: Cell::new(None),
        };
        let mut cursor = Cursor::resume(self.data.as_bytes(py), &mut table, &self.state).map_err(|e| read(py, e))?;
        let result = op(&mut cursor);
        self.state = cursor.checkpoint();
        if let Some(err) = table.error.take() {
            return Err(err);
        }
        result
    }
}

#[pymethods]
impl Reader {
    #[new]
    #[pyo3(signature=(data,*,version=None,symbol_capacity=None,symbols=None))]
    fn new(
        py: Python<'_>,
        data: Py<PyBytes>,
        version: Option<&str>,
        symbol_capacity: Option<usize>,
        symbols: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        if symbols.is_some() && symbol_capacity.is_some() {
            return Err(PyValueError::new_err("choose either symbols or symbol_capacity"));
        }
        let mut table = Symbols {
            spans: Vec::new(),
            capacity: symbol_capacity,
            custom: symbols,
        };
        let mut cursor = Cursor::new(data.as_bytes(py), &mut table.spans).map_err(|e| read(py, e))?;
        if let Some(name) = version {
            cursor.set_version(version_id(name)?);
        }
        let state = cursor.checkpoint();
        Ok(Self {
            data,
            state,
            symbols: table,
        })
    }

    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        visit.call(&self.data)?;
        visit.call(&self.symbols.custom)
    }
    fn __clear__(&mut self) {
        self.symbols.custom = None;
    }
    fn set_version(&mut self, version: &str) -> PyResult<()> {
        self.state.set_version(version_id(version)?);
        Ok(())
    }

    #[getter]
    const fn position(&self) -> usize {
        self.state.position()
    }
    #[getter]
    fn remaining(&self, py: Python<'_>) -> usize {
        self.state.remaining(self.data.as_bytes(py))
    }
    #[getter]
    const fn last_symbol(&self) -> u32 {
        self.state.last_symbol()
    }
    #[getter]
    const fn last_symbol_wrapped(&self) -> bool {
        self.state.last_symbol_wrapped()
    }

    #[getter]
    fn last_symbol_encoding<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        static ENCODING: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
        let kind = ENCODING
            .get_or_try_init(py, || {
                py.import("marshal_rs")?.getattr("SymbolEncoding").map(Bound::unbind)
            })?
            .bind(py);
        match self.state.last_symbol_encoding(self.data.as_bytes(py)) {
            SymbolEncoding::Bare => kind.call1(("bare",)),
            SymbolEncoding::Utf8 => kind.call1(("utf8",)),
            SymbolEncoding::UsAscii => kind.call1(("us_ascii",)),
            SymbolEncoding::Named(name) => kind.call1(("named", PyBytes::new(py, name))),
            SymbolEncoding::NamedLink(idx) => kind.call1(("named_link", idx)),
        }
    }

    fn next_symbol<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        self.with_cursor(py, |c| {
            c.next_symbol().map(|b| PyBytes::new(py, b)).map_err(|e| read(py, e))
        })
    }
    fn next_ivar_count(&mut self, py: Python<'_>) -> PyResult<u32> {
        self.with_cursor(py, |c| c.next_ivar_count().map_err(|e| read(py, e)))
    }
    const fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }
    fn __next__<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.with_cursor(py, |c| {
            if c.remaining() == 0 {
                return Ok(None);
            }
            read_token(py, c).map(Some)
        })
    }
    /// Read one token, raising `ReadError` on unexpected end of input.
    fn next_token<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.with_cursor(py, |c| read_token(py, c))
    }
}

fn read_token<'py>(py: Python<'py>, c: &mut Cursor<'_, '_>) -> PyResult<Bound<'py, PyAny>> {
    static TOKEN: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    let kind = TOKEN
        .get_or_try_init(py, || py.import("marshal_rs")?.getattr("Token").map(Bound::unbind))?
        .bind(py);
    let bytes = |b: &[u8]| PyBytes::new(py, b);
    match c.next().map_err(|e| read(py, e))? {
        Token::Nil => kind.call1(("nil",)),
        Token::True => kind.call1(("true",)),
        Token::False => kind.call1(("false",)),
        Token::Fixnum(n) => kind.call1(("fixnum", n)),
        Token::Bignum { negative, magnitude_le } => kind.call1(("bignum", (negative, bytes(magnitude_le)))),
        Token::Float(b) => kind.call1(("float", bytes(b))),
        Token::Str(b) => kind.call1(("str", bytes(b))),
        Token::Symbol(b) => kind.call1(("symbol", bytes(b))),
        Token::Link(idx) => kind.call1(("link", idx)),
        Token::Regexp { source, options } => kind.call1(("regexp", (bytes(source), options))),
        Token::Class(b) => kind.call1(("class", bytes(b))),
        Token::Module(b) => kind.call1(("module", bytes(b))),
        Token::OldModule(b) => kind.call1(("old_module", bytes(b))),
        Token::BeginArray(n) => kind.call1(("begin_array", n)),
        Token::BeginHash { len, has_default } => kind.call1(("begin_hash", (len, has_default))),
        Token::BeginStruct { class, len } => kind.call1(("begin_struct", (bytes(class), len))),
        Token::BeginObject { class, len } => kind.call1(("begin_object", (bytes(class), len))),
        Token::UserDefined { class, data } => kind.call1(("user_defined", (bytes(class), bytes(data)))),
        Token::BeginUserMarshal { class } => kind.call1(("begin_user_marshal", bytes(class))),
        Token::BeginData { class } => kind.call1(("begin_data", bytes(class))),
        Token::BeginUClass { class } => kind.call1(("begin_uclass", bytes(class))),
        Token::BeginExtended { module } => kind.call1(("begin_extended", bytes(module))),
        Token::BeginIvar => kind.call1(("begin_ivar",)),
    }
}
