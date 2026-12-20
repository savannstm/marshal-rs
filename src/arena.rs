//! A flat arena of `Copy` nodes addressed by `u32` handles. Object links
//! (`@n`) are plain indices, so cycles need no `Rc`/`RefCell`.
//!
//! Slot setters (`set_array_*`, `set_hash_*`, `set_member_*`) repoint one
//! container slot. Content setters (`set_*_content`, ...) rewrite a node's
//! payload in place, so every shared reference sees the change. There is no
//! symbol content setter: symbols are interned, so it would rewrite every
//! identical symbol.
//!
//! ```
//! use marshal_rs::{Arena, dump};
//!
//! let mut arena = Arena::builder();
//! let name = arena.push_string("Alice".to_owned());
//! let array = arena.push_array(&[name]).unwrap();
//! arena.set_root(array);
//! assert!(dump(&arena).starts_with(b"\x04\x08["));
//! ```

use crate::wire::RubyVersion;
use alloc::{borrow::Cow, collections::BTreeMap, vec::Vec};

/// A handle to a node in an [`Arena`]. Never dereferenced without the arena
/// that produced it.
pub type ValueId = u32;

/// A handle to an entry in an [`Arena`]'s symbol table.
pub type SymId = u32;

/// The integers Marshal stores as a fixnum.
const FIXNUM_RANGE: core::ops::Range<i32> = -(1 << 30)..1 << 30;

/// Sentinel meaning "no symbol" (e.g. a node with no declared class).
pub const NO_SYM: SymId = u32::MAX;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Kind {
    Nil,
    True,
    False,
    Fixnum,
    Bignum,
    Float,
    /// Raw bytes with no declared encoding (implicitly `ASCII-8BIT`).
    Bytes,
    /// Text with a declared encoding (`E`/`encoding` ivar); `Node::b`'s low byte is its id.
    Str,
    Symbol,
    /// Regexp source; `Node::b` holds the option bits in its low byte and the encoding id in the next.
    Regexp,
    Array,
    Hash,
    Struct,
    Object,
    Class,
    Module,
}

/// Bit flags on a node.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Flags(pub u8);

impl Flags {
    pub const NONE: Self = Self(0);
    /// `Module` was written with the legacy `TYPE_MODULE_OLD` tag.
    pub const OLD_MODULE: Self = Self(1 << 0);
    /// `Hash` carries a trailing default-value entry.
    pub const HAS_DEFAULT: Self = Self(1 << 1);
    /// The value is an instance of a subclass of a built-in type
    /// (`TYPE_UCLASS`) - its `class` field is the subclass name, distinct
    /// from whatever the bare `Kind` would imply.
    pub const USER_CLASS: Self = Self(1 << 2);
    /// `Bignum` is negative.
    pub const NEGATIVE: Self = Self(1 << 3);
    /// At least one entry in `Arena::extensions` applies to this node.
    pub const EXTENDED: Self = Self(1 << 4);
    /// `_dump` result (`TYPE_USERDEF`). Only on `Kind::Bytes` or `Kind::Str`.
    pub const USER_DEFINED: Self = Self(1 << 5);
    /// `_dump_data` wrapper (`TYPE_DATA`); the body is a node of its own, see [`crate::value::ValueRef::body`].
    pub const DATA: Self = Self(1 << 6);
    /// `marshal_dump` wrapper (`TYPE_USRMARSHAL`); see [`Flags::DATA`].
    pub const USER_MARSHAL: Self = Self(1 << 7);
    /// Either wrapper flag; see [`Arena::body_of`].
    pub(crate) const WRAPPER: Self = Self(1 << 6 | 1 << 7);

    #[inline]
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[inline]
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    #[inline]
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

/// What tells symbols apart: bytes, encoding id, and the shared blob of the encoding's name (see
/// [`Arena::intern_encoding_name`]) if the id is [`crate::encoding::ENCODING_CUSTOM`].
type SymKey<'a> = (Cow<'a, [u8]>, u8, Option<u32>);

/// Whether `name` asks for the member called `symbol`: an instance variable's `@` is optional.
pub(crate) fn is_member_name(symbol: &[u8], name: &[u8]) -> bool {
    symbol == name || symbol.strip_prefix(b"@") == Some(name)
}

/// One arena entry. 16 bytes, `Copy`, no drop glue - a 100k-node graph is a
/// 1.6 MB flat `Vec`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub kind: Kind,
    pub flags: Flags,
    /// What no [`Flags`] bit is left for: [`Node::IDENTITY_SUBCLASS`], [`Node::EMPTY_IVARS`],
    /// [`Node::ROUNDED_RUN`].
    pub bits: u16,
    /// Declared class/module name, or [`NO_SYM`]. Set for every kind, not only `Object`/`Struct`.
    pub class: SymId,
    /// Kind-specific payload - see each [`Kind`] variant's doc comment.
    pub a: u32,
    pub b: u32,
}

impl Node {
    /// A `Hash` of a subclass that compares by identity: a second `C` marker, `Hash`, follows the subclass's.
    pub(crate) const IDENTITY_SUBCLASS: u16 = 1;
    /// A wrapper written inside a `TYPE_IVAR` with no instance variables, as Ruby 1.8 writes some.
    pub(crate) const EMPTY_IVARS: u16 = 2;
    /// An `Object` whose member run has slots up to the next power of two of its length.
    const ROUNDED_RUN: u16 = 4;

    #[inline]
    pub(crate) const fn new(kind: Kind) -> Self {
        Self {
            kind,
            flags: Flags::NONE,
            bits: 0,
            class: NO_SYM,
            a: 0,
            b: 0,
        }
    }

    /// A `Float` node: its `f64` bits fill the two payload fields.
    #[inline]
    pub(crate) const fn float(value: f64) -> Self {
        let bits = value.to_bits();
        let mut node = Self::new(Kind::Float);
        node.a = bits as u32;
        node.b = (bits >> 32) as u32;
        node
    }

    /// The value of a `Float` node; see [`Node::float`].
    #[inline]
    pub(crate) fn float_value(&self) -> f64 {
        f64::from_bits(u64::from(self.b) << 32 | u64::from(self.a))
    }
}

/// The DOM produced by [`crate::load::load`] and consumed by
/// [`crate::dump::dump`].
///
/// Borrows from the input buffer where possible (`'a`); call
/// [`Arena::into_owned`] to detach from it.
pub struct Arena<'a> {
    pub(crate) nodes: Vec<Node>,
    /// `Array` elements and `Hash` pairs (`[k0, v0, k1, v1, ...]`, plus a trailing default if `Flags::HAS_DEFAULT`).
    pub(crate) children: Vec<ValueId>,
    /// Flat storage for `Object` instance variables and `Struct` members,
    /// both shaped as ordered (name, value) pairs.
    pub(crate) members: Vec<(SymId, ValueId)>,
    /// The interned symbol table; also doubles as Marshal's positional
    /// symlink table during loading.
    pub(crate) symbols: Vec<Cow<'a, [u8]>>,
    /// The encoding id of every symbol, parallel to `symbols`: what its `TYPE_IVAR` wrapper declared, with
    /// [`crate::encoding::ENCODING_ASCII_8BIT`] meaning no wrapper at all (see [`SymbolEncoding`](crate::SymbolEncoding)).
    pub(crate) sym_encodings: Vec<u8>,
    /// `(symbol, blob index)` for a symbol whose encoding name is not in [`crate::encoding::ENCODING_NAMES`]
    /// (tagged [`crate::encoding::ENCODING_CUSTOM`]) - rare, so a side table.
    pub(crate) sym_custom: BTreeMap<SymId, u32>,
    /// Bare symbols written inside a `TYPE_IVAR` with no instance variables (Ruby 1.9's binary symbols), sorted.
    pub(crate) sym_wrapped: Vec<SymId>,
    /// Backing storage for string/bytes/float/bignum/class/module payloads.
    pub(crate) blobs: Vec<Cow<'a, [u8]>>,
    /// Marshal's positional object-link table.
    pub(crate) links: Vec<ValueId>,
    /// `(ValueId, module)` for `Module#extend`ed values, in stream order.
    pub(crate) extensions: Vec<(ValueId, SymId)>,
    /// The name's blob index for a `Str`/`Regexp` whose encoding name is not in the fixed table.
    pub(crate) custom_encodings: BTreeMap<ValueId, u32>,
    /// String objects written for symbol encoding names; numbered like any object, so links can target them.
    pub(crate) name_nodes: Vec<ValueId>,
    /// `(target, name, value)` for instance variables besides the encoding, sorted by `target`.
    pub(crate) extra_ivars: Vec<(ValueId, SymId, ValueId)>,
    /// `(wrapper, body)` for `_dump_data`/`marshal_dump` wrappers, sorted by wrapper.
    pub(crate) wrappers: Vec<(ValueId, ValueId)>,
    /// The tail's blob for a `Float` loaded with, or built with, its mantissa tail.
    pub(crate) float_tails: BTreeMap<ValueId, u32>,
    /// The blob of the text a `Float` with a tail came with, which `dump` writes with that tail.
    pub(crate) float_texts: BTreeMap<ValueId, u32>,
    pub(crate) root: ValueId,
    /// The Ruby the arena was loaded or is being built for; see [`Arena::version`].
    pub(crate) version: Option<RubyVersion>,
    /// Whether `dump` writes mantissa tails; see [`Arena::set_mantissa_bytes`].
    pub(crate) mantissa_bytes: Option<bool>,
    /// (content, tag, custom encoding name) -> `SymId`, used while building so equal symbols intern to one id.
    sym_intern: BTreeMap<SymKey<'a>, SymId>,
    /// How many of `symbols` `sym_intern` covers.
    sym_indexed: usize,
    /// The blob of each custom encoding name: a name is stored once, however many values and symbols use it.
    encoding_blobs: BTreeMap<Cow<'a, [u8]>, u32>,
}

impl<'a> Arena<'a> {
    pub(crate) const fn new() -> Self {
        Self {
            nodes: Vec::new(),
            children: Vec::new(),
            members: Vec::new(),
            symbols: Vec::new(),
            sym_encodings: Vec::new(),
            sym_custom: BTreeMap::new(),
            sym_wrapped: Vec::new(),
            blobs: Vec::new(),
            links: Vec::new(),
            extensions: Vec::new(),
            custom_encodings: BTreeMap::new(),
            name_nodes: Vec::new(),
            extra_ivars: Vec::new(),
            wrappers: Vec::new(),
            float_tails: BTreeMap::new(),
            float_texts: BTreeMap::new(),
            root: 0,
            version: None,
            mantissa_bytes: None,
            sym_intern: BTreeMap::new(),
            sym_indexed: 0,
            encoding_blobs: BTreeMap::new(),
        }
    }

    /// The Ruby whose conventions the builder methods follow: the one given to [`crate::load::load_as`] or
    /// [`Arena::builder_for`], `None` otherwise. [`crate::dump::dump`] reads it only to write floats' text as that Ruby
    /// does: 17 digits up to 1.9.2, the shortest text after.
    #[inline]
    #[must_use]
    pub const fn version(&self) -> Option<RubyVersion> {
        self.version
    }

