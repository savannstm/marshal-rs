//! Read cursors over an [`Arena`]. [`ValueRef`] is a `Copy` `(&Arena, ValueId)` pair. It does not implement
//! `Index` (there is no stored value to borrow from); use [`ValueRef::at`] and [`ValueRef::get`].
//!
//! ```
//! use marshal_rs::{ValueRef, load};
//!
//! // Ruby Marshal.dump({ hp: 30 })
//! let arena = load(b"\x04\x08{\x06:\x07hpi\x23")?;
//! let hp = ValueRef::root(&arena).lookup_symbol("hp").and_then(|value| value.as_i64());
//! assert_eq!(hp, Some(30));
//! # Ok::<(), marshal_rs::ReadError>(())
//! ```

use crate::{
    arena::{Arena, Flags, Kind, SymId, ValueId, is_member_name},
    bignum,
};
#[cfg(feature = "alloc")]
use alloc::{borrow::Cow, collections::BTreeMap, string::String, vec::Vec};

/// A read cursor into one node of an [`Arena`].
#[derive(Clone, Copy)]
pub struct ValueRef<'r, 'a> {
    arena: &'r Arena<'a>,
    id: ValueId,
}

impl<'r, 'a> ValueRef<'r, 'a> {
    #[must_use]
    pub const fn new(arena: &'r Arena<'a>, id: ValueId) -> Self {
        Self { arena, id }
    }

    #[must_use]
    pub const fn root(arena: &'r Arena<'a>) -> Self {
        Self {
            arena,
            id: arena.root(),
        }
    }

    #[inline]
    #[must_use]
    pub const fn id(&self) -> ValueId {
        self.id
    }

    #[inline]
    #[must_use]
    pub const fn arena(&self) -> &'r Arena<'a> {
        self.arena
    }

