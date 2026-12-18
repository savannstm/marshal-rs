//! Writes an [`Arena`] back to a Marshal byte stream.
//!
//! Traversal uses an explicit work stack: a hostile input can nest as deep as its length, so recursion would overflow.
//!
//! ```
//! use marshal_rs::{dump, load};
//!
//! let bytes = b"\x04\x08[\x07i\x06T";
//! assert_eq!(dump(&load(bytes)?), bytes);
//! # Ok::<(), marshal_rs::ReadError>(())
//! ```

use crate::{
    arena::{Arena, Flags, Kind, Node, SymId, ValueId},
    writer::Writer,
};
use alloc::{collections::BTreeMap, vec::Vec};

/// Serializes `arena` back to Marshal bytes. Infallible: the builder rejects ids that are not nodes of the arena.
#[must_use]
pub fn dump(arena: &Arena<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    dump_into(arena, &mut out);
    out
}

/// Appends the Marshal 4.8 bytes for `arena` directly into `out`.
pub fn dump_into(arena: &Arena<'_>, out: &mut Vec<u8>) {
    out.reserve(arena.nodes.len() * 8 + 64);
    let mut name_nodes = BTreeMap::new();
    for &id in &arena.name_nodes {
        name_nodes.entry(arena.blob(arena.node(id).a)).or_insert(id);
    }
    let mut dumper = Dumper {
        writer: Writer::new(out),
        arena,
        sym_link: alloc::vec![u32::MAX; arena.symbols.len()],
        symbol_links: BTreeMap::new(),
        obj_link: alloc::vec![u32::MAX; arena.nodes.len()],
        next_sym: 0,
        next_obj: 0,
        fixed_syms: [b"E".as_slice(), b"encoding", b"Hash"].map(|name| arena.bare_symbol(name)),
        fixed_symbol_links: [u32::MAX; 3],
        encoding_names: BTreeMap::new(),
        name_nodes,
        work: Vec::new(),
        float_text: Vec::new(),
    };
    let _: Result<(), core::convert::Infallible> = dumper.writer.write_header();
    dumper.write_value(arena.root());
}

/// A symbol as written: its bytes, encoding, custom encoding name and whether it has a `TYPE_IVAR` wrapper.
type SymbolKey<'r> = (&'r [u8], u8, Option<&'r [u8]>, bool);

struct Dumper<'o, 'r, 'a> {
    writer: Writer<&'o mut Vec<u8>>,
    arena: &'r Arena<'a>,
    sym_link: Vec<u32>,
    /// Table index of each symbol as written: two arena symbols that write the same bytes are one symbol, so the
    /// repeat is a link.
    symbol_links: BTreeMap<SymbolKey<'r>, u32>,
    obj_link: Vec<u32>,
    next_sym: u32,
    next_obj: u32,
    /// Arena `SymId` of bare `E`, `encoding` and `Hash` if the arena also uses them as symbols.
    fixed_syms: [Option<SymId>; 3],
    /// Table index of those symbols once written when absent from `fixed_syms`.
    fixed_symbol_links: [u32; 3],
    /// The encoding names written so far and the object index of their string, so a repeat is a link.
    encoding_names: BTreeMap<&'r [u8], u32>,
    /// The first of the arena's `name_nodes` for each name.
    name_nodes: BTreeMap<&'r [u8], ValueId>,
    work: Vec<Work>,
    /// Scratch for the text of the float being written.
    float_text: Vec<u8>,
}

/// One pending write. Items are popped in the order the wire format wants them, so a container
/// pushes its parts in reverse.
enum Work {
    Value(ValueId),
    /// An object/struct member name, which precedes that member's value.
    MemberName(SymId),
    /// The ivar pair that follows a string's or regexp's whole body.
    TrailingIvars {
        encoding_id: Option<u8>,
        target: ValueId,
    },
    /// Gives a `_dump` value its place in the object numbering, once its instance variables are written.
    Number(ValueId),
}

impl<'r> Dumper<'_, 'r, '_> {
    /// The `obj_link` of a value being written that has no number yet.
    const UNFINISHED: u32 = u32::MAX - 1;

    fn write_value(&mut self, root: ValueId) {
        self.work.push(Work::Value(root));
        while let Some(item) = self.work.pop() {
            match item {
                Work::Value(id) => self.write_node(id),
                Work::MemberName(sym) => self.write_symbol_ref(sym),
                Work::TrailingIvars { encoding_id, target } => {
                    self.write_trailing_ivars(encoding_id, target);
                }
                Work::Number(id) => self.number(id),
            }
        }
    }