    /// Why Ruby 1.9 and later cannot take `value` as the value of an `encoding` instance variable, which they look up
    /// as a C string, whatever it is on. A string must have no NUL; a value Ruby has no `to_str` for fails. Whether the
    /// class of an object or a `_load`/`marshal_load` result has one is not known here.
    pub(crate) fn encoding_name_refusal(&self, value: ValueId) -> Option<&'static str> {
        let node = self.node(value);
        // Extension and user-class tags are applied when the value is complete, after its instance variables were
        // read, so they cannot decide a refusal: a dump would then read back differently. Such values are refused too.
        let classless = !node.flags.intersects(Flags::WRAPPER.with(Flags::USER_DEFINED));
        match node.kind {
            // The bytes of a `_dump` value become the name too, if it tags a string.
            Kind::Bytes | Kind::Str if !node.flags.intersects(Flags::WRAPPER) => self
                .blob(node.a)
                .contains(&0)
                .then_some("Ruby 1.9 and later refuse an encoding name with a NUL byte"),
            Kind::Object | Kind::Struct | Kind::Bytes | Kind::Str => None,
            _ => classless.then_some("Ruby 1.9 and later need a string for an encoding name"),
        }
    }

    /// Why Ruby `version` cannot load an instance variable `name`, holding `value`, on `target`.
    pub(crate) fn ivar_refusal(
        &self,
        version: RubyVersion,
        target: ValueId,
        name: &[u8],
        value: ValueId,
    ) -> Option<&'static str> {
        self.ivar_refusal_on(version, self.node(target), name, value)
    }

    /// [`Arena::ivar_refusal_on`] for the builder, which also refuses a `_dump` or `marshal_dump` value as an encoding
    /// name: it can cycle back into its own instance variables, which the dump writes as nil.
    fn builder_ivar_refusal(&self, version: RubyVersion, node: &Node, name: &[u8], value: ValueId) -> bool {
        self.ivar_refusal_on(version, node, name, value).is_some()
            || (!version.is_1_8()
                && name == b"encoding"
                && self
                    .node(value)
                    .flags
                    .intersects(Flags::USER_DEFINED.with(Flags::WRAPPER)))
    }

    /// [`Arena::ivar_refusal`] for a `node` that may not be in the arena yet.
    fn ivar_refusal_on(&self, version: RubyVersion, node: &Node, name: &[u8], value: ValueId) -> Option<&'static str> {
        let value_node = self.node(value);
        if !version.is_1_8() && name == b"encoding" {
            if let Some(reason) = self.encoding_name_refusal(value) {
                return Some(reason);
            }
        }
        let value = value_node.kind;
        // The class of a `marshal_dump` or `_dump_data` value is not known here, so nothing is refused on one.
        if node.flags.intersects(Flags::WRAPPER) {
            return None;
        }
        let encoding = matches!(name, b"E" | b"encoding");
        let textual = matches!(node.kind, Kind::Bytes | Kind::Str | Kind::Regexp);
        if !version.is_1_8() && textual && name == b"encoding" && !matches!(value, Kind::Bytes | Kind::Str) {
            return Some("Ruby 1.9 and later need a string for an encoding name");
        }
        if version < RubyVersion::V2_7 {
            return None;
        }
        match node.kind {
            Kind::Nil | Kind::True | Kind::False | Kind::Fixnum | Kind::Float | Kind::Bignum => {
                Some("Ruby 2.7 and later refuse an instance variable on nil, a boolean or a number")
            }
            Kind::Symbol => Some("Ruby 2.7 and later refuse an instance variable on a symbol, which is frozen"),
            // 3.3 and later take `E` with a boolean and `encoding` with a name they know, and nothing else.
            Kind::Class | Kind::Module => {
                let taken = match name {
                    b"E" => matches!(value, Kind::True | Kind::False),
                    b"encoding" => {
                        !matches!(value, Kind::Bytes | Kind::Str)
                            || value_node.flags.intersects(Flags::WRAPPER)
                            || crate::encoding::names_class_encoding(self.blob(value_node.a))
                    }
                    _ => false,
                };
                (version == RubyVersion::V2_7 || node.flags.contains(Flags::OLD_MODULE) || !taken)
                    .then_some("Ruby refuses this instance variable on a class or module reference")
            }
            Kind::Array | Kind::Hash | Kind::Object | Kind::Struct if encoding => {
                Some("Ruby 2.7 and later refuse an encoding on this value")
            }
            kind if name == b"K" && kind != Kind::Hash => {
                Some("Ruby 2.7 and later take the ruby2_keywords flag on a hash only")
            }
            _ => None,
        }
    }

    /// Why Ruby `version` cannot load `target` inside a `TYPE_IVAR` with `count` instance variables, whatever they
    /// are.
    pub(crate) fn ivar_wrap_refusal(&self, version: RubyVersion, target: ValueId, count: u32) -> Option<&'static str> {
        let node = self.node(target);
        let reference = matches!(node.kind, Kind::Class | Kind::Module);
        // Nested wrappers are dumped as one, so what an inner one gave counts too.
        let refused = version >= RubyVersion::V2_7
            && reference
            && (version == RubyVersion::V2_7
                || node.flags.contains(Flags::OLD_MODULE)
                // Linear: `extra_ivars` is sorted only after the load, and this runs during it.
                || count as usize + self.extra_ivars.iter().filter(|ivar| ivar.0 == target).count() > 1);
        refused.then_some("Ruby refuses instance variables on a class or module reference")
    }

    /// Why Ruby `version` cannot `extend` `target`.
    pub(crate) fn extension_refusal(&self, version: RubyVersion, target: ValueId) -> Option<&'static str> {
        let number = matches!(self.node(target).kind, Kind::Float | Kind::Bignum);
        let wrapper = self.node(target).flags.intersects(Flags::WRAPPER);
        (version >= RubyVersion::V2_7 && number && !wrapper).then_some("Ruby 2.7 and later cannot extend a number")
    }

    #[inline]
    #[must_use]
    pub const fn root(&self) -> ValueId {
        self.root
    }

    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[inline]
    pub(crate) fn node(&self, id: ValueId) -> &Node {
        &self.nodes[id as usize]
    }

    /// Exclusive upper bound for symbol ids.
    #[must_use]
    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    /// Exclusive upper bound for blob indices.
    #[must_use]
    pub fn blob_count(&self) -> usize {
        self.blobs.len()
    }

    #[inline]
    #[must_use]
    pub fn symbol_bytes(&self, id: SymId) -> &[u8] {
        &self.symbols[id as usize]
    }

    #[inline]
    #[must_use]
    pub fn symbol_str(&self, id: SymId) -> Option<&str> {
        core::str::from_utf8(self.symbol_bytes(id)).ok()
    }

    /// The encoding id a symbol was tagged with (see [`mod@crate::encoding`]); [`crate::encoding::ENCODING_ASCII_8BIT`]
    /// when it carried no tag. [`Arena::symbol_effective_encoding`] is what Ruby would call its encoding.
    #[inline]
    #[must_use]
    pub fn symbol_encoding(&self, id: SymId) -> u8 {
        self.sym_encodings[id as usize]
    }

    /// The name of a symbol's tag when it is not in the fixed table ([`crate::encoding::ENCODING_CUSTOM`]).
    #[must_use]
    pub fn symbol_custom_encoding(&self, id: SymId) -> Option<&[u8]> {
        self.sym_custom.get(&id).map(|&blob| self.blob(blob))
    }

    /// A symbol's encoding as Ruby sees it: its tag, or - with no tag - US-ASCII for an ASCII name and
    /// ASCII-8BIT for any other.
    #[must_use]
    pub fn symbol_effective_encoding(&self, id: SymId) -> u8 {
        match self.symbol_encoding(id) {
            crate::encoding::ENCODING_ASCII_8BIT if self.symbol_bytes(id).is_ascii() => {
                crate::encoding::ENCODING_US_ASCII
            }
            tag => tag,
        }
    }

    /// Whether the bare symbol `id` is written inside an empty `TYPE_IVAR`.
    pub(crate) fn symbol_wrapped(&self, id: SymId) -> bool {
        self.sym_wrapped.binary_search(&id).is_ok()
    }

    pub(crate) fn mark_symbol_wrapped(&mut self, id: SymId) {
        if let Err(at) = self.sym_wrapped.binary_search(&id) {
            self.sym_wrapped.insert(at, id);
        }
    }

    #[inline]
    #[must_use]
    pub fn blob(&self, idx: u32) -> &[u8] {
        &self.blobs[idx as usize]
    }

    #[inline]
    #[must_use]
    pub fn class_of(&self, id: ValueId) -> Option<SymId> {
        let sym = self.nodes.get(id as usize)?.class;
        (sym != NO_SYM).then_some(sym)
    }

    /// The modules `id` was `extend`ed with, in stream order.
    #[inline]
    pub fn extensions_of(&self, id: ValueId) -> impl Iterator<Item = SymId> + '_ {
        // Most arenas have none; skip the two searches then (this runs for every node of a dump).
        let run = if self.extensions.is_empty() {
            &[]
        } else {
            let lo = self.extensions.partition_point(|e| e.0 < id);
            let hi = self.extensions.partition_point(|e| e.0 <= id);
            &self.extensions[lo..hi]
        };
        run.iter().map(|&(_, module)| module)
    }

    /// How many values and slots there are; a tree without shared values has no more values than this.
    #[cfg(feature = "serde")]
    pub(crate) fn slot_count(&self) -> usize {
        self.nodes.len() + self.children.len() + self.members.len() + self.extra_ivars.len()
    }

    /// How many payload and symbol bytes there are, each counted once.
    #[cfg(feature = "serde")]
    pub(crate) fn data_len(&self) -> usize {
        self.blobs.iter().chain(&self.symbols).map(|bytes| bytes.len()).sum()
    }

    /// The body of a `_dump_data`/`marshal_dump` wrapper node, `None` for any other node.
    #[inline]
    #[must_use]
    pub fn body_of(&self, id: ValueId) -> Option<ValueId> {
        if !self.nodes.get(id as usize)?.flags.intersects(Flags::WRAPPER) {
            return None;
        }
        let at = self.wrappers.binary_search_by_key(&id, |&(wrapper, _)| wrapper).ok()?;
        Some(self.wrappers[at].1)
    }

    /// `id`, or the body it stands for through nested wrappers. A cyclic stream (`U:A U:B @0`) stops on a wrapper
    /// that reads as `nil`; the walk is bounded by the cycle, not by how many wrappers the arena has.
    #[inline]
    pub(crate) fn resolve(&self, id: ValueId) -> ValueId {
        // Floyd's cycle detection: `fast` takes two steps for each of `slow`'s one, so they meet inside any cycle.
        let mut slow = id;
        let mut fast = id;
        loop {
            let Some(body) = self.body_of(fast) else { return fast };
            let Some(next) = self.body_of(body) else { return body };
            fast = next;
            // `slow` trails `fast` on the same chain, so it always has a body.
            slow = self.body_of(slow).unwrap_or(slow);
            if fast == slow {
                return fast;
            }
        }
    }

    /// Leaves a class or module reference one `E`, holding the value set last, as Ruby does and
    /// [`Arena::insert_extra_ivar`] does. Only nested wrappers give more.
    fn merge_path_tags(&mut self) {
        let mut len = 0;
        // The target of the last `E` kept, and where it is.
        let mut tag = None;
        for at in 0..self.extra_ivars.len() {
            let (target, name, value) = self.extra_ivars[at];
            if matches!(self.nodes[target as usize].kind, Kind::Class | Kind::Module) && self.symbol_bytes(name) == b"E"
            {
                match tag {
                    Some((tagged, kept)) if tagged == target => {
                        let kept: &mut (ValueId, SymId, ValueId) = &mut self.extra_ivars[kept];
                        kept.2 = value;
                        continue;
                    }
                    _ => tag = Some((target, len)),
                }
            }
            self.extra_ivars[len] = (target, name, value);
            len += 1;
        }
        self.extra_ivars.truncate(len);
    }

    /// Sorts the side tables looked up by node id, after a load.
    pub(crate) fn finish_load(&mut self) {
        self.extra_ivars.sort_by_key(|&(target, ..)| target);
        self.merge_path_tags();
        self.wrappers.sort_by_key(|&(wrapper, _)| wrapper);
        // Extensions complete innermost-first, so a value's run comes out in reverse stream order.
        self.extensions.sort_by_key(|&(target, _)| target);
        let mut start = 0;
        while start < self.extensions.len() {
            let target = self.extensions[start].0;
            let end = start + self.extensions[start..].partition_point(|e| e.0 == target);
            self.extensions[start..end].reverse();
            start = end;
        }
    }

    /// The instance variables `id` carried besides its encoding, in stream order.
    #[inline]
    pub(crate) fn extra_ivars_of(&self, id: ValueId) -> &[(ValueId, SymId, ValueId)] {
        if self.extra_ivars.is_empty() {
            return &[];
        }
        let lo = self.extra_ivars.partition_point(|e| e.0 < id);
        let hi = self.extra_ivars.partition_point(|e| e.0 <= id);
        &self.extra_ivars[lo..hi]
    }

    /// The raw name of an encoding outside the fixed table; `None` otherwise.
    #[inline]
    #[must_use]
    pub fn custom_encoding_of(&self, id: ValueId) -> Option<&[u8]> {
        let id = self.resolve(id);
        self.custom_encodings.get(&id).map(|&blob| self.blob(blob))
    }

    pub(crate) fn push_node(&mut self, node: Node) -> ValueId {
        let id = self.nodes.len() as u32;
        self.nodes.push(node);
        id
    }

    pub(crate) fn set_node(&mut self, id: ValueId, node: Node) {
        self.nodes[id as usize] = node;
    }

    pub(crate) fn push_blob(&mut self, bytes: Cow<'a, [u8]>) -> u32 {
        // Marshal lengths are packed `i32`s; a larger payload would dump with a wrong length.
        assert!(
            bytes.len() <= crate::wire::MAX_LEN,
            "payload longer than i32::MAX bytes"
        );
        let idx = self.blobs.len() as u32;
        self.blobs.push(bytes);
        idx
    }

    /// The blob holding the custom encoding name `name`, pushed on first use. Such a blob belongs to no node,
    /// so nothing ever rewrites it.
    pub(crate) fn intern_encoding_name(&mut self, name: Cow<'a, [u8]>) -> u32 {
        if let Some(&blob) = self.encoding_blobs.get(name.as_ref()) {
            return blob;
        }
        let blob = self.push_blob(name.clone());
        self.encoding_blobs.insert(name, blob);
        blob
    }

    pub(crate) fn push_link_entry(&mut self, id: ValueId) {
        self.links.push(id);
    }

    /// A `Float` of `value`, with the text and the mantissa tail kept for it, if any.
    pub(crate) fn push_float_value(
        &mut self,
        value: f64,
        text: Option<Cow<'a, [u8]>>,
        tail: Option<Cow<'a, [u8]>>,
    ) -> ValueId {
        let id = self.push_node(Node::float(value));
        if let Some(text) = text {
            let blob = self.push_blob(text);
            self.float_texts.insert(id, blob);
        }
        if let Some(tail) = tail {
            let blob = self.push_blob(tail);
            self.float_tails.insert(id, blob);
        }
        id
    }

    /// A float read from Ruby's text for it, as Ruby reads it (see [`crate::float::parse`]). A float with a tail keeps
    /// the text it came with, so that it dumps as it was read.
    pub(crate) fn push_float_read(&mut self, bytes: Cow<'a, [u8]>) -> ValueId {
        let version = self.version.unwrap_or_default();
        let (value, tail) = crate::float::parse(&bytes, version);
        let Some(start) = tail.map(|tail| bytes.len() - tail.len()) else {
            return self.push_float_value(value, None, None);
        };
        // The tail is the bytes after the NUL that ends the text.
        let (text, tail) = match bytes {
            Cow::Borrowed(bytes) => (Cow::Borrowed(&bytes[..start - 1]), Cow::Borrowed(&bytes[start..])),
            Cow::Owned(mut bytes) => {
                let tail = bytes.split_off(start);
                bytes.truncate(start - 1);
                (Cow::Owned(bytes), Cow::Owned(tail))
            }
        };
        self.push_float_value(value, Some(text), Some(tail))
    }

    pub(crate) fn resolve_link(&self, idx: u32) -> Option<ValueId> {
        self.links.get(idx as usize).copied()
    }

    /// The tag a new symbol gets from the builder when nothing says which: that of
    /// [`crate::encoding::default_symbol_encoding`], except that Ruby 1.8 has none.
    fn builder_tag(&self, bytes: &[u8]) -> u8 {
        if self.version.is_some_and(RubyVersion::is_1_8) {
            crate::encoding::ENCODING_ASCII_8BIT
        } else {
            crate::encoding::default_symbol_encoding(bytes)
        }
    }

    /// Marks a symbol the builder was given, if Ruby 1.9 writes it inside an empty wrapper: a binary one.
    fn wrap_for_version(&mut self, id: SymId) {
        if self.version.is_some_and(RubyVersion::is_1_9)
            && self.symbol_encoding(id) == crate::encoding::ENCODING_ASCII_8BIT
            && !self.symbol_bytes(id).is_ascii()
        {
            self.mark_symbol_wrapped(id);
        }
    }

    /// Interns `bytes` with the default tag for them; used for class, member and ivar names.
    pub(crate) fn intern_symbol(&mut self, bytes: Cow<'a, [u8]>) -> SymId {
        let encoding = self.builder_tag(&bytes);
        let id = self.intern_symbol_tagged(bytes, encoding, None);
        self.wrap_for_version(id);
        id
    }

    /// [`Arena::intern_symbol`] for borrowed bytes: copies them only if the symbol is new.
    pub(crate) fn intern_bytes(&mut self, bytes: &[u8]) -> SymId {
        let encoding = self.builder_tag(bytes);
        self.sync_intern();
        if let Some(id) = self.find_symbol(bytes, encoding, None) {
            return id;
        }
        self.intern_symbol(Cow::Owned(bytes.to_vec()))
    }

    /// Interns `bytes` with `encoding` (and, for `ENCODING_CUSTOM`, the name in blob `custom`, from
    /// [`Arena::intern_encoding_name`]): one `SymId` per (content, tag).
    pub(crate) fn intern_symbol_tagged(&mut self, bytes: Cow<'a, [u8]>, encoding: u8, custom: Option<u32>) -> SymId {
        self.sync_intern();
        if let Some(id) = self.find_symbol(&bytes, encoding, custom) {
            return id;
        }
        let id = self.symbols.len() as u32;
        // Borrowed bytes stay borrowed in the key; owned ones are cloned.
        self.sym_intern.insert((bytes.clone(), encoding, custom), id);
        self.symbols.push(bytes);
        self.sym_encodings.push(encoding);
        if let Some(blob) = custom {
            self.sym_custom.insert(id, blob);
        }
        self.sym_indexed = self.symbols.len();
        id
    }

    /// The symbol with this content and tag, if any. Needs `sync_intern` first.
    fn find_symbol(&self, bytes: &[u8], encoding: u8, custom: Option<u32>) -> Option<SymId> {
        // The map is covariant in its keys' lifetime, so a key borrowing the arguments can query it.
        let index: &BTreeMap<SymKey<'_>, SymId> = &self.sym_intern;
        index.get(&(Cow::Borrowed(bytes), encoding, custom)).copied()
    }

    /// The bare (`ENCODING_ASCII_8BIT`) symbol with `bytes`, if the arena has one.
    pub(crate) fn bare_symbol(&self, bytes: &[u8]) -> Option<SymId> {
        if self.sym_indexed == self.symbols.len() {
            return self.find_symbol(bytes, crate::encoding::ENCODING_ASCII_8BIT, None);
        }
        (0..self.symbols.len() as u32).find(|&id| {
            self.sym_encodings[id as usize] == crate::encoding::ENCODING_ASCII_8BIT
                && self.symbols[id as usize].as_ref() == bytes
        })
    }

    /// Drops the symbol lookup table, for after symbols change their tags.
    pub(crate) fn forget_symbol_index(&mut self) {
        self.sym_intern.clear();
        self.sym_indexed = 0;
    }

    /// Indexes symbols missing from the lookup table; `into_owned` leaves it empty, so read-only arenas never pay for it.
    fn sync_intern(&mut self) {
        // By blob index, so a long shared name is compared once.
        let mut shared = BTreeMap::new();
        for id in self.sym_indexed..self.symbols.len() {
            let custom = self.sym_custom.get(&(id as SymId)).map(|&own| {
                *shared.entry(own).or_insert_with(|| {
                    let name: &[u8] = &self.blobs[own as usize];
                    if let Some(&blob) = self.encoding_blobs.get(name) {
                        return blob;
                    }
                    self.encoding_blobs.insert(self.blobs[own as usize].clone(), own);
                    own
                })
            });
            let key = (self.symbols[id].clone(), self.sym_encodings[id], custom);
            self.sym_intern.entry(key).or_insert(id as SymId);
        }
        self.sym_indexed = self.symbols.len();
    }

    pub(crate) fn reserve_children(&mut self, n: usize) -> u32 {
        let start = self.children.len() as u32;
        self.children.resize(self.children.len() + n, 0);
        start
    }

    pub(crate) fn reserve_members(&mut self, n: usize) -> u32 {
        let start = self.members.len() as u32;
        self.members.resize(self.members.len() + n, (NO_SYM, 0));
        start
    }

    pub(crate) fn add_extension(&mut self, id: ValueId, module: SymId) {
        self.extensions.push((id, module));
    }

    /// Copies every borrowed payload, detaching the arena from the input's lifetime.
    #[must_use]
    pub fn into_owned(self) -> Arena<'static> {
        Arena {
            nodes: self.nodes,
            children: self.children,
            members: self.members,
            symbols: self.symbols.into_iter().map(|c| Cow::Owned(c.into_owned())).collect(),
            sym_encodings: self.sym_encodings,
            sym_custom: self.sym_custom,
            sym_wrapped: self.sym_wrapped,
            blobs: self.blobs.into_iter().map(|c| Cow::Owned(c.into_owned())).collect(),
            links: self.links,
            extensions: self.extensions,
            custom_encodings: self.custom_encodings,
            name_nodes: self.name_nodes,
            extra_ivars: self.extra_ivars,
            wrappers: self.wrappers,
            float_tails: self.float_tails,
            float_texts: self.float_texts,
            root: self.root,
            version: self.version,
            mantissa_bytes: self.mantissa_bytes,
            sym_intern: BTreeMap::new(),
            sym_indexed: 0,
            encoding_blobs: BTreeMap::new(),
        }
    }
}