    /// The node whose contents every accessor below reads: this one, or the body if it is a wrapper.
    #[inline]
    fn node(&self) -> &'r crate::arena::Node {
        self.arena.node(self.arena.resolve(self.id))
    }

    /// The value a `_dump_data`/`marshal_dump` wrapper returned, with its own class, `extend`s and instance
    /// variables. `None` for any other value. `kind`, `array`, `as_str` and the like already read through the
    /// wrapper to the body, while [`ValueRef::class_name`], [`ValueRef::extensions`] and [`ValueRef::extra_ivars`]
    /// describe the wrapper.
    #[must_use]
    pub fn body(&self) -> Option<Self> {
        self.arena.body_of(self.id).map(|body| Self::new(self.arena, body))
    }

    #[inline]
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.node().kind
    }

    #[inline]
    #[must_use]
    pub fn is_nil(&self) -> bool {
        self.kind() == Kind::Nil
    }

    /// The value's declared class/module name (works for any kind - a bare
    /// `Array` can carry a class via `TYPE_UCLASS`, not just `Object`).
    #[must_use]
    pub fn class_name(&self) -> Option<&'r [u8]> {
        self.arena.class_of(self.id).map(|sym| self.arena.symbol_bytes(sym))
    }

    #[must_use]
    pub fn is_user_class(&self) -> bool {
        self.node().flags.contains(Flags::USER_CLASS)
    }

    /// Whether this is a `Hash` that compares its keys by identity, which only Ruby 3.3+ writes.
    #[must_use]
    pub fn compare_by_identity(&self) -> bool {
        let node = self.node();
        node.kind == Kind::Hash
            && node.flags.contains(Flags::USER_CLASS)
            && (self.is_identity_subclass() || self.arena.symbol_bytes(node.class) == b"Hash")
    }

    /// Whether this is such a hash of a subclass, which [`ValueRef::class_name`] names.
    pub(crate) fn is_identity_subclass(&self) -> bool {
        self.node().bits & crate::arena::Node::IDENTITY_SUBCLASS != 0
    }

    /// Module names this value was `extend`ed with (`TYPE_EXTENDED`), in
    /// declaration order.
    pub fn extensions(&self) -> impl Iterator<Item = &'r [u8]> + 'r {
        let arena = self.arena;
        arena.extensions_of(self.id).map(move |sym| arena.symbol_bytes(sym))
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self.kind() {
            Kind::True => Some(true),
            Kind::False => Some(false),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        let node = self.node();
        match node.kind {
            Kind::Fixnum => Some(i64::from(node.a as i32)),
            Kind::Bignum => {
                let bytes = bignum::normalize_magnitude(self.arena.blob(node.a));
                if bytes.len() > 8 {
                    return None;
                }
                let mut buf = [0u8; 8];
                buf[..bytes.len()].copy_from_slice(bytes);
                let magnitude = u64::from_le_bytes(buf);
                if node.flags.contains(Flags::NEGATIVE) {
                    return (magnitude <= 1u64 << 63).then(|| (magnitude as i64).wrapping_neg());
                }
                i64::try_from(magnitude).ok()
            }
            _ => None,
        }
    }

    /// The bignum's sign and little-endian magnitude bytes, regardless of
    /// whether it fits in an `i64`.
    #[must_use]
    pub fn as_bignum_bytes(&self) -> Option<(bool, &'r [u8])> {
        let node = self.node();
        (node.kind == Kind::Bignum).then(|| (node.flags.contains(Flags::NEGATIVE), self.arena.blob(node.a)))
    }

    /// The bignum as decimal, or `None` if not a bignum or over [`bignum::MAX_CONVERTIBLE_BYTES`].
    /// [`ValueRef::as_bignum_bytes`] has no limit.
    #[cfg(feature = "alloc")]
    #[must_use]
    pub fn as_bigint_decimal(&self) -> Option<String> {
        let (negative, magnitude) = self.as_bignum_bytes()?;
        // The conversion is quadratic, see `bignum::MAX_CONVERTIBLE_BYTES`.
        if magnitude.len() > bignum::MAX_CONVERTIBLE_BYTES {
            return None;
        }
        Some(bignum::le_bytes_to_decimal(negative, magnitude))
    }

    /// A `Float`'s number, as Ruby loads it from its text, mantissa bytes included. `None` for any other kind.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        let node = self.node();
        (node.kind == Kind::Float).then(|| node.float_value())
    }

    /// The text `dump` writes for a `Float`, without its mantissa bytes (see [`Arena::set_mantissa_bytes`]). `None`
    /// for any other kind.
    #[must_use]
    pub fn as_float_text(&self) -> Option<Vec<u8>> {
        self.float_dump().map(|(text, _)| text)
    }

    /// The text `dump` writes for a `Float` and its mantissa tail, if it writes one. `None` for any other kind.
    #[allow(clippy::type_complexity)]
    pub(crate) fn float_dump(&self) -> Option<(Vec<u8>, Option<Cow<'r, [u8]>>)> {
        (self.node().kind == Kind::Float).then(|| self.arena.float_dump(self.id))
    }

    /// Raw bytes of a `Str` or `Bytes` node.
    #[must_use]
    pub fn as_bytes(&self) -> Option<&'r [u8]> {
        let node = self.node();
        matches!(node.kind, Kind::Str | Kind::Bytes).then(|| self.arena.blob(node.a))
    }

    /// Text of a `Symbol` whose bytes are valid UTF-8, or of a `Str` that is also declared UTF-8 or US-ASCII. For
    /// other encodings, and for `Bytes`, use [`ValueRef::as_bytes`] and transcode yourself.
    #[must_use]
    pub fn as_str(&self) -> Option<&'r str> {
        let node = self.node();
        match node.kind {
            // Only a UTF-8 (or ASCII) declared encoding says the bytes are text in Rust's sense; a
            // `Shift_JIS` string whose bytes happen to be valid UTF-8 is not.
            Kind::Str
                if matches!(
                    node.b as u8,
                    crate::encoding::ENCODING_UTF_8 | crate::encoding::ENCODING_US_ASCII
                ) =>
            {
                core::str::from_utf8(self.arena.blob(node.a)).ok()
            }
            Kind::Symbol => self.arena.symbol_str(node.a),
            _ => None,
        }
    }

    /// The declared encoding id for a `Str`, `Bytes`, `Regexp` or `Symbol`; `None` for other kinds.
    /// Untagged bytes read as `ASCII-8BIT`; an untagged ASCII symbol reads as `US-ASCII`.
    #[must_use]
    pub fn encoding_id(&self) -> Option<u8> {
        let node = self.node();
        match node.kind {
            Kind::Bytes => Some(crate::encoding::ENCODING_ASCII_8BIT),
            Kind::Str => Some(node.b as u8),
            Kind::Regexp => Some((node.b >> 8) as u8),
            Kind::Symbol => Some(self.arena.symbol_effective_encoding(node.a)),
            _ => None,
        }
    }

    /// The name behind [`ValueRef::encoding_id`], from the fixed table or the custom side table.
    #[must_use]
    pub fn encoding_name(&self) -> Option<&'r [u8]> {
        match self.encoding_id()? {
            crate::encoding::ENCODING_CUSTOM if self.kind() == Kind::Symbol => {
                self.arena.symbol_custom_encoding(self.node().a)
            }
            crate::encoding::ENCODING_CUSTOM => self.arena.custom_encoding_of(self.id),
            id => crate::encoding::encoding_name(id),
        }
    }

    /// A symbol's encoding tag exactly as it is stored and written ([`crate::encoding::ENCODING_ASCII_8BIT`]:
    /// none), unlike [`ValueRef::encoding_id`], which answers what Ruby would say. `None` for any other kind.
    #[must_use]
    pub fn symbol_tag(&self) -> Option<u8> {
        let node = self.node();
        (node.kind == Kind::Symbol).then(|| self.arena.symbol_encoding(node.a))
    }

    #[must_use]
    pub fn as_symbol_bytes(&self) -> Option<&'r [u8]> {
        let node = self.node();
        (node.kind == Kind::Symbol).then(|| self.arena.symbol_bytes(node.a))
    }

    /// A regexp's source pattern and option bits. Its declared encoding (if
    /// any) is available separately via [`ValueRef::encoding_id`]/
    /// [`ValueRef::encoding_name`].
    #[must_use]
    pub fn as_regexp(&self) -> Option<(&'r [u8], u8)> {
        let node = self.node();
        (node.kind == Kind::Regexp).then(|| (self.arena.blob(node.a), node.b as u8))
    }

    /// The raw class/module path of a `Class`/`Module` value (Ruby stores
    /// these as plain strings, not symbols).
    #[must_use]
    pub fn as_path(&self) -> Option<&'r [u8]> {
        let node = self.node();
        matches!(node.kind, Kind::Class | Kind::Module).then(|| self.arena.blob(node.a))
    }

    #[must_use]
    pub fn is_old_module(&self) -> bool {
        self.node().flags.contains(Flags::OLD_MODULE)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        let node = self.node();
        match node.kind {
            Kind::Array | Kind::Hash | Kind::Object | Kind::Struct => node.b as usize,
            _ => 0,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Iterates an `Array`'s elements.
    pub fn array(&self) -> impl ExactSizeIterator<Item = ValueRef<'r, 'a>> + 'r {
        let arena = self.arena;
        let node = arena.node(arena.resolve(self.id));
        let (start, len) = if node.kind == Kind::Array {
            (node.a, node.b)
        } else {
            (0, 0)
        };
        (0..len).map(move |i| ValueRef::new(arena, arena.children[(start + i) as usize]))
    }

    #[must_use]
    pub fn at(&self, index: usize) -> Option<Self> {
        let node = self.node();
        (node.kind == Kind::Array && index < node.b as usize)
            .then(|| ValueRef::new(self.arena, self.arena.children[node.a as usize + index]))
    }

    /// Iterates a `Hash`'s key/value pairs (not including the default
    /// value, if any - see [`ValueRef::default_value`]).
    pub fn entries(&self) -> impl ExactSizeIterator<Item = (ValueRef<'r, 'a>, ValueRef<'r, 'a>)> + 'r {
        let arena = self.arena;
        let node = arena.node(arena.resolve(self.id));
        let (start, len) = if node.kind == Kind::Hash {
            (node.a, node.b)
        } else {
            (0, 0)
        };
        (0..len).map(move |i| {
            let k = arena.children[(start + i * 2) as usize];
            let v = arena.children[(start + i * 2 + 1) as usize];
            (ValueRef::new(arena, k), ValueRef::new(arena, v))
        })
    }

    #[must_use]
    pub fn default_value(&self) -> Option<Self> {
        let node = self.node();
        (node.kind == Kind::Hash && node.flags.contains(Flags::HAS_DEFAULT)).then(|| {
            let idx = node.a as usize + node.b as usize * 2;
            ValueRef::new(self.arena, self.arena.children[idx])
        })
    }

    /// The key and value of a `Hash`'s entry `index`, without walking the ones before it.
    #[must_use]
    pub fn entry_at(&self, index: usize) -> Option<(Self, Self)> {
        let node = self.node();
        (node.kind == Kind::Hash && index < node.b as usize).then(|| {
            let at = node.a as usize + index * 2;
            (
                Self::new(self.arena, self.arena.children[at]),
                Self::new(self.arena, self.arena.children[at + 1]),
            )
        })
    }

    /// Looks up a `Hash` entry by structural key equality. Linear scan - for many lookups on one big
    /// hash use [`ValueRef::symbol_index`]. Only `nil`, booleans, numbers, strings, symbols and arrays of
    /// those compare equal by content; any other key (an object, a hash, ...) matches only itself. Strings are
    /// equal as in Ruby 4.0: the same bytes in the same encoding, or in any if they are empty, or ASCII in two
    /// encodings that extend ASCII (a name outside the table is taken to).
    #[must_use]
    pub fn lookup(&self, key: ValueRef<'_, '_>) -> Option<Self> {
        self.entries().find(|(k, _)| value_eq(*k, key)).map(|(_, v)| v)
    }

    /// All of a `Hash`'s symbol-keyed entries by name, for many lookups on one big hash:
    /// [`ValueRef::lookup`] and [`ValueRef::lookup_symbol`] scan the entries, so n lookups cost n times
    /// the hash's size. If a name repeats, the first entry wins, as it does for those. Empty unless
    /// this is a `Hash`.
    #[must_use]
    pub fn symbol_index(&self) -> BTreeMap<&'r [u8], Self> {
        let mut index = BTreeMap::new();
        for (key, value) in self.entries() {
            if let Some(name) = key.as_symbol_bytes() {
                index.entry(name).or_insert(value);
            }
        }
        index
    }

    /// Looks up a `Hash` entry by symbol key, as in a keyword-style record (`{ name: "Alice", hp: 30 }`).
    /// Like [`ValueRef::lookup`], without building a symbol `ValueRef` to compare against.
    #[must_use]
    pub fn lookup_symbol(&self, name: &str) -> Option<Self> {
        let wanted = name.as_bytes();
        self.entries()
            .find(|(k, _)| k.as_symbol_bytes() == Some(wanted))
            .map(|(_, v)| v)
    }

    /// Iterates an `Object`'s instance variables or a `Struct`'s members as
    /// `(name, value)` pairs. Names are the raw ivar symbol bytes, e.g.
    /// `b"@hp"` for an object, or the bare member name for a struct.
    pub fn members(&self) -> impl ExactSizeIterator<Item = (&'r [u8], ValueRef<'r, 'a>)> + 'r {
        let arena = self.arena;
        self.member_syms()
            .map(move |(sym, value)| (arena.symbol_bytes(sym), value))
    }

    /// The name and value of an `Object`'s or `Struct`'s member `index`, without walking the ones before it.
    #[must_use]
    pub fn member_at(&self, index: usize) -> Option<(&'r [u8], Self)> {
        let node = self.node();
        (matches!(node.kind, Kind::Object | Kind::Struct) && index < node.b as usize).then(|| {
            let (sym, value) = self.arena.members[node.a as usize + index];
            (self.arena.symbol_bytes(sym), Self::new(self.arena, value))
        })
    }

    /// Looks up an `Object` instance variable by name (with or without the
    /// leading `@`).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<Self> {
        self.get_bytes(name.as_bytes())
    }

    /// [`ValueRef::get`] for a name that need not be UTF-8.
    #[must_use]
    pub fn get_bytes(&self, name: &[u8]) -> Option<Self> {
        self.members()
            .find(|(member, _)| is_member_name(member, name))
            .map(|(_, v)| v)
    }

    /// Instance variables this value carried besides its encoding, as `(name, value)` in stream
    /// order. Rare: a string with extra ivars, or an array, hash, ... that has any.
    pub fn extra_ivars(&self) -> impl Iterator<Item = (&'r [u8], ValueRef<'r, 'a>)> + 'r {
        let arena = self.arena;
        self.extra_ivar_syms()
            .map(move |(sym, value)| (arena.symbol_bytes(sym), value))
    }

    /// A name symbol's bytes and the encoding tag it carries when that is not the one its bytes would be given
    /// anyway. For the serde envelope, which writes names as text and says a tag only when there is one to say.
    #[cfg(feature = "serde")]
    pub(crate) fn name_of(&self, sym: SymId) -> (&'r [u8], Option<&'r [u8]>) {
        (self.arena.symbol_bytes(sym), self.arena.symbol_unusual_tag(sym))
    }

    #[cfg(feature = "serde")]
    pub(crate) fn class_sym(&self) -> Option<SymId> {
        self.arena.class_of(self.id)
    }

    #[cfg(feature = "serde")]
    pub(crate) fn extension_syms(&self) -> impl Iterator<Item = SymId> + 'r {
        self.arena.extensions_of(self.id)
    }

    /// [`ValueRef::members`] with the names as symbols.
    pub(crate) fn member_syms(&self) -> impl ExactSizeIterator<Item = (SymId, ValueRef<'r, 'a>)> + 'r {
        let arena = self.arena;
        let node = arena.node(arena.resolve(self.id));
        let (start, len) = if matches!(node.kind, Kind::Object | Kind::Struct) {
            (node.a, node.b)
        } else {
            (0, 0)
        };
        (0..len).map(move |i| {
            let (sym, v) = arena.members[(start + i) as usize];
            (sym, ValueRef::new(arena, v))
        })
    }

    /// [`ValueRef::extra_ivars`] with the names as symbols.
    pub(crate) fn extra_ivar_syms(&self) -> impl Iterator<Item = (SymId, ValueRef<'r, 'a>)> + 'r {
        let arena = self.arena;
        arena
            .extra_ivars_of(self.id)
            .iter()
            .map(move |&(_, name, value)| (name, ValueRef::new(arena, value)))
    }

    /// True if this value came from `_dump_data`/`_load_data`
    /// (`TYPE_DATA`). Its `kind` describes whatever the wrapped value
    /// actually was - `Data` has no shape of its own.
    #[must_use]
    pub fn is_data(&self) -> bool {
        self.arena.node(self.id).flags.contains(Flags::DATA)
    }

    /// True if this value came from `marshal_dump`/`marshal_load`
    /// (`TYPE_USRMARSHAL`).
    #[must_use]
    pub fn is_user_marshal(&self) -> bool {
        self.arena.node(self.id).flags.contains(Flags::USER_MARSHAL)
    }

    /// True if this value is `_dump`-produced raw bytes (`TYPE_USERDEF`): a
    /// `Kind::Bytes`, or a `Kind::Str` if an encoding came with them.
    #[must_use]
    pub fn is_user_defined(&self) -> bool {
        self.node().flags.contains(Flags::USER_DEFINED)
    }
}