    /// Gives `id` the next object number.
    fn number(&mut self, id: ValueId) {
        self.obj_link[id as usize] = self.next_obj;
        self.next_obj += 1;
    }

    fn write_symbol_ref(&mut self, sym: SymId) {
        let existing = self.sym_link[sym as usize];
        if existing != u32::MAX {
            let _ = self.writer.write_symbol_link(existing);
            return;
        }
        let arena = self.arena;
        let bytes = arena.symbol_bytes(sym);
        // A symbol's encoding is written as a `TYPE_IVAR` wrapper, or bare when it has none. Ruby 1.8 has no
        // wrapper, and refuses one on a name, so a 1.8 arena writes every symbol bare.
        let encoding = arena.symbol_encoding(sym);
        let legacy = arena.version().is_some_and(crate::wire::RubyVersion::is_1_8);
        let tagged = !legacy && encoding != crate::encoding::ENCODING_ASCII_8BIT;
        let wrapped = !legacy && (tagged || arena.symbol_wrapped(sym));
        // Only a tagged symbol writes its encoding, so a bare one is keyed without it.
        let key = if tagged {
            (bytes, encoding, arena.symbol_custom_encoding(sym), wrapped)
        } else {
            (bytes, crate::encoding::ENCODING_ASCII_8BIT, None, wrapped)
        };
        if let Some(&idx) = self.symbol_links.get(&key) {
            self.sym_link[sym as usize] = idx;
            let _ = self.writer.write_symbol_link(idx);
            return;
        }
        let idx = self.next_sym;
        self.next_sym += 1;
        self.sym_link[sym as usize] = idx;
        self.symbol_links.insert(key, idx);
        if wrapped {
            let _ = self.writer.write_ivar_wrap_tag();
        }
        let _ = self.writer.write_symbol_new(bytes);
        if wrapped {
            let _ = self.writer.write_len(u32::from(tagged));
        }
        if tagged {
            self.write_encoding_ivar(encoding, arena.symbol_custom_encoding(sym));
        }
    }