impl Arena<'static> {
    /// A new arena to build by hand, with `nil` as its root.
    #[must_use]
    pub fn builder() -> Self {
        // Node 0 is the root, so dumping an untouched builder writes `nil`.
        let mut arena = Self::new();
        arena.push_nil();
        arena
    }

    /// [`Arena::builder`] for data Ruby `version` writes. Names and symbols get the tags it gives them,
    /// [`Arena::push_string`] and [`Arena::push_f64`] write what it would, and what it cannot load is refused. A
    /// method given an encoding or text keeps it as given.
    #[must_use]
    pub fn builder_for(version: RubyVersion) -> Self {
        let mut arena = Self::builder();
        arena.version = Some(version);
        arena
    }
}

/// Construction and mutation. Payloads are owned, so this works on fresh and loaded arenas alike.
impl Arena<'_> {
    pub fn push_nil(&mut self) -> ValueId {
        self.push_node(Node::new(Kind::Nil))
    }

    pub fn push_bool(&mut self, value: bool) -> ValueId {
        self.push_node(Node::new(if value { Kind::True } else { Kind::False }))
    }

    /// Ruby's fixnums are 31-bit, so a value outside `-2^30..2^30` makes a [`Kind::Bignum`], as Ruby writes it.
    pub fn push_fixnum(&mut self, value: i32) -> ValueId {
        if !FIXNUM_RANGE.contains(&value) {
            return self.push_bignum(value < 0, value.unsigned_abs().to_le_bytes().to_vec());
        }
        let mut node = Node::new(Kind::Fixnum);
        node.a = value as u32;
        self.push_node(node)
    }

    /// `magnitude_le` is the absolute value, little-endian. High zero bytes are dropped, as Ruby drops them.
    pub fn push_bignum(&mut self, negative: bool, mut magnitude_le: Vec<u8>) -> ValueId {
        magnitude_le.truncate(crate::bignum::normalize_magnitude(&magnitude_le).len());
        let negative = negative && !magnitude_le.is_empty();
        let idx = self.push_blob(Cow::Owned(magnitude_le));
        let mut node = Node::new(Kind::Bignum);
        node.a = idx;
        if negative {
            node.flags = node.flags.with(Flags::NEGATIVE);
        }
        self.push_node(node)
    }

    /// A float from Ruby's text for it, read as Ruby reads it: the number the text starts with, and the mantissa
    /// bytes after its NUL if there are any (the same rules as [`ValueRef::as_f64`](crate::ValueRef::as_f64)). Text that is no number reads as `0.0`.
    /// On a Ruby 1.9.2 or earlier arena, a float without mantissa bytes gets the ones its value has, as
    /// [`Arena::push_f64`] gives them.
    pub fn push_float(&mut self, ascii: Vec<u8>) -> ValueId {
        let id = self.push_float_read(Cow::Owned(ascii));
        if self.version.unwrap_or_default() <= RubyVersion::V1_9_2 && self.float_tail(id).is_none() {
            let tail = crate::float::tail(self.node(id).float_value());
            self.set_float_tail(id, tail);
        }
        id
    }

    /// A float from its text and its mantissa tail, as an envelope gives them. `None` if the text has a NUL, or the
    /// tail is empty or does not follow a number.
    #[cfg(feature = "serde")]
    pub(crate) fn push_float_with_mantissa(&mut self, text: Vec<u8>, mantissa: &[u8]) -> Option<ValueId> {
        if text.contains(&0) {
            return None;
        }
        let mut bytes = text.clone();
        bytes.push(0);
        bytes.extend_from_slice(mantissa);
        // An envelope does not say which Ruby read the float, and they differ in where a number ends. The dump is read
        // back as `version`, so only a float that `version` reads with the same tail is kept: otherwise the dump would
        // change on the next load, and a mantissa only an older Ruby takes is refused.
        let version = self.version.unwrap_or_default();
        let (value, tail) = crate::float::parse(&bytes, version);
        tail?;
        Some(self.push_float_value(value, Some(Cow::Owned(text)), Some(Cow::Owned(mantissa.to_vec()))))
    }

    /// Gives float `id` the mantissa tail `tail`, or none. A tail given here is computed, so it goes with the 17-digit
    /// text: any text kept from before is dropped.
    pub(crate) fn set_float_tail(&mut self, id: ValueId, tail: Option<Vec<u8>>) {
        self.float_texts.remove(&id);
        if let Some(tail) = tail {
            let blob = self.push_blob(Cow::Owned(tail));
            self.float_tails.insert(id, blob);
        } else {
            self.float_tails.remove(&id);
        }
    }

    /// The mantissa tail stored for float `id`, if it has one.
    fn float_tail(&self, id: ValueId) -> Option<&[u8]> {
        self.float_tails.get(&id).map(|&blob| self.blob(blob))
    }

    /// The text kept for float `id`, if its own text had to be kept.
    fn float_text(&self, id: ValueId) -> Option<&[u8]> {
        self.float_texts.get(&id).map(|&blob| self.blob(blob))
    }

    /// The text `dump` writes for float `id`, and the mantissa tail after it, if any; see
    /// [`Arena::set_mantissa_bytes`].
    pub(crate) fn float_dump(&self, id: ValueId) -> (Vec<u8>, Option<Cow<'_, [u8]>>) {
        let mut text = Vec::with_capacity(32);
        let tail = self.float_dump_into(id, &mut text);
        (text, tail)
    }

    /// [`Arena::float_dump`], with the text appended to `out`, so that `dump` reuses one buffer for every float.
    pub(crate) fn float_dump_into(&self, id: ValueId, out: &mut Vec<u8>) -> Option<Cow<'_, [u8]>> {
        let value = self.node(id).float_value();
        let tail = match self.mantissa_bytes {
            Some(false) => None,
            Some(true) => crate::float::tail(value).map(Cow::Owned),
            None => self.float_tail(id).map(Cow::Borrowed),
        };
        // Ruby 1.9.2 and earlier write 17 digits; a tail only comes with those, so it also selects them.
        let seventeen = tail.is_some() || self.version.unwrap_or_default() <= RubyVersion::V1_9_2;
        // A tail loaded with its text keeps it; otherwise the text is the 17 digits the tail reads with.
        match self
            .float_text(id)
            .filter(|_| self.mantissa_bytes.is_none() && tail.is_some())
        {
            Some(text) => out.extend_from_slice(text),
            None => crate::float::text_into(value, seventeen, out),
        }
        tail
    }

    /// How `dump` writes the mantissa tails Ruby 1.9.2 and earlier append to a float's text. `None` (the default)
    /// writes the tail a float was loaded or built with, and none otherwise. `Some(false)` writes no tail at all.
    /// `Some(true)` writes the tail of every float that has one, whatever it was loaded or built with.
    #[must_use]
    pub const fn mantissa_bytes(&self) -> Option<bool> {
        self.mantissa_bytes
    }

    /// Sets how `dump` writes mantissa tails; see [`Arena::mantissa_bytes`].
    pub const fn set_mantissa_bytes(&mut self, mode: Option<bool>) {
        self.mantissa_bytes = mode;
    }

    pub fn push_bytes(&mut self, bytes: Vec<u8>) -> ValueId {
        let idx = self.push_blob(Cow::Owned(bytes));
        let mut node = Node::new(Kind::Bytes);
        node.a = idx;
        self.push_node(node)
    }

    /// A float the arena's Ruby writes (see [`Arena::version`], Ruby 4.0 without one): one that writes mantissa tails,
    /// 1.9.2 and earlier, keeps the tail its value needs.
    pub fn push_f64(&mut self, value: f64) -> ValueId {
        let tail = if self.version.unwrap_or_default() <= RubyVersion::V1_9_2 {
            crate::float::tail(value)
        } else {
            None
        };
        self.push_float_value(value, None, tail.map(Cow::Owned))
    }

    /// The encoding of a string made from Rust text: UTF-8, which Ruby 1.8 strings cannot say.
    fn text_encoding(&self) -> u8 {
        if self.version.is_some_and(RubyVersion::is_1_8) {
            crate::encoding::ENCODING_ASCII_8BIT
        } else {
            crate::encoding::ENCODING_UTF_8
        }
    }

    /// A UTF-8 Ruby string (`text` is a Rust `String`, so always well-formed).
    /// Dumps with a plain `:E => true` ivar, as Ruby's own UTF-8 literals do. For Ruby 1.8, whose strings have no
    /// encoding, it is a [`Kind::Bytes`] holding the UTF-8 bytes.
    pub fn push_string(&mut self, text: alloc::string::String) -> ValueId {
        self.push_str_node(text.into_bytes(), self.text_encoding())
    }

    /// A string tagged with a known encoding id. `None` if the id is not in the fixed table.
    pub fn push_str_with_encoding(&mut self, bytes: Vec<u8>, encoding_id: u8) -> Option<ValueId> {
        crate::encoding::encoding_name(encoding_id)?;
        Some(self.push_str_node(bytes, encoding_id))
    }

    fn push_str_node(&mut self, bytes: Vec<u8>, encoding_id: u8) -> ValueId {
        if encoding_id == crate::encoding::ENCODING_ASCII_8BIT {
            return self.push_bytes(bytes);
        }
        let idx = self.push_blob(Cow::Owned(bytes));
        let mut node = Node::new(Kind::Str);
        node.a = idx;
        node.b = u32::from(encoding_id);
        self.push_node(node)
    }

    /// A string tagged with an encoding name; names outside the fixed table (including empty names) are kept verbatim.
    pub fn push_str_with_encoding_name(&mut self, bytes: Vec<u8>, encoding_name: &[u8]) -> ValueId {
        let (id, custom) = self.resolve_encoding_name(encoding_name);
        let value = self.push_str_node(bytes, id);
        if let Some(blob) = custom {
            self.custom_encodings.insert(value, blob);
        }
        value
    }

    /// A symbol with the default tag for its bytes (see [`crate::encoding::default_symbol_encoding`]).
    pub fn push_symbol(&mut self, bytes: Vec<u8>) -> ValueId {
        let sym = self.intern_symbol(Cow::Owned(bytes));
        self.push_symbol_node(sym)
    }

    fn push_symbol_node(&mut self, sym: SymId) -> ValueId {
        let mut node = Node::new(Kind::Symbol);
        node.a = sym;
        self.push_node(node)
    }

    /// Whether the builder's Ruby can load a symbol of `bytes` tagged `encoding` (with its name in blob `custom` for
    /// `ENCODING_CUSTOM`): from 1.9 on, the bytes must be characters of the encoding.
    fn takes_tag(&self, bytes: &[u8], encoding: u8, custom: Option<u32>) -> bool {
        let Some(version) = self.version.filter(|version| !version.is_1_8()) else {
            return true;
        };
        let name = custom.map_or_else(
            || crate::encoding::encoding_name(encoding).unwrap_or_default(),
            |blob| self.blob(blob),
        );
        !name.contains(&0) && crate::encoding::takes_symbol(version, bytes, name)
    }

    fn push_tagged_symbol(&mut self, bytes: Vec<u8>, encoding: u8, custom: Option<u32>) -> Option<ValueId> {
        if !self.takes_tag(&bytes, encoding, custom) {
            return None;
        }
        let sym = self.intern_symbol_tagged(Cow::Owned(bytes), encoding, custom);
        self.wrap_for_version(sym);
        Some(self.push_symbol_node(sym))
    }

    /// A symbol with a known encoding id (`ENCODING_ASCII_8BIT` = untagged). `None` if the id is not in the fixed table,
    /// or the builder's Ruby cannot load `bytes` in that encoding.
    pub fn push_symbol_with_encoding(&mut self, bytes: Vec<u8>, encoding_id: u8) -> Option<ValueId> {
        crate::encoding::encoding_name(encoding_id)?;
        self.push_tagged_symbol(bytes, encoding_id, None)
    }

    /// A symbol tagged with an encoding name; resolved as in [`Arena::push_str_with_encoding_name`]. `None` if the
    /// builder's Ruby cannot load `bytes` in that encoding.
    pub fn push_symbol_with_encoding_name(&mut self, bytes: Vec<u8>, encoding_name: &[u8]) -> Option<ValueId> {
        let (id, custom) = self.resolve_encoding_name(encoding_name);
        self.push_tagged_symbol(bytes, id, custom)
    }

    /// The id of an encoding name, and the blob holding the name if it is not in the fixed table.
    fn resolve_encoding_name(&mut self, encoding_name: &[u8]) -> (u8, Option<u32>) {
        if let Some(id) = crate::encoding::encoding_id(encoding_name) {
            return (id, None);
        }
        let blob = self.intern_encoding_name(Cow::Owned(encoding_name.to_vec()));
        (crate::encoding::ENCODING_CUSTOM, Some(blob))
    }

    /// An untagged (`ASCII-8BIT`) regexp; see [`Arena::push_regexp_with_encoding_name`] for a tagged one.
    pub fn push_regexp(&mut self, source: Vec<u8>, options: u8) -> ValueId {
        let idx = self.push_blob(Cow::Owned(source));
        let mut node = Node::new(Kind::Regexp);
        node.a = idx;
        node.b = u32::from(options);
        self.push_node(node)
    }

    /// A regexp tagged with an encoding name; resolved as in [`Arena::push_str_with_encoding_name`].
    pub fn push_regexp_with_encoding_name(&mut self, source: Vec<u8>, options: u8, encoding_name: &[u8]) -> ValueId {
        let idx = self.push_blob(Cow::Owned(source));
        let mut node = Node::new(Kind::Regexp);
        node.a = idx;
        let (id, custom) = self.resolve_encoding_name(encoding_name);
        node.b = u32::from(options) | (u32::from(id) << 8);
        let value = self.push_node(node);
        if let Some(blob) = custom {
            self.custom_encodings.insert(value, blob);
        }
        value
    }

    /// Whether `id` names a node of this arena.
    #[inline]
    #[must_use]
    pub fn contains(&self, id: ValueId) -> bool {
        (id as usize) < self.nodes.len()
    }

    /// `None` if any element is not a node of this arena.
    pub fn push_array(&mut self, elements: &[ValueId]) -> Option<ValueId> {
        if !elements.iter().all(|&id| self.contains(id)) {
            return None;
        }
        let start = self.reserve_children(elements.len());
        self.children[start as usize..start as usize + elements.len()].copy_from_slice(elements);
        let mut node = Node::new(Kind::Array);
        node.a = start;
        node.b = elements.len() as u32;
        Some(self.push_node(node))
    }

    /// `None` if any id is not a node of this arena.
    pub fn push_hash(&mut self, pairs: &[(ValueId, ValueId)], default: Option<ValueId>) -> Option<ValueId> {
        self.push_hash_from(pairs.iter().copied(), pairs.len(), default)
    }

    /// [`Self::push_hash`] for keys and values held in two arrays. `None` if their lengths differ or any id is not a
    /// node of this arena.
    pub fn push_hash_columns(
        &mut self,
        keys: &[ValueId],
        values: &[ValueId],
        default: Option<ValueId>,
    ) -> Option<ValueId> {
        if keys.len() != values.len() {
            return None;
        }
        self.push_hash_from(keys.iter().copied().zip(values.iter().copied()), keys.len(), default)
    }

    /// `pairs` yields `len` pairs, twice over (once to check, once to store).
    fn push_hash_from(
        &mut self,
        pairs: impl Iterator<Item = (ValueId, ValueId)> + Clone,
        len: usize,
        default: Option<ValueId>,
    ) -> Option<ValueId> {
        let valid = pairs.clone().all(|(k, v)| self.contains(k) && self.contains(v))
            && default.is_none_or(|id| self.contains(id));
        if !valid {
            return None;
        }
        let extra = usize::from(default.is_some());
        let start = self.reserve_children(len * 2 + extra);
        for (i, (k, v)) in pairs.enumerate() {
            self.children[start as usize + i * 2] = k;
            self.children[start as usize + i * 2 + 1] = v;
        }
        let mut node = Node::new(Kind::Hash);
        node.a = start;
        node.b = len as u32;
        if let Some(default) = default {
            self.children[start as usize + len * 2] = default;
            node.flags = node.flags.with(Flags::HAS_DEFAULT);
        }
        Some(self.push_node(node))
    }

    /// `None` if `class` is empty or any value is not a node of this arena.
    pub fn push_struct(&mut self, class: Vec<u8>, members: &[(Vec<u8>, ValueId)]) -> Option<ValueId> {
        self.push_members(Kind::Struct, class, members)
    }

    fn push_members(&mut self, kind: Kind, class: Vec<u8>, members: &[(Vec<u8>, ValueId)]) -> Option<ValueId> {
        if class.is_empty() || !members.iter().all(|&(_, id)| self.contains(id)) {
            return None;
        }
        // An object's members are instance variables; a struct's are not.
        if let (Kind::Object, Some(version)) = (kind, self.version) {
            let node = Node::new(kind);
            if members
                .iter()
                .any(|(name, id)| self.builder_ivar_refusal(version, &node, name, *id))
            {
                return None;
            }
        }
        let class_sym = self.intern_symbol(Cow::Owned(class));
        let start = self.reserve_members(members.len());
        for (i, (name, value)) in members.iter().enumerate() {
            let sym = self.intern_bytes(name);
            self.members[start as usize + i] = (sym, *value);
        }
        Some(self.push_members_node(kind, class_sym, start, members.len()))
    }

    fn push_members_node(&mut self, kind: Kind, class: SymId, start: u32, len: usize) -> ValueId {
        let mut node = Node::new(kind);
        node.class = class;
        node.a = start;
        node.b = len as u32;
        self.push_node(node)
    }

    /// [`Arena::push_struct`] / [`Arena::push_object`] (by `kind`) with names that are already symbols, tags
    /// included.
    #[cfg(feature = "serde")]
    pub(crate) fn push_members_sym(
        &mut self,
        kind: Kind,
        class: SymId,
        members: &[(SymId, ValueId)],
    ) -> Option<ValueId> {
        if self.symbol_bytes(class).is_empty() || !members.iter().all(|&(_, id)| self.contains(id)) {
            return None;
        }
        let start = self.reserve_members(members.len());
        self.members[start as usize..start as usize + members.len()].copy_from_slice(members);
        Some(self.push_members_node(kind, class, start, members.len()))
    }

    /// The symbol for `bytes` carrying the encoding named `encoding`, or the one the builder gives a name
    /// ([`crate::encoding::default_symbol_encoding`]) when there is none.
    #[cfg(feature = "serde")]
    pub(crate) fn name_symbol(&mut self, bytes: Vec<u8>, encoding: Option<&[u8]>) -> SymId {
        match encoding {
            None => self.intern_symbol(Cow::Owned(bytes)),
            Some(name) => {
                let (id, custom) = self.resolve_encoding_name(name);
                self.intern_symbol_tagged(Cow::Owned(bytes), id, custom)
            }
        }
    }

    /// The name of the encoding `sym` is tagged with, when that is not the tag its bytes would be given anyway
    /// (so, `None` for nearly every name); for the envelope, which says a tag only when it has to.
    #[must_use]
    pub fn symbol_unusual_tag(&self, sym: SymId) -> Option<&[u8]> {
        let tag = self.symbol_encoding(sym);
        if tag == crate::encoding::default_symbol_encoding(self.symbol_bytes(sym)) {
            return None;
        }
        if tag == crate::encoding::ENCODING_CUSTOM {
            self.symbol_custom_encoding(sym)
        } else {
            crate::encoding::encoding_name(tag)
        }
    }

    /// `None` if `class` is empty or any ivar value is not a node of this arena.
    pub fn push_object(&mut self, class: Vec<u8>, ivars: &[(Vec<u8>, ValueId)]) -> Option<ValueId> {
        self.push_members(Kind::Object, class, ivars)
    }

    /// `None` if `path` is empty.
    pub fn push_class(&mut self, path: Vec<u8>) -> Option<ValueId> {
        let utf8 = self.tags_paths() && Self::is_non_ascii_utf8(&path);
        let id = self.push_path(Kind::Class, path, false)?;
        self.tag_path(id, utf8);
        Some(id)
    }

    /// `None` if `path` is empty.
    pub fn push_module(&mut self, path: Vec<u8>, old: bool) -> Option<ValueId> {
        // A legacy module takes no instance variable on the Rubies that tag paths.
        let utf8 = self.tags_paths() && !(old && self.version.is_some()) && Self::is_non_ascii_utf8(&path);
        let id = self.push_path(Kind::Module, path, old)?;
        self.tag_path(id, utf8);
        Some(id)
    }

    /// A class or module with no UTF-8 tag, whatever its bytes; the caller adds one. `None` if `path` is empty.
    pub(crate) fn push_path(&mut self, kind: Kind, path: Vec<u8>, old: bool) -> Option<ValueId> {
        if path.is_empty() {
            return None;
        }
        let idx = self.push_blob(Cow::Owned(path));
        let mut node = Node::new(kind);
        node.a = idx;
        if old {
            node.flags = node.flags.with(Flags::OLD_MODULE);
        }
        Some(self.push_node(node))
    }

    /// Whether the arena's Ruby writes the encoding of a class or module reference: 3.3 and later do.
    fn tags_paths(&self) -> bool {
        self.version.is_none_or(|version| version >= RubyVersion::V3_3)
    }

    const fn is_non_ascii_utf8(path: &[u8]) -> bool {
        !path.is_ascii() && core::str::from_utf8(path).is_ok()
    }

    /// A non-ASCII path is UTF-8 tagged, as Ruby writes it, so Ruby finds the constant.
    fn tag_path(&mut self, id: ValueId, utf8: bool) {
        if utf8 {
            let yes = self.push_bool(true);
            self.push_extra_ivar(id, b"E", yes);
        }
    }

    /// Makes `id` the value [`crate::dump::dump`] writes. `false` if `id` is not a node of this arena.
    pub fn set_root(&mut self, id: ValueId) -> bool {
        let valid = self.contains(id);
        if valid {
            self.root = id;
        }
        valid
    }

    /// A `marshal_dump` wrapper (`TYPE_USRMARSHAL`) of `class` around `body`. `None` if `class` is empty or `body` is not a node.
    pub fn push_user_marshal(&mut self, class: Vec<u8>, body: ValueId) -> Option<ValueId> {
        self.push_wrapper(Flags::USER_MARSHAL, class, body)
    }

    /// A `_dump_data` wrapper (`TYPE_DATA`); see [`Arena::push_user_marshal`].
    pub fn push_data(&mut self, class: Vec<u8>, body: ValueId) -> Option<ValueId> {
        self.push_wrapper(Flags::DATA, class, body)
    }

    fn push_wrapper(&mut self, flag: Flags, class: Vec<u8>, body: ValueId) -> Option<ValueId> {
        if class.is_empty() || !self.contains(body) {
            return None;
        }
        let class = self.intern_symbol(Cow::Owned(class));
        self.push_wrapper_sym(flag, class, body)
    }

    pub(crate) fn push_wrapper_sym(&mut self, flag: Flags, class: SymId, body: ValueId) -> Option<ValueId> {
        if self.symbol_bytes(class).is_empty() || !self.contains(body) {
            return None;
        }
        // The wrapper is the newest node, so no body can lead back to it.
        let mut node = Node::new(Kind::Nil);
        node.flags = flag;
        node.class = class;
        let id = self.push_node(node);
        self.wrappers.push((id, body));
        Some(id)
    }

    /// Makes `id` an instance of subclass `class` of its built-in type (`TYPE_UCLASS`). `false` unless `id` is a
    /// string, regexp, array or hash that is not a `_dump` value, or `class` is empty.
    pub fn set_user_class(&mut self, id: ValueId, class: Vec<u8>) -> bool {
        let id = self.resolve(id);
        if class.is_empty() || !self.can_set_user_class(id) {
            return false;
        }
        let sym = self.intern_symbol(Cow::Owned(class));
        self.set_user_class_sym(id, sym)
    }

    fn can_set_user_class(&self, id: ValueId) -> bool {
        self.nodes.get(id as usize).is_some_and(|node| {
            matches!(
                node.kind,
                Kind::Bytes | Kind::Str | Kind::Regexp | Kind::Array | Kind::Hash
            ) && !node.flags.intersects(Flags::USER_DEFINED.with(Flags::WRAPPER))
        })
    }

    pub(crate) fn set_user_class_sym(&mut self, id: ValueId, sym: SymId) -> bool {
        let id = self.resolve(id);
        if self.symbol_bytes(sym).is_empty() || !self.can_set_user_class(id) {
            return false;
        }
        // A hash marked as comparing by identity stays so when it is given a subclass, and drops the
        // subclass bit if re-classed back to `Hash`.
        if self.identity_marked(id) && self.symbol_bytes(sym) != b"Hash" {
            self.nodes[id as usize].bits |= Node::IDENTITY_SUBCLASS;
        } else if self.symbol_bytes(sym) == b"Hash" {
            self.nodes[id as usize].bits &= !Node::IDENTITY_SUBCLASS;
        }
        let node = &mut self.nodes[id as usize];
        node.class = sym;
        node.flags = node.flags.with(Flags::USER_CLASS);
        true
    }

    /// Whether `id` is a hash whose one marker is `Hash`, which says it compares by identity.
    fn identity_marked(&self, id: ValueId) -> bool {
        let node = &self.nodes[id as usize];
        node.kind == Kind::Hash
            && node.flags.contains(Flags::USER_CLASS)
            && node.bits & Node::IDENTITY_SUBCLASS == 0
            && self.symbol_bytes(node.class) == b"Hash"
    }

    /// Makes the hash `id` compare its keys by identity, which Ruby 3.3+ writes as a `TYPE_UCLASS` marker naming
    /// `Hash`, after its subclass's marker if it has one. `false` unless `id` is a hash.
    pub fn set_compare_by_identity(&mut self, id: ValueId) -> bool {
        let id = self.resolve(id);
        let Some(&node) = self.nodes.get(id as usize) else {
            return false;
        };
        if node.kind != Kind::Hash || self.version.is_some_and(|version| version < RubyVersion::V3_3) {
            return false;
        }
        if !node.flags.contains(Flags::USER_CLASS) {
            let sym = self.intern_bytes(b"Hash");
            return self.set_user_class_sym(id, sym);
        }
        if self.symbol_bytes(node.class) != b"Hash" {
            self.nodes[id as usize].bits |= Node::IDENTITY_SUBCLASS;
        }
        true
    }

    /// Gives the user-class hash `id` the second `Hash` marker. Unlike [`Arena::set_compare_by_identity`], this does so
    /// even when the first marker already names `Hash`, as a loaded stream can.
    #[cfg(feature = "serde")]
    pub(crate) fn mark_identity_subclass(&mut self, id: ValueId) {
        let id = self.resolve(id);
        self.nodes[id as usize].bits |= Node::IDENTITY_SUBCLASS;
    }

    /// Undoes [`Arena::set_user_class`]; `false` if `id` has no user class.
    pub fn clear_user_class(&mut self, id: ValueId) -> bool {
        let id = self.resolve(id);
        let Some(node) = self.nodes.get_mut(id as usize) else {
            return false;
        };
        if !node.flags.contains(Flags::USER_CLASS) {
            return false;
        }
        node.class = NO_SYM;
        node.flags = node.flags.without(Flags::USER_CLASS);
        node.bits &= !Node::IDENTITY_SUBCLASS;
        true
    }

    /// Makes bytes or a string the `_dump` result of `class` (`TYPE_USERDEF`). `false` unless `id` is bytes or
    /// a string without a user class, or `class` is empty.
    pub fn set_user_defined(&mut self, id: ValueId, class: Vec<u8>) -> bool {
        let id = self.resolve(id);
        if class.is_empty() || !self.can_set_user_defined(id) {
            return false;
        }
        // The dump of a `_dump` value inside its own instance variables is nil, which is no encoding name.
        if self.version.is_some_and(|version| !version.is_1_8())
            && (self.extra_ivars.iter().map(|ivar| (ivar.1, ivar.2)))
                .chain(self.members.iter().copied())
                .any(|(name, value)| value == id && self.symbol_bytes(name) == b"encoding")
        {
            return false;
        }
        let sym = self.intern_symbol(Cow::Owned(class));
        self.set_user_defined_sym(id, sym)
    }

    fn can_set_user_defined(&self, id: ValueId) -> bool {
        self.nodes.get(id as usize).is_some_and(|node| {
            matches!(node.kind, Kind::Bytes | Kind::Str)
                && !node.flags.intersects(Flags::USER_CLASS.with(Flags::WRAPPER))
        })
    }

    pub(crate) fn set_user_defined_sym(&mut self, id: ValueId, sym: SymId) -> bool {
        let id = self.resolve(id);
        if self.symbol_bytes(sym).is_empty() || !self.can_set_user_defined(id) {
            return false;
        }
        let node = &mut self.nodes[id as usize];
        node.class = sym;
        node.flags = node.flags.with(Flags::USER_DEFINED);
        true
    }

    /// Whether `id` can carry an `extend` or instance variables. Not `nil`, booleans, fixnums or symbols,
    /// which Ruby cannot extend and the loader shares.
    pub(crate) fn can_carry_extras(&self, id: ValueId) -> bool {
        self.nodes.get(id as usize).is_some_and(|node| {
            !matches!(
                node.kind,
                Kind::Nil | Kind::True | Kind::False | Kind::Fixnum | Kind::Symbol
            ) || node.flags.intersects(Flags::WRAPPER)
        })
    }

    fn can_extend(&self, id: ValueId) -> bool {
        self.can_carry_extras(id)
            && self
                .version
                .is_none_or(|version| self.extension_refusal(version, id).is_none())
    }

    /// Records `Module#extend`ed `module` on `id` (`TYPE_EXTENDED`), in stream order. Stream order is the reverse
    /// of call order: `obj.extend(A).extend(B)` is `push_extension(B)` then `push_extension(A)`.
    /// `false` if `id` cannot be extended or `module` is empty.
    pub fn push_extension(&mut self, id: ValueId, module: Vec<u8>) -> bool {
        if module.is_empty() || !self.can_extend(id) {
            return false;
        }
        let sym = self.intern_symbol(Cow::Owned(module));
        self.push_extension_sym(id, sym)
    }

    pub(crate) fn push_extension_sym(&mut self, id: ValueId, sym: SymId) -> bool {
        if self.symbol_bytes(sym).is_empty() || !self.can_extend(id) {
            return false;
        }
        self.nodes[id as usize].flags = self.nodes[id as usize].flags.with(Flags::EXTENDED);
        // shortcut: a sorted `Vec` insert shifts the tail, so adding to ids in descending order (or to early values of
        // a big loaded arena) is quadratic. Measured on a 1.4M-node load with 110k such entries, 50k edits take 0.3-0.4 s;
        // a map would save that. No real input has that many (ordinary object ivars don't use this table), so it stays.
        let at = self.extensions.partition_point(|e| e.0 <= id);
        self.extensions.insert(at, (id, sym));
        true
    }

    /// Gives `target` an instance variable `name` (with its `@`) holding `value`, after any it already has.
    /// On an `Object` it becomes one more member. `false` if either id is not a node, `target` cannot carry
    /// ivars, or `name` is empty.
    pub fn push_extra_ivar(&mut self, target: ValueId, name: &[u8], value: ValueId) -> bool {
        if !self.can_push_extra_ivar(target, name, value) {
            return false;
        }
        let node = self.nodes[target as usize];
        if let Some(version) = self.version {
            if self.builder_ivar_refusal(version, &node, name, value) {
                return false;
            }
            // A class or module reference takes one encoding on 3.3 and later, which a new `E` replaces.
            if version >= RubyVersion::V2_7
                && matches!(node.kind, Kind::Class | Kind::Module)
                && self
                    .extra_ivars_of(target)
                    .iter()
                    .any(|ivar| self.symbol_bytes(ivar.1) != name)
            {
                return false;
            }
        }
        let sym = self.intern_bytes(name);
        if node.kind == Kind::Object && !node.flags.intersects(Flags::WRAPPER) {
            self.push_member(target, sym, value);
            return true;
        }
        self.insert_extra_ivar(target, sym, value);
        true
    }

    fn can_push_extra_ivar(&self, target: ValueId, name: &[u8], value: ValueId) -> bool {
        if name.is_empty() || !self.can_carry_extras(target) || !self.contains(value) {
            return false;
        }
        let node = self.nodes[target as usize];
        // Textual values carry their declared encoding in their own slot; accepting `E`/`encoding` here would
        // emit duplicate or conflicting encoding ivars on dump.
        if matches!(node.kind, Kind::Bytes | Kind::Str | Kind::Regexp) && !node.flags.intersects(Flags::WRAPPER) {
            let value_kind = self.nodes[value as usize].kind;
            let is_encoding = match name {
                b"E" => matches!(value_kind, Kind::True | Kind::False),
                b"encoding" => matches!(value_kind, Kind::Bytes | Kind::Str),
                _ => false,
            };
            if is_encoding {
                return false;
            }
        }
        true
    }

    /// Appends a member to the `Object` `target`. Members are one run of the table: a run with no room left that
    /// is not at the end moves there, with room up to the next power of two, so that growing several objects in turn
    /// costs linear memory.
    fn push_member(&mut self, target: ValueId, sym: SymId, value: ValueId) {
        let node = self.nodes[target as usize];
        let (start, len) = (node.a as usize, node.b as usize);
        if node.bits & Node::ROUNDED_RUN != 0 && !len.is_power_of_two() {
            self.members[start + len] = (sym, value);
        } else if start + len == self.members.len() {
            self.members.push((sym, value));
            self.nodes[target as usize].bits &= !Node::ROUNDED_RUN;
        } else {
            let moved = self.reserve_members((len + 1).next_power_of_two());
            self.members.copy_within(start..start + len, moved as usize);
            self.members[moved as usize + len] = (sym, value);
            let node = &mut self.nodes[target as usize];
            node.a = moved;
            node.bits |= Node::ROUNDED_RUN;
        }
        self.nodes[target as usize].b += 1;
    }

    /// Like [`Self::push_extra_ivar`], but an `Object` keeps the ivar beside its members, as the reader does for
    /// an `I` wrapper. Used where a stream says the ivar is an extra one (the envelope's `__ivars`), so that it
    /// comes back out as one.
    #[cfg(feature = "serde")]
    pub(crate) fn push_wrapper_ivar_sym(&mut self, target: ValueId, sym: SymId, value: ValueId) -> bool {
        if !self.can_push_extra_ivar(target, self.symbol_bytes(sym), value) {
            return false;
        }
        self.insert_extra_ivar(target, sym, value);
        true
    }

    pub(crate) fn insert_extra_ivar(&mut self, target: ValueId, sym: SymId, value: ValueId) {
        let kind = self.nodes[target as usize].kind;
        // `push_class`/`push_module` already tag a non-ASCII path UTF-8; an `E` given later replaces that tag. From 2.7 a
        // reference takes one tag at most, so a repeat of any tag replaces too.
        if matches!(kind, Kind::Class | Kind::Module)
            && (self.symbol_bytes(sym) == b"E" || self.version.is_some_and(|version| version >= RubyVersion::V2_7))
        {
            let lo = self.extra_ivars.partition_point(|e| e.0 < target);
            let hi = self.extra_ivars.partition_point(|e| e.0 <= target);
            if let Some(existing) = self.extra_ivars[lo..hi].iter_mut().find(|e| e.1 == sym) {
                existing.2 = value;
                return;
            }
        }
        // shortcut: quadratic for descending targets, like `push_extension_sym`; no real input gives a measurable gain
        // from a map.
        let at = self.extra_ivars.partition_point(|e| e.0 <= target);
        self.extra_ivars.insert(at, (target, sym, value));
    }

    /// The `children` index of element `index` of an `Array` or of a `Hash` entry's key; `None` if out of range.
    fn child_slot(&self, id: ValueId, kind: Kind, stride: usize, index: usize) -> Option<usize> {
        let node = self.nodes.get(self.resolve(id) as usize)?;
        (node.kind == kind && index < node.b as usize).then(|| node.a as usize + index * stride)
    }

    /// Pushes the value `make` builds and points `children[slot]` at it, returning the id it replaced. The slot is
    /// checked by the caller first, so a bad one pushes nothing.
    fn swap_child(&mut self, slot: usize, make: impl FnOnce(&mut Self) -> ValueId) -> ValueId {
        let new_value = make(self);
        core::mem::replace(&mut self.children[slot], new_value)
    }

    /// [`Arena::swap_child`] for `members[idx]`'s value.
    fn swap_member(&mut self, idx: usize, make: impl FnOnce(&mut Self) -> ValueId) -> ValueId {
        let new_value = make(self);
        core::mem::replace(&mut self.members[idx].1, new_value)
    }

    /// Repoints `id`'s array element `index` at `new_value`, returning the id it replaced. `None` if not an
    /// `Array` or out of bounds.
    pub fn set_array_value(&mut self, id: ValueId, index: usize, new_value: ValueId) -> Option<ValueId> {
        let slot = self.child_slot(id, Kind::Array, 1, index)?;
        if !self.contains(new_value) {
            return None;
        }
        Some(core::mem::replace(&mut self.children[slot], new_value))
    }

    /// Pushes `text` as a fresh UTF-8 string and overwrites array element
    /// `index` of `id` to reference it. See [`Arena::set_array_value`].
    pub fn set_array_string(&mut self, id: ValueId, index: usize, text: alloc::string::String) -> Option<ValueId> {
        let slot = self.child_slot(id, Kind::Array, 1, index)?;
        Some(self.swap_child(slot, |arena| arena.push_string(text)))
    }

    /// Pushes `bytes` as fresh untagged bytes and overwrites array element
    /// `index` of `id` to reference it. See [`Arena::set_array_value`].
    pub fn set_array_bytes(&mut self, id: ValueId, index: usize, bytes: Vec<u8>) -> Option<ValueId> {
        let slot = self.child_slot(id, Kind::Array, 1, index)?;
        Some(self.swap_child(slot, |arena| arena.push_bytes(bytes)))
    }

    /// Pushes `bytes` as a fresh symbol and overwrites array element `index`
    /// of `id` to reference it. See [`Arena::set_array_value`].
    pub fn set_array_symbol(&mut self, id: ValueId, index: usize, bytes: Vec<u8>) -> Option<ValueId> {
        let slot = self.child_slot(id, Kind::Array, 1, index)?;
        Some(self.swap_child(slot, |arena| arena.push_symbol(bytes)))
    }

    /// Pushes `value` as a fresh fixnum and overwrites array element `index`
    /// of `id` to reference it. See [`Arena::set_array_value`].
    pub fn set_array_fixnum(&mut self, id: ValueId, index: usize, value: i32) -> Option<ValueId> {
        let slot = self.child_slot(id, Kind::Array, 1, index)?;
        Some(self.swap_child(slot, |arena| arena.push_fixnum(value)))
    }

    /// Pushes `value` as a fresh bool and overwrites array element `index`
    /// of `id` to reference it. See [`Arena::set_array_value`].
    pub fn set_array_bool(&mut self, id: ValueId, index: usize, value: bool) -> Option<ValueId> {
        let slot = self.child_slot(id, Kind::Array, 1, index)?;
        Some(self.swap_child(slot, |arena| arena.push_bool(value)))
    }

    /// Repoints `id`'s hash entry `index` key at `new_key`, returning the id it replaced. `None` if not a `Hash`
    /// or out of bounds.
    pub fn set_hash_key(&mut self, id: ValueId, index: usize, new_key: ValueId) -> Option<ValueId> {
        let slot = self.child_slot(id, Kind::Hash, 2, index)?;
        if !self.contains(new_key) {
            return None;
        }
        Some(core::mem::replace(&mut self.children[slot], new_key))
    }

    /// Repoints `id`'s hash entry `index` value at `new_value`, returning the id it replaced. `None` if not a
    /// `Hash` or out of bounds.
    pub fn set_hash_value(&mut self, id: ValueId, index: usize, new_value: ValueId) -> Option<ValueId> {
        let slot = self.child_slot(id, Kind::Hash, 2, index)? + 1;
        if !self.contains(new_value) {
            return None;
        }
        Some(core::mem::replace(&mut self.children[slot], new_value))
    }

    /// Repoints `id`'s default value, returning the id it replaced. `None` if there is no default to replace;
    /// never adds one.
    pub fn set_hash_default(&mut self, id: ValueId, new_default: ValueId) -> Option<ValueId> {
        let node = *self.nodes.get(self.resolve(id) as usize)?;
        if node.kind != Kind::Hash || !node.flags.contains(Flags::HAS_DEFAULT) {
            return None;
        }
        if !self.contains(new_default) {
            return None;
        }
        let idx = node.a as usize + node.b as usize * 2;
        Some(core::mem::replace(&mut self.children[idx], new_default))
    }

    /// Index into `members` of `id`'s `Object`/`Struct` member `name` (see [`is_member_name`]).
    fn member_index(&self, id: ValueId, name: &[u8]) -> Option<usize> {
        let node = *self.nodes.get(self.resolve(id) as usize)?;
        if !matches!(node.kind, Kind::Object | Kind::Struct) {
            return None;
        }
        (0..node.b)
            .map(|i| (node.a + i) as usize)
            .find(|&idx| is_member_name(self.symbol_bytes(self.members[idx].0), name))
    }

    /// Repoints `id`'s member `name` at `new_value`, returning the id it replaced. Never adds a member.
    pub fn set_member_value(&mut self, id: ValueId, name: &[u8], new_value: ValueId) -> Option<ValueId> {
        let idx = self.member_index(id, name)?;
        if !self.contains(new_value) || self.member_refusal(id, name, new_value) {
            return None;
        }
        Some(core::mem::replace(&mut self.members[idx].1, new_value))
    }

    /// Whether the version of this arena refuses `value` as the instance variable `name` of the object `id`.
    fn member_refusal(&self, id: ValueId, name: &[u8], value: ValueId) -> bool {
        let id = self.resolve(id);
        self.version.is_some_and(|version| {
            self.node(id).kind == Kind::Object && self.builder_ivar_refusal(version, self.node(id), name, value)
        })
    }

    /// Pushes `text` as a fresh UTF-8 string and overwrites `id`'s `name`
    /// member to reference it. See [`Arena::set_member_value`].
    pub fn set_member_string(&mut self, id: ValueId, name: &[u8], text: alloc::string::String) -> Option<ValueId> {
        let idx = self.member_index(id, name)?;
        Some(self.swap_member(idx, |arena| arena.push_string(text)))
    }

    /// Pushes `bytes` as fresh untagged bytes and overwrites `id`'s `name`
    /// member to reference it. See [`Arena::set_member_value`].
    pub fn set_member_bytes(&mut self, id: ValueId, name: &[u8], bytes: Vec<u8>) -> Option<ValueId> {
        let idx = self.member_index(id, name)?;
        Some(self.swap_member(idx, |arena| arena.push_bytes(bytes)))
    }

    /// Pushes `bytes` as a fresh symbol and overwrites `id`'s `name` member
    /// to reference it. See [`Arena::set_member_value`].
    pub fn set_member_symbol(&mut self, id: ValueId, name: &[u8], bytes: Vec<u8>) -> Option<ValueId> {
        let idx = self.member_index(id, name)?;
        // A symbol is never an encoding name, whichever one it is.
        if name == b"encoding"
            && self.node(self.resolve(id)).kind == Kind::Object
            && self.version.is_some_and(|version| !version.is_1_8())
        {
            return None;
        }
        Some(self.swap_member(idx, |arena| arena.push_symbol(bytes)))
    }

    /// Pushes `value` as a fresh fixnum and overwrites `id`'s `name` member
    /// to reference it. See [`Arena::set_member_value`].
    pub fn set_member_fixnum(&mut self, id: ValueId, name: &[u8], value: i32) -> Option<ValueId> {
        let idx = self.member_index(id, name)?;
        Some(self.swap_member(idx, |arena| arena.push_fixnum(value)))
    }

    /// Pushes `value` as a fresh bool and overwrites `id`'s `name` member to
    /// reference it. See [`Arena::set_member_value`].
    pub fn set_member_bool(&mut self, id: ValueId, name: &[u8], value: bool) -> Option<ValueId> {
        let idx = self.member_index(id, name)?;
        Some(self.swap_member(idx, |arena| arena.push_bool(value)))
    }

    /// Replaces `removed` slots of `id`'s run in `children`, from `at`, with `inserted`. `total` is the run's length in
    /// slots. A run that grows past its room moves to the end, with room up to the next power of two, so that growing
    /// several containers in turn costs linear memory.
    fn splice_children(&mut self, id: ValueId, total: usize, at: usize, removed: usize, inserted: &[ValueId]) {
        let node = self.nodes[id as usize];
        let mut start = node.a as usize;
        let new_total = total - removed + inserted.len();
        if new_total > total {
            // A rounded run has room up to the next power of two of any length it had, so shrinking keeps that true.
            let has_room = node.bits & Node::ROUNDED_RUN != 0 && new_total <= total.next_power_of_two();
            if !has_room {
                if start + total == self.children.len() {
                    self.children.resize(start + new_total, 0);
                    self.nodes[id as usize].bits &= !Node::ROUNDED_RUN;
                } else {
                    let moved = self.reserve_children(new_total.next_power_of_two()) as usize;
                    self.children.copy_within(start..start + total, moved);
                    start = moved;
                    self.nodes[id as usize].a = moved as u32;
                    self.nodes[id as usize].bits |= Node::ROUNDED_RUN;
                }
            }
        }
        let at = start + at;
        self.children
            .copy_within(at + removed..start + total, at + inserted.len());
        self.children[at..at + inserted.len()].copy_from_slice(inserted);
    }

    /// Inserts `values` into the array `id` before element `index` (its length to append). `false`, changing nothing,
    /// if `id` is not an `Array`, `index` is past its end, or a value is not a node of this arena.
    pub fn insert_array_values(&mut self, id: ValueId, index: usize, values: &[ValueId]) -> bool {
        let id = self.resolve(id);
        let Some(&node) = self.nodes.get(id as usize) else {
            return false;
        };
        let len = node.b as usize;
        if node.kind != Kind::Array || index > len || !values.iter().all(|&value| self.contains(value)) {
            return false;
        }
        self.splice_children(id, len, index, 0, values);
        self.nodes[id as usize].b = (len + values.len()) as u32;
        true
    }

    /// Removes `count` elements of the array `id` from `index`. The values stay in the arena. `false`, changing
    /// nothing, if `id` is not an `Array` or the range leaves it.
    pub fn remove_array_values(&mut self, id: ValueId, index: usize, count: usize) -> bool {
        let id = self.resolve(id);
        let Some(&node) = self.nodes.get(id as usize) else {
            return false;
        };
        let len = node.b as usize;
        if node.kind != Kind::Array || index > len || count > len - index {
            return false;
        }
        self.splice_children(id, len, index, count, &[]);
        self.nodes[id as usize].b = (len - count) as u32;
        true
    }

    /// The slots a `Hash` node uses: its pairs, and the default value if it has one.
    const fn hash_slots(node: &Node) -> usize {
        node.b as usize * 2 + node.flags.contains(Flags::HAS_DEFAULT) as usize
    }

    /// Inserts an entry into the hash `id` before entry `index` (its length to append). Equal keys are not looked for.
    /// `false`, changing nothing, if `id` is not a `Hash`, `index` is past its end, or an id is not a node of this arena.
    pub fn insert_hash_entry(&mut self, id: ValueId, index: usize, key: ValueId, value: ValueId) -> bool {
        let id = self.resolve(id);
        let Some(&node) = self.nodes.get(id as usize) else {
            return false;
        };
        if node.kind != Kind::Hash || index > node.b as usize || !self.contains(key) || !self.contains(value) {
            return false;
        }
        self.splice_children(id, Self::hash_slots(&node), index * 2, 0, &[key, value]);
        self.nodes[id as usize].b += 1;
        true
    }

    /// Removes entry `index` of the hash `id`, returning its key and value. `None` if not a `Hash` or out of bounds.
    pub fn remove_hash_entry(&mut self, id: ValueId, index: usize) -> Option<(ValueId, ValueId)> {
        let slot = self.child_slot(id, Kind::Hash, 2, index)?;
        let entry = (self.children[slot], self.children[slot + 1]);
        let id = self.resolve(id);
        let node = self.nodes[id as usize];
        self.splice_children(id, Self::hash_slots(&node), index * 2, 2, &[]);
        self.nodes[id as usize].b -= 1;
        Some(entry)
    }

    /// Removes `id`'s `Object`/`Struct` member `name`, returning its value. [`Arena::push_extra_ivar`] adds one.
    pub fn remove_member(&mut self, id: ValueId, name: &[u8]) -> Option<ValueId> {
        let idx = self.member_index(id, name)?;
        let id = self.resolve(id);
        let node = &mut self.nodes[id as usize];
        let end = (node.a + node.b) as usize;
        node.b -= 1;
        let value = self.members[idx].1;
        self.members.copy_within(idx + 1..end, idx);
        Some(value)
    }

    /// Overwrites `id`'s bytes in place, so every reference to it sees the new content. `None` unless `id` is `Kind::Bytes`.
    pub fn set_bytes_content(&mut self, id: ValueId, bytes: Vec<u8>) -> Option<u32> {
        self.replace_blob(id, Kind::Bytes, bytes)
    }

    /// Overwrites `id`'s text in place and tags it as [`Arena::push_string`] does: UTF-8, or nothing for Ruby 1.8.
    /// Use [`Arena::set_str_content`] to keep the tag. `None` unless `id` is `Kind::Str` or `Kind::Bytes`.
    pub fn set_string_text(&mut self, id: ValueId, text: alloc::string::String) -> Option<u32> {
        self.set_str_with_encoding(id, text.into_bytes(), self.text_encoding())
    }

    /// Overwrites `id`'s bytes in place, keeping its encoding tag. `None` unless `id` is `Kind::Str`.
    pub fn set_str_content(&mut self, id: ValueId, bytes: Vec<u8>) -> Option<u32> {
        self.replace_blob(id, Kind::Str, bytes)
    }

    /// Overwrites `id`'s bytes and encoding tag in place. Bytes become a string unless the tag is ASCII-8BIT, and
    /// vice versa. `None` unless `id` is a string or bytes, and `encoding_id` is in the fixed table.
    pub fn set_str_with_encoding(&mut self, id: ValueId, bytes: Vec<u8>, encoding_id: u8) -> Option<u32> {
        let id = self.resolve(id);
        if !matches!(self.nodes.get(id as usize)?.kind, Kind::Str | Kind::Bytes) {
            return None;
        }
        crate::encoding::encoding_name(encoding_id)?;
        let idx = self.push_blob(Cow::Owned(bytes));
        let previous = core::mem::replace(&mut self.nodes[id as usize].a, idx);
        self.set_encoding(id, encoding_id);
        Some(previous)
    }

    /// Re-tags a string, regexp or symbol without touching its bytes (like Ruby's `force_encoding`; never checked).
    /// `false` for other kinds, an id outside the fixed table, or a symbol the builder's Ruby cannot load in that
    /// encoding; see [`Arena::set_encoding_name`] for names.
    pub fn set_encoding(&mut self, id: ValueId, encoding_id: u8) -> bool {
        crate::encoding::encoding_name(encoding_id).is_some() && self.retag(id, encoding_id, None)
    }

    /// [`Arena::set_encoding`] for an encoding known by its name (e.g. `b"Shift_JIS"`); a name outside the fixed
    /// table is kept as it is. `false` if `encoding_name` is empty or `id` cannot carry one, as in
    /// [`Arena::set_encoding`].
    pub fn set_encoding_name(&mut self, id: ValueId, encoding_name: &[u8]) -> bool {
        if encoding_name.is_empty()
            || !self
                .nodes
                .get(self.resolve(id) as usize)
                .is_some_and(|node| matches!(node.kind, Kind::Str | Kind::Bytes | Kind::Regexp | Kind::Symbol))
        {
            return false;
        }
        let (encoding_id, custom) = self.resolve_encoding_name(encoding_name);
        self.retag(id, encoding_id, custom)
    }

    fn retag(&mut self, id: ValueId, encoding_id: u8, custom: Option<u32>) -> bool {
        let id = self.resolve(id);
        let Some(&node) = self.nodes.get(id as usize) else {
            return false;
        };
        let mut updated = node;
        match node.kind {
            Kind::Str | Kind::Bytes => {
                if encoding_id == crate::encoding::ENCODING_ASCII_8BIT {
                    updated.kind = Kind::Bytes;
                    updated.b = 0;
                } else {
                    updated.kind = Kind::Str;
                    updated.b = u32::from(encoding_id);
                }
            }
            Kind::Regexp => updated.b = (node.b & 0xFF) | (u32::from(encoding_id) << 8),
            Kind::Symbol => {
                if !self.takes_tag(self.symbol_bytes(node.a), encoding_id, custom) {
                    return false;
                }
                let bytes = Cow::Owned(self.symbol_bytes(node.a).to_vec());
                updated.a = self.intern_symbol_tagged(bytes, encoding_id, custom);
                self.wrap_for_version(updated.a);
                self.nodes[id as usize] = updated;
                return true;
            }
            _ => return false,
        }
        self.nodes[id as usize] = updated;
        if let Some(blob) = custom {
            self.custom_encodings.insert(id, blob);
        } else {
            self.custom_encodings.remove(&id);
        }
        true
    }

    fn replace_blob(&mut self, id: ValueId, kind: Kind, bytes: Vec<u8>) -> Option<u32> {
        let id = self.resolve(id);
        if self.nodes.get(id as usize)?.kind != kind {
            return None;
        }
        let idx = self.push_blob(Cow::Owned(bytes));
        Some(core::mem::replace(&mut self.nodes[id as usize].a, idx))
    }

    /// Overwrites `id`'s fixnum in place, returning the old value. `None` unless `id` is `Kind::Fixnum` and `value`
    /// is in `-2^30..2^30` (see [`Arena::push_fixnum`]).
    pub fn set_fixnum_value(&mut self, id: ValueId, value: i32) -> Option<i32> {
        let id = self.resolve(id);
        let node = self.nodes.get_mut(id as usize)?;
        (node.kind == Kind::Fixnum && FIXNUM_RANGE.contains(&value))
            .then(|| core::mem::replace(&mut node.a, value as u32) as i32)
    }

    /// Moves out the blob of `id` if its kind is in `kinds`, leaving `empty` in its place. No copy for owned arenas.
    fn take_blob(&mut self, id: ValueId, kinds: &[Kind], empty: &'static [u8]) -> Option<Vec<u8>> {
        let node = self.nodes.get(self.resolve(id) as usize)?;
        let idx = kinds.contains(&node.kind).then_some(node.a)?;
        Some(core::mem::replace(&mut self.blobs[idx as usize], Cow::Borrowed(empty)).into_owned())
    }

    /// A class or module name, taken: the node becomes `nil`, since neither can be dumped without a name. Its
    /// extensions and instance variables go with it, as `nil` cannot carry them.
    fn take_named(&mut self, id: ValueId, kind: Kind) -> Option<Vec<u8>> {
        let id = self.resolve(id);
        let path = self.take_blob(id, &[kind], &[])?;
        self.nodes[id as usize] = Node::new(Kind::Nil);
        self.extensions.retain(|e| e.0 != id);
        self.extra_ivars.retain(|e| e.0 != id);
        Some(path)
    }

    /// Takes ownership of `id`'s own byte payload, leaving an empty blob in
    /// its place. `None` unless `id` is `Kind::Str` or `Kind::Bytes`.
    pub fn take_bytes_content(&mut self, id: ValueId) -> Option<Vec<u8>> {
        self.take_blob(id, &[Kind::Str, Kind::Bytes], &[])
    }

    /// Takes ownership of `id`'s bignum magnitude (little-endian, sign in
    /// [`Flags::NEGATIVE`]). See [`Arena::take_bytes_content`]. `None` unless `id` is `Kind::Bignum`.
    pub fn take_bignum_magnitude(&mut self, id: ValueId) -> Option<Vec<u8>> {
        let magnitude = self.take_blob(id, &[Kind::Bignum], &[])?;
        // The node now holds zero, which is never negative. Left set, dump writes `l-` with no words, and that
        // loads as `l+`, so the dump would change on reload.
        let idx = self.resolve(id) as usize;
        self.nodes[idx].flags = self.nodes[idx].flags.without(Flags::NEGATIVE);
        Some(magnitude)
    }

    /// Takes ownership of `id`'s regexp source. See [`Arena::take_bytes_content`]. `None` unless `id`
    /// is `Kind::Regexp`.
    ///
    /// Afterwards the source is empty, so the regexp is `//`.
    pub fn take_regexp_source(&mut self, id: ValueId) -> Option<Vec<u8>> {
        self.take_blob(id, &[Kind::Regexp], &[])
    }

    /// Takes ownership of `id`'s class path. See [`Arena::take_bytes_content`]. `None` unless `id` is
    /// `Kind::Class`.
    ///
    /// Afterwards the value is `nil`, with no extensions or instance variables.
    pub fn take_class_path(&mut self, id: ValueId) -> Option<Vec<u8>> {
        self.take_named(id, Kind::Class)
    }

    /// Takes ownership of `id`'s module path. See [`Arena::take_bytes_content`]. `None` unless `id` is
    /// `Kind::Module`.
    ///
    /// Afterwards the value is `nil`, with no extensions or instance variables.
    pub fn take_module_path(&mut self, id: ValueId) -> Option<Vec<u8>> {
        self.take_named(id, Kind::Module)
    }
}