/// `String#eql?` between two `Str`/`Bytes` values; see [`ValueRef::lookup`].
fn string_eq(a: ValueRef<'_, '_>, b: ValueRef<'_, '_>) -> bool {
    let extends_ascii = |name: Option<&[u8]>| {
        !matches!(
            name,
            Some(
                b"UTF-16"
                    | b"UTF-16BE"
                    | b"UTF-16LE"
                    | b"UTF-32"
                    | b"UTF-32BE"
                    | b"UTF-32LE"
                    | b"UTF-7"
                    | b"IBM037"
                    | b"CP50220"
                    | b"CP50221"
                    | b"ISO-2022-JP"
                    | b"ISO-2022-JP-2"
                    | b"ISO-2022-JP-KDDI"
            )
        )
    };
    let bytes = a.as_bytes();
    bytes == b.as_bytes()
        && bytes.is_some_and(|bytes| {
            let (a, b) = (a.encoding_name(), b.encoding_name());
            bytes.is_empty() || a == b || bytes.is_ascii() && extends_ascii(a) && extends_ascii(b)
        })
}

/// How deep `value_eq` compares before calling two values unequal.
#[doc(hidden)]
pub const MAX_EQ_DEPTH: usize = 256;

/// Structural equality for hash-key lookup, ignoring identity (content-equal values match, as in Ruby's `Hash#[]`).
/// Bounded, so cyclic arrays compare unequal past the limit.
fn value_eq(a: ValueRef<'_, '_>, b: ValueRef<'_, '_>) -> bool {
    const MAX_EQ_STEPS: usize = 1 << 20;

    value_eq_within(a, b, MAX_EQ_DEPTH, &mut { MAX_EQ_STEPS })
}