    // One exhaustive match is clearer than splitting it. The `as _` casts on `node.a`/`node.b` reinterpret
    // packed payload bits (fixnum bits, encoding and option bytes); they do not narrow ranges.
    #[allow(clippy::too_many_lines)]
    fn write_node(&mut self, id: ValueId) {
        let node = *self.arena.node(id);

        // A wrapper node is `Kind::Nil` with a flag; its real content is its body node.
        let wrapped = node.flags.intersects(Flags::WRAPPER);
        if !wrapped
            && matches!(
                node.kind,
                Kind::Nil | Kind::True | Kind::False | Kind::Fixnum | Kind::Symbol
            )
        {
            // Only `load_as` reads an extended `nil`, `true` or `false`.
            for module in self.arena.extensions_of(id) {
                let _ = self.writer.write_extended_tag();
                self.write_symbol_ref(module);
            }
            self.write_scalar(node.kind, node.a);
            return;
        }

        let slot = &mut self.obj_link[id as usize];
        if *slot == Self::UNFINISHED {
            // A `_dump` value inside its own instance variables: Ruby has no stream for that either (it numbers the
            // value only after them, so there is nothing to link to yet).
            let _ = self.writer.write_nil();
            return;
        }
        if *slot != u32::MAX {
            let _ = self.writer.write_object_link(*slot);
            return;
        }
        // Ruby numbers a value before its contents, except `_dump` values (after class name and ivars)
        // and `marshal_dump`/`_dump_data` wrappers (after class name).
        if wrapped || node.flags.contains(Flags::USER_DEFINED) {
            *slot = Self::UNFINISHED;
        }

        // `TYPE_IVAR` is the outermost wrapper, so its tag and trailing pairs are handled here. An
        // `ASCII-8BIT` string needs no ivar (Ruby only writes one for a non-default encoding).
        let encoding_id = match node.kind {
            Kind::Str => Some(node.b as u8),
            Kind::Regexp => Some((node.b >> 8) as u8),
            _ => None,
        }
        .filter(|&id| id != crate::encoding::ENCODING_ASCII_8BIT);
        let needs_ivar_wrap =
            encoding_id.is_some() || node.bits & Node::EMPTY_IVARS != 0 || !self.arena.extra_ivars_of(id).is_empty();
        if needs_ivar_wrap {
            let _ = self.writer.write_ivar_wrap_tag();
        }

        for module in self.arena.extensions_of(id) {
            let _ = self.writer.write_extended_tag();
            self.write_symbol_ref(module);
        }

        if wrapped {
            let tag = if node.flags.contains(Flags::DATA) {
                crate::wire::Tag::Data
            } else {
                crate::wire::Tag::UserMarshal
            };
            self.write_class_name_tag(tag, node.class);
            self.number(id);
            if needs_ivar_wrap {
                self.work.push(Work::TrailingIvars {
                    encoding_id,
                    target: id,
                });
            }
            // SAFETY of the unwrap: every node carrying a wrapper flag was created together with its
            // `wrappers` entry, by `push_wrapper` or by the loader's `DecorateWrap`.
            let body = self.arena.body_of(id).expect("a wrapper node has a body");
            self.work.push(Work::Value(body));
            return;
        }

        if node.flags.contains(Flags::USER_CLASS) {
            let _ = self.writer.write_uclass_tag();
            self.write_symbol_ref(node.class);
            if node.bits & Node::IDENTITY_SUBCLASS != 0 {
                let _ = self.writer.write_uclass_tag();
                self.write_fixed_symbol(2, b"Hash");
            }
        } else if node.flags.contains(Flags::USER_DEFINED) {
            self.write_class_name_tag(crate::wire::Tag::UserDef, node.class);
            let _ = self.writer.write_chunk(self.arena.blob(node.a));
            if needs_ivar_wrap {
                self.work.push(Work::Number(id));
                self.work.push(Work::TrailingIvars {
                    encoding_id,
                    target: id,
                });
            } else {
                self.number(id);
            }
            return;
        }

        // Everything else is numbered after the markers above (the names of an `extend`ed module and of a subclass
        // are written before it, and an encoding name there is an object too) and before its own class name.
        self.number(id);

        // Pushed before the children so it's popped after them: it trails the value's whole body.
        if needs_ivar_wrap {
            self.work.push(Work::TrailingIvars {
                encoding_id,
                target: id,
            });
        }

        match node.kind {
            Kind::Nil | Kind::True | Kind::False | Kind::Fixnum | Kind::Symbol => unreachable!("written above"),

            Kind::Bignum => {
                let magnitude = self.arena.blob(node.a);
                let _ = self
                    .writer
                    .write_bignum(node.flags.contains(Flags::NEGATIVE), magnitude);
            }

            Kind::Float => {
                // One buffer for every float, so that each costs no allocation.
                let mut text = core::mem::take(&mut self.float_text);
                text.clear();
                if let Some(tail) = self.arena.float_dump_into(id, &mut text) {
                    text.push(0);
                    text.extend_from_slice(&tail);
                }
                let _ = self.writer.write_float(&text);
                self.float_text = text;
            }

            // Same wire shape as `Bytes`; only the outer ivar wrap and trailing pair differ.
            Kind::Bytes | Kind::Str => {
                let _ = self.writer.write_string_bytes(self.arena.blob(node.a));
            }

            Kind::Regexp => {
                let _ = self.writer.write_regexp(self.arena.blob(node.a), node.b as u8);
            }

            Kind::Array => {
                let _ = self.writer.write_array_header(node.b);
                for i in (0..node.b).rev() {
                    let child = self.arena.children[(node.a + i) as usize];
                    self.work.push(Work::Value(child));
                }
            }

            Kind::Hash => {
                let _ = self
                    .writer
                    .write_hash_header(node.b, node.flags.contains(Flags::HAS_DEFAULT));
                if node.flags.contains(Flags::HAS_DEFAULT) {
                    let default = self.arena.children[(node.a + node.b * 2) as usize];
                    self.work.push(Work::Value(default));
                }
                for i in (0..node.b).rev() {
                    let key = self.arena.children[(node.a + i * 2) as usize];
                    let value = self.arena.children[(node.a + i * 2 + 1) as usize];
                    self.work.push(Work::Value(value));
                    self.work.push(Work::Value(key));
                }
            }

            Kind::Struct => {
                let _ = self.writer.write_tag(crate::wire::Tag::Struct);
                self.write_symbol_ref(node.class);
                let _ = self.writer.write_len(node.b);
                self.push_members(node.a, node.b);
            }

            Kind::Object => {
                let _ = self.writer.write_tag(crate::wire::Tag::Object);
                self.write_symbol_ref(node.class);
                let _ = self.writer.write_len(node.b);
                self.push_members(node.a, node.b);
            }

            Kind::Class => {
                let _ = self.writer.write_class_name(self.arena.blob(node.a));
            }

            Kind::Module => {
                let old = node.flags.contains(Flags::OLD_MODULE);
                let _ = self.writer.write_module_name(self.arena.blob(node.a), old);
            }
        }
    }

