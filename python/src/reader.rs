//! Read one Marshal token at a time without building an arena.
//!
//! ```python
//! from marshal_rs import Reader
//! reader = Reader(bytes.fromhex("04 08 69 06"))
//! print(reader.next_token())
//! ```

use crate::{error::read, version_id};
use marshal_rs::{ReadError, Reader as Cursor, ResumableReader, SymbolEncoding, Token};
use pyo3::{prelude::*, sync::PyOnceLock, types::PyBytes};

/// A pull parser over immutable Marshal bytes. Read ivar counts explicitly after their wrapped value.
#[pyclass(module = "marshal_rs")]
pub struct Reader {
    data: Py<PyBytes>,
    inner: ResumableReader,
}

impl Reader {
    fn with_cursor<T>(
        &mut self,
        py: Python<'_>,
        op: impl FnOnce(&mut Cursor<'_, '_>) -> Result<PyResult<T>, ReadError>,
    ) -> PyResult<T> {
        self.inner
            .step(self.data.as_bytes(py), op)
            .map_err(|error| read(py, error))?
    }
}

#[pymethods]
impl Reader {
    #[new]
    #[pyo3(signature=(data,*,version=None,symbol_capacity=None))]
    fn new(py: Python<'_>, data: Py<PyBytes>, version: Option<&str>, symbol_capacity: Option<usize>) -> PyResult<Self> {
        let mut inner = ResumableReader::new(data.as_bytes(py), symbol_capacity).map_err(|e| read(py, e))?;
        if let Some(name) = version {
            inner.state_mut().set_version(version_id(name)?);
        }
        Ok(Self { data, inner })
    }

    fn set_version(&mut self, version: &str) -> PyResult<()> {
        self.inner.state_mut().set_version(version_id(version)?);
        Ok(())
    }

    #[getter]
    const fn position(&self) -> usize {
        self.inner.state().position()
    }
    #[getter]
    fn remaining(&self, py: Python<'_>) -> usize {
        self.inner.state().remaining(self.data.as_bytes(py))
    }
    #[getter]
    const fn last_symbol(&self) -> u32 {
        self.inner.state().last_symbol()
    }
    #[getter]
    const fn last_symbol_wrapped(&self) -> bool {
        self.inner.state().last_symbol_wrapped()
    }

    #[getter]
    fn last_symbol_encoding<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        static ENCODING: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
        let kind = ENCODING
            .get_or_try_init(py, || {
                py.import("marshal_rs")?.getattr("SymbolEncoding").map(Bound::unbind)
            })?
            .bind(py);
        match self.inner.state().last_symbol_encoding(self.data.as_bytes(py)) {
            SymbolEncoding::Bare => kind.call1(("bare",)),
            SymbolEncoding::Utf8 => kind.call1(("utf8",)),
            SymbolEncoding::UsAscii => kind.call1(("us_ascii",)),
            SymbolEncoding::Named(name) => kind.call1(("named", PyBytes::new(py, name))),
            SymbolEncoding::NamedLink(idx) => kind.call1(("named_link", idx)),
        }
    }

    fn next_symbol<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        self.with_cursor(py, |c| c.next_symbol().map(|b| Ok(PyBytes::new(py, b))))
    }
    fn next_ivar_count(&mut self, py: Python<'_>) -> PyResult<u32> {
        self.with_cursor(py, |c| c.next_ivar_count().map(Ok))
    }
    const fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }
    fn __next__<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.with_cursor(py, |c| {
            if c.remaining() == 0 {
                return Ok(Ok(None));
            }
            read_token(py, c).map(|token| token.map(Some))
        })
    }
    /// Read one token, raising `ReadError` on unexpected end of input.
    fn next_token<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.with_cursor(py, |c| read_token(py, c))
    }
}

fn read_token<'py>(py: Python<'py>, c: &mut Cursor<'_, '_>) -> Result<PyResult<Bound<'py, PyAny>>, ReadError> {
    static TOKEN: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    // Fetched before reading, so that a failed lookup does not consume a token.
    let kind = match TOKEN.get_or_try_init(py, || py.import("marshal_rs")?.getattr("Token").map(Bound::unbind)) {
        Ok(class) => class.bind(py),
        Err(error) => return Ok(Err(error)),
    };
    let token = c.next()?;
    let bytes = |b: &[u8]| PyBytes::new(py, b);
    Ok(match token {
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
    })
}