#[allow(clippy::float_cmp)]
fn value_eq_within(a: ValueRef<'_, '_>, b: ValueRef<'_, '_>, depth: usize, steps: &mut usize) -> bool {
    if a.id == b.id && core::ptr::eq(a.arena, b.arena) {
        return true;
    }

    match (a.kind(), b.kind()) {
        (Kind::Nil, Kind::Nil) | (Kind::True, Kind::True) | (Kind::False, Kind::False) => true,
        // The same number is equal whichever way it was stored; past `i64` only bignums are left.
        (Kind::Fixnum | Kind::Bignum, Kind::Fixnum | Kind::Bignum) => match (a.as_i64(), b.as_i64()) {
            (Some(x), Some(y)) => x == y,
            (None, None) => match (a.as_bignum_bytes(), b.as_bignum_bytes()) {
                (Some((x_negative, x)), Some((y_negative, y))) => {
                    x_negative == y_negative && bignum::normalize_magnitude(x) == bignum::normalize_magnitude(y)
                }
                _ => false,
            },
            _ => false,
        },
        // Floats are equal by value (`0.0` and `-0.0` are one key, as in Ruby); the bits also match NaN with NaN.
        (Kind::Float, Kind::Float) => {
            let (x, y) = (a.node().float_value(), b.node().float_value());
            x == y || x.to_bits() == y.to_bits()
        }
        (Kind::Str | Kind::Bytes, Kind::Str | Kind::Bytes) => string_eq(a, b),
        (Kind::Symbol, Kind::Symbol) => {
            a.as_symbol_bytes() == b.as_symbol_bytes()
                && a.encoding_id() == b.encoding_id()
                && (a.encoding_id() != Some(crate::encoding::ENCODING_CUSTOM) || a.encoding_name() == b.encoding_name())
        }
        (Kind::Array, Kind::Array) => {
            if depth == 0 || *steps == 0 {
                return false;
            }
            *steps -= 1;
            a.len() == b.len()
                && a.array()
                    .zip(b.array())
                    .all(|(x, y)| value_eq_within(x, y, depth - 1, steps))
        }
        _ => false,
    }
}