    fn write_scalar(&mut self, kind: Kind, payload: u32) {
        match kind {
            Kind::Nil => drop(self.writer.write_nil()),
            Kind::True => drop(self.writer.write_bool(true)),
            Kind::False => drop(self.writer.write_bool(false)),
            Kind::Fixnum => drop(self.writer.write_fixnum(payload as i32)),
            Kind::Symbol => self.write_symbol_ref(payload),
            _ => unreachable!("not a scalar kind"),
        }
    }

    /// Queues `len` members starting at `start`, each as its name and then its value.
    fn push_members(&mut self, start: u32, len: u32) {
        for i in (0..len).rev() {
            let (name, value) = self.arena.members[(start + i) as usize];
            self.work.push(Work::Value(value));
            self.work.push(Work::MemberName(name));
        }
    }

    fn write_class_name_tag(&mut self, tag: crate::wire::Tag, class: SymId) {
        let _ = self.writer.write_tag(tag);
        self.write_symbol_ref(class);
    }

    /// Writes the ivar count and pairs that follow an outer `TYPE_IVAR` wrap: the encoding pair, if
    /// any, then the value's other instance variables (their names and values are queued).
    fn write_trailing_ivars(&mut self, encoding_id: Option<u8>, target: ValueId) {
        let extras = self.arena.extra_ivars_of(target);
        let _ = self
            .writer
            .write_len(usize::from(encoding_id.is_some()) as u32 + extras.len() as u32);
        if let Some(encoding_id) = encoding_id {
            let arena = self.arena;
            self.write_encoding_ivar(encoding_id, arena.custom_encoding_of(target));
        }
        for &(_, name, value) in extras.iter().rev() {
            self.work.push(Work::Value(value));
            self.work.push(Work::MemberName(name));
        }
    }

    /// The encoding pair of a string, regexp or symbol: `:E => true/false` for UTF-8/US-ASCII, otherwise
    /// `:encoding => "<name>"`. The name is written once per stream and linked afterwards.
    fn write_encoding_ivar(&mut self, encoding_id: u8, custom: Option<&'r [u8]>) {
        match encoding_id {
            crate::encoding::ENCODING_UTF_8 => {
                self.write_fixed_symbol(0, b"E");
                let _ = self.writer.write_bool(true);
            }
            crate::encoding::ENCODING_US_ASCII => {
                self.write_fixed_symbol(0, b"E");
                let _ = self.writer.write_bool(false);
            }
            id => {
                self.write_fixed_symbol(1, b"encoding");
                let name = if id == crate::encoding::ENCODING_CUSTOM {
                    custom.unwrap_or(b"")
                } else {
                    crate::encoding::encoding_name(id).unwrap_or(b"")
                };
                if let Some(&index) = self.encoding_names.get(name) {
                    let _ = self.writer.write_object_link(index);
                } else {
                    self.encoding_names.insert(name, self.next_obj);
                    // A stream that links to this name string as an object (nothing Ruby writes does) gets the link back.
                    if let Some(&node) = self
                        .name_nodes
                        .get(name)
                        .filter(|&&node| self.obj_link[node as usize] == u32::MAX)
                    {
                        self.obj_link[node as usize] = self.next_obj;
                    }
                    self.next_obj += 1;
                    let _ = self.writer.write_string_bytes(name);
                }
            }
        }
    }

    /// Writes a fixed ASCII symbol (`E`, `encoding`), sharing the arena's own `SymId` when present so both uses
    /// deduplicate to one symbol-table slot, or falling back to a small local cache otherwise.
    fn write_fixed_symbol(&mut self, slot: usize, name: &'static [u8]) {
        if let Some(sym) = self.fixed_syms[slot] {
            self.write_symbol_ref(sym);
            return;
        }
        if self.fixed_symbol_links[slot] == u32::MAX {
            // An arena symbol that writes bare as this name, as every symbol of a 1.8 arena does, is the same one.
            let key = (name, crate::encoding::ENCODING_ASCII_8BIT, None, false);
            if let Some(&idx) = self.symbol_links.get(&key) {
                self.fixed_symbol_links[slot] = idx;
            } else {
                self.fixed_symbol_links[slot] = self.next_sym;
                self.symbol_links.insert(key, self.next_sym);
                self.next_sym += 1;
                let _ = self.writer.write_symbol_new(name);
                return;
            }
        }
        let _ = self.writer.write_symbol_link(self.fixed_symbol_links[slot]);
    }
}
