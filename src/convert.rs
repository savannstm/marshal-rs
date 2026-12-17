//! Rewrites an [`Arena`] to what another Ruby writes: [`Arena::convert_to`].
//!
//! ```
//! use marshal_rs::{RubyVersion, dump, load_as};
//!
//! // A Ruby 1.8.7 string has no encoding. Name it when going to a later Ruby.
//! let mut arena = load_as(b"\x04\x08\"\x07\xc3\xa9", RubyVersion::V1_8_7)?;
//! arena.convert_to(RubyVersion::V4_0, Some(b"UTF-8"))?;
//! assert_eq!(dump(&arena), b"\x04\x08I\"\x07\xc3\xa9\x06:\x06ET");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use crate::{
    arena::{Arena, Flags, Kind, Node, SymId, ValueId},
    encoding::{ENCODING_ASCII_8BIT, ENCODING_CUSTOM, ENCODING_US_ASCII, ENCODING_UTF_8, encoding_name},
    wire::{REGEXP_EXTENDED, REGEXP_IGNORE_CASE, REGEXP_MULTILINE, RubyVersion},
};
use alloc::{borrow::Cow, collections::BTreeSet, vec::Vec};
use core::fmt;

/// Why [`Arena::convert_to`] could not convert an arena.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConvertError {
    /// The value the target Ruby cannot load, or the one that uses the symbol it cannot load.
    pub value: ValueId,
    pub reason: &'static str,
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "value {} cannot be converted: {}", self.value, self.reason)
    }
}

impl core::error::Error for ConvertError {}

/// The option bits every Ruby reads the same way.
const REGEXP_COMMON: u8 = REGEXP_IGNORE_CASE | REGEXP_EXTENDED | REGEXP_MULTILINE;
/// Ruby 1.8's regexp character codes (`/n`, `/e`, `/s`, `/u`), and the bits that hold them.
const KCODE_MASK: u8 = 0x70;
const KCODE_NONE: u8 = 0x10;
const KCODE_EUC: u8 = 0x20;
const KCODE_SJIS: u8 = 0x30;
const KCODE_UTF8: u8 = 0x40;
/// Ruby 1.9's bits: the regexp keeps its encoding, or was made with `/n`.
const FIXED_ENCODING: u8 = 0x10;
const NO_ENCODING: u8 = 0x20;

/// Whether a regexp source names a byte above ASCII with a `\xHH` or octal escape.
fn has_high_escape(source: &[u8]) -> bool {
    let mut rest = source;
    while let Some(at) = rest.iter().position(|&byte| byte == b'\\') {
        match &rest[at + 1..] {
            [b'x', high, ..] if matches!(high.to_ascii_lowercase(), b'8'..=b'9' | b'a'..=b'f') => return true,
            [b'2' | b'3', b'0'..=b'7', b'0'..=b'7', ..] => return true,
            // The escaped byte is not the start of another escape.
            [_, after @ ..] => rest = after,
            [] => break,
        }
    }
    false
}

/// An encoding id, and its name when the id is [`ENCODING_CUSTOM`].
type Tag<'b> = (u8, Option<&'b [u8]>);

/// What the dump of an arena writes.
struct Written {
    values: Vec<ValueId>,
    /// Each symbol once, with the first value that uses it.
    symbols: Vec<(SymId, ValueId)>,
}

impl Arena<'_> {
    /// Rewrites everything [`crate::dump::dump`] writes into what Ruby `target` writes, and makes `target` the
    /// arena's [`Arena::version`]. The data is read by the conventions of the current version, or Ruby 4.0's when
    /// there is none: load Ruby 1.8 data with [`crate::load::load_as`] before converting it.
    ///
    /// `untagged` names the encoding to give strings, regexps and non-ASCII names that have none when `target` is
    /// 1.9 or later, as Ruby 1.8 data does; `None` leaves them binary. It is also applied to data that was binary on
    /// purpose, and never to `_dump` bytes. No text is transcoded, and only symbols are checked against their encoding.
    ///
    /// Changed are float text, encoding tags (Ruby 1.8 has none), regexp option bits, class and module tags, and the
    /// markers `target` never writes. What depends on a class is not: the order of instance variables and hash keys,
    /// and the contents of `Time`, `Range`, `Set`, exceptions, `Rational`, `Date` and the like.
    ///
    /// # Errors
    ///
    /// Returns [`ConvertError`], with the arena unchanged, if it holds something `target` cannot load: for Ruby 2.7
    /// and later, instance variables or an `extend` on a number, or instance variables other than the encoding on a
    /// class, module or `marshal_dump` value; for Ruby 1.8, an empty symbol or one with a NUL; for 1.9 and later, an
    /// encoding name with a NUL, or a symbol whose bytes are not valid in the encoding it would get.
    pub fn convert_to(&mut self, target: RubyVersion, untagged: Option<&[u8]>) -> Result<(), ConvertError> {
        let source = self.version.unwrap_or_default();
        let written = self.written();
        self.check(&written, target)?;

        let untagged: Option<Tag<'_>> = untagged
            .filter(|_| !target.is_1_8())
            .map(|name| crate::encoding::encoding_id(name).map_or((ENCODING_CUSTOM, Some(name)), |id| (id, None)))
            .filter(|&(id, _)| id != ENCODING_ASCII_8BIT);
        self.check_encodings(&written, target, untagged)?;

        self.convert_symbols(&written, target, untagged);
        self.drop_unwritten(&written, target);
        // Strings that name an encoding stay as they are.
        let mut names: BTreeSet<ValueId> = self.name_nodes.iter().copied().collect();
        for &id in &written.values {
            let ivars = self.extra_ivars_of(id).iter();
            names.extend(
                ivars
                    .filter(|ivar| matches!(self.symbol_bytes(ivar.1), b"E" | b"encoding"))
                    .map(|ivar| ivar.2)
                    // Only a string names an encoding. A damaged stream can point the ivar at any value, even its
                    // owner, which still has to be converted.
                    .filter(|&value| matches!(self.node(value).kind, Kind::Bytes | Kind::Str)),
            );
        }
        // Appended and sorted once: inserting each into the sorted list would shift the tail per tag.
        let mut tags = Vec::new();
        for &id in &written.values {
            if !names.contains(&id) {
                self.convert_value(id, source, target, untagged, &mut tags);
            }
        }
        if !tags.is_empty() {
            self.extra_ivars.append(&mut tags);
            self.extra_ivars.sort_by_key(|&(owner, ..)| owner);
        }
        self.version = Some(target);
        Ok(())
    }

    fn written(&self) -> Written {
        let mut seen = alloc::vec![false; self.nodes.len()];
        let mut used = alloc::vec![false; self.symbols.len()];
        let mut written = Written {
            values: Vec::new(),
            symbols: Vec::new(),
        };
        let mut stack = alloc::vec![self.root];
        while let Some(id) = stack.pop() {
            if core::mem::replace(&mut seen[id as usize], true) {
                continue;
            }
            written.values.push(id);
            let node = *self.node(id);
            let mut symbol = |sym: SymId| {
                if !core::mem::replace(&mut used[sym as usize], true) {
                    written.symbols.push((sym, id));
                }
            };
            if let Some(class) = self.class_of(id) {
                symbol(class);
            }
            self.extensions_of(id).for_each(&mut symbol);
            for &(_, name, value) in self.extra_ivars_of(id) {
                symbol(name);
                stack.push(value);
            }
            if let Some(body) = self.body_of(id) {
                stack.push(body);
            }
            let (start, len) = (node.a as usize, node.b as usize);
            match node.kind {
                Kind::Symbol => symbol(node.a),
                Kind::Array => stack.extend_from_slice(&self.children[start..start + len]),
                Kind::Hash => {
                    let len = len * 2 + usize::from(node.flags.contains(Flags::HAS_DEFAULT));
                    stack.extend_from_slice(&self.children[start..start + len]);
                }
                Kind::Struct | Kind::Object => {
                    for &(name, value) in &self.members[start..start + len] {
                        symbol(name);
                        stack.push(value);
                    }
                }
                _ => {}
            }
        }
        written
    }

    /// Whether Ruby `target` can take the encodings in `written` once converted, `untagged` given: 1.9 and later look a
    /// name up as a C string, which has no NUL, and refuse a symbol whose bytes are not characters of its encoding.
    fn check_encodings(
        &self,
        written: &Written,
        target: RubyVersion,
        untagged: Option<Tag<'_>>,
    ) -> Result<(), ConvertError> {
        const NUL: &str = "Ruby 1.9 and later refuse an encoding name with a NUL byte";
        if target.is_1_8() {
            return Ok(());
        }
        if untagged
            .and_then(|(_, name)| name)
            .is_some_and(|name| name.contains(&0))
        {
            return Err(ConvertError {
                value: self.root,
                reason: NUL,
            });
        }
        for &(sym, value) in &written.symbols {
            let bytes = self.symbol_bytes(sym);
            let tag = self.sym_encodings[sym as usize];
            // The tag `convert_symbols` gives it.
            let (id, custom) = match untagged {
                Some(untagged) if tag == ENCODING_ASCII_8BIT && !bytes.is_ascii() => untagged,
                _ => (tag, self.symbol_custom_encoding(sym)),
            };
            if id == ENCODING_ASCII_8BIT {
                continue;
            }
            let Some(name) = custom.or_else(|| encoding_name(id)) else {
                continue;
            };
            if name.contains(&0) {
                return Err(ConvertError { value, reason: NUL });
            }
            if !crate::encoding::takes_symbol(target, bytes, name) {
                return Err(ConvertError {
                    value,
                    reason: "Ruby 1.9 and later refuse a symbol whose bytes are not valid in its encoding",
                });
            }
        }
        for &value in &written.values {
            if self.custom_encoding_of(value).is_some_and(|name| name.contains(&0)) {
                return Err(ConvertError { value, reason: NUL });
            }
            if let Some(reason) = self.kept_encoding_refusal(value, target) {
                return Err(ConvertError { value, reason });
            }
        }
        Ok(())
    }

    /// Why Ruby `target`, 1.9 or later, cannot load an `encoding` instance variable that converting `id` keeps: an
    /// object's, any of a `marshal_dump` value's for 1.9, or the tag of a class reference for 3.3 and later.
    fn kept_encoding_refusal(&self, id: ValueId, target: RubyVersion) -> Option<&'static str> {
        let node = self.node(id);
        let refusal = |name: SymId, value: ValueId| {
            (self.symbol_bytes(name) == b"encoding")
                .then(|| self.encoding_name_refusal(value))
                .flatten()
        };
        let mut ivars = self.extra_ivars_of(id).iter();
        if node.flags.intersects(Flags::WRAPPER) {
            return ivars
                .filter(|_| target.is_1_9())
                .find_map(|ivar| refusal(ivar.1, ivar.2));
        }
        match node.kind {
            Kind::Object => {
                let (start, len) = (node.a as usize, node.b as usize);
                self.members[start..start + len]
                    .iter()
                    .find_map(|&(name, value)| refusal(name, value))
            }
            // `convert_path` keeps the first tag only.
            Kind::Class | Kind::Module if target >= RubyVersion::V3_3 && !node.flags.contains(Flags::OLD_MODULE) => {
                ivars
                    .find(|ivar| matches!(self.symbol_bytes(ivar.1), b"E" | b"encoding"))
                    .and_then(|ivar| self.ivar_refusal(target, id, self.symbol_bytes(ivar.1), ivar.2))
            }
            _ => None,
        }
    }

    /// Whether Ruby `target` can load everything in `written`, once converted.
    fn check(&self, written: &Written, target: RubyVersion) -> Result<(), ConvertError> {
        if target.is_1_8() {
            for &(sym, value) in &written.symbols {
                let bytes = self.symbol_bytes(sym);
                if bytes.is_empty() || bytes.contains(&0) {
                    return Err(ConvertError {
                        value,
                        reason: "Ruby 1.8 has no empty symbol and none with a NUL",
                    });
                }
            }
        }
        if target < RubyVersion::V2_7 {
            return Ok(());
        }
        for &value in &written.values {
            let node = self.node(value);
            let wrapper = node.flags.intersects(Flags::WRAPPER);
            let number = !wrapper && matches!(node.kind, Kind::Float | Kind::Bignum);
            if number && (self.extensions_of(value).next().is_some() || !self.extra_ivars_of(value).is_empty()) {
                return Err(ConvertError {
                    value,
                    reason: "Ruby 2.7 and later load no instance variable or extend on a number",
                });
            }
            let named = matches!(node.kind, Kind::Class | Kind::Module) || node.flags.contains(Flags::USER_MARSHAL);
            let other_ivar = self
                .extra_ivars_of(value)
                .iter()
                .any(|ivar| !matches!(self.symbol_bytes(ivar.1), b"E" | b"encoding"));
            if named && other_ivar {
                return Err(ConvertError {
                    value,
                    reason: "Ruby 2.7 and later write no instance variable on a class, module or marshal_dump value",
                });
            }
            if node.kind == Kind::Object && !wrapper {
                let (start, len) = (node.a as usize, node.b as usize);
                for &(name, member) in &self.members[start..start + len] {
                    if let Some(reason) = self.ivar_refusal(target, value, self.symbol_bytes(name), member) {
                        return Err(ConvertError { value, reason });
                    }
                }
            }
        }
        Ok(())
    }

    fn convert_symbols(&mut self, written: &Written, target: RubyVersion, untagged: Option<Tag<'_>>) {
        let mut in_written = alloc::vec![false; self.symbols.len()];
        let mut wrapped_now = Vec::new();
        for &(sym, _) in &written.symbols {
            let at = sym as usize;
            in_written[at] = true;
            if target.is_1_8() {
                self.sym_encodings[at] = ENCODING_ASCII_8BIT;
            } else if let Some((id, custom)) = untagged {
                if self.sym_encodings[at] == ENCODING_ASCII_8BIT && !self.symbols[at].is_ascii() {
                    self.sym_encodings[at] = id;
                    if let Some(name) = custom {
                        let blob = self.intern_encoding_name(Cow::Owned(name.to_vec()));
                        self.sym_custom.insert(sym, blob);
                    }
                }
            }
            let tag = self.sym_encodings[at];
            if tag != ENCODING_CUSTOM {
                self.sym_custom.remove(&sym);
            }
            if target.is_1_9() && tag == ENCODING_ASCII_8BIT && !self.symbols[at].is_ascii() {
                wrapped_now.push(sym);
            }
        }
        // Rebuilt once: inserting each symbol into the sorted list would shift the tail per symbol.
        self.sym_wrapped.retain(|&sym| !in_written[sym as usize]);
        self.sym_wrapped.extend(wrapped_now);
        self.sym_wrapped.sort_unstable();
        // shortcut: two symbols the new tags make equal stay two entries, which Ruby loads as one symbol.
        self.forget_symbol_index();
    }

    /// Removes the `extend`s and instance variables Ruby `target` does not write: encodings and the `ruby2_keywords`
    /// flag where it has none.
    fn drop_unwritten(&mut self, written: &Written, target: RubyVersion) {
        let mut seen = alloc::vec![false; self.nodes.len()];
        for &id in &written.values {
            seen[id as usize] = true;
        }
        // Only 1.8.1 writes the modules of a `marshal_dump` or `_dump` value.
        if target != RubyVersion::V1_8_1 {
            let nodes = &self.nodes;
            self.extensions.retain(|&(owner, _)| {
                !seen[owner as usize]
                    || !nodes[owner as usize]
                        .flags
                        .intersects(Flags::USER_MARSHAL.with(Flags::USER_DEFINED))
            });
        }
        let (nodes, symbols) = (&self.nodes, &self.symbols);
        // The one class or module whose tag has been kept; the list is sorted by owner.
        let mut tagged = None;
        self.extra_ivars.retain(|&(owner, name, _)| {
            if !seen[owner as usize] {
                return true;
            }
            let node = &nodes[owner as usize];
            let wrapper = node.flags.intersects(Flags::WRAPPER);
            match &*symbols[name as usize] {
                b"K" => target >= RubyVersion::V2_7 && (node.kind == Kind::Hash || wrapper),
                b"E" | b"encoding" if target.is_1_8() => false,
                // 3.3 and later load one tag on a class or module, and none on a legacy module; 1.8 to 1.9.3 load a
                // tag they do not write, and 2.7 refuses it. Nested wrappers in a damaged stream can give more.
                b"E" | b"encoding" if matches!(node.kind, Kind::Class | Kind::Module) => {
                    target >= RubyVersion::V3_3
                        && !node.flags.contains(Flags::OLD_MODULE)
                        && tagged.replace(owner) != Some(owner)
                }
                // A string or regexp is tagged by its encoding, so such an ivar there is a stray one; of the rest
                // only 1.9 writes one, on a `marshal_dump` string.
                b"E" | b"encoding" => wrapper && target.is_1_9(),
                _ => true,
            }
        });
    }

    fn convert_value(
        &mut self,
        id: ValueId,
        source: RubyVersion,
        target: RubyVersion,
        untagged: Option<Tag<'_>>,
        tags: &mut Vec<(ValueId, SymId, ValueId)>,
    ) {
        let node = *self.node(id);
        // Their entries in `extensions` went in `drop_unwritten`.
        if target != RubyVersion::V1_8_1 && node.flags.intersects(Flags::USER_MARSHAL.with(Flags::USER_DEFINED)) {
            self.nodes[id as usize].flags = self.nodes[id as usize].flags.without(Flags::EXTENDED);
        }
        if node.flags.intersects(Flags::WRAPPER) {
            if !target.is_1_8() {
                self.nodes[id as usize].bits &= !Node::EMPTY_IVARS;
            }
            return;
        }
        match node.kind {
            Kind::Float => {
                // Ruby 1.9.2 and earlier write a mantissa tail; later ones do not.
                let tail = if target <= RubyVersion::V1_9_2 {
                    crate::float::tail(node.float_value())
                } else {
                    None
                };
                self.set_float_tail(id, tail);
            }
            Kind::Str if target.is_1_8() => {
                self.set_encoding(id, ENCODING_ASCII_8BIT);
            }
            Kind::Bytes if !node.flags.contains(Flags::USER_DEFINED) => {
                if let Some((encoding, custom)) = untagged {
                    self.retag_as(id, encoding, custom);
                }
            }
            Kind::Regexp => self.convert_regexp(id, source, target, untagged),
            Kind::Class | Kind::Module => self.convert_path(id, target, untagged, tags),
            Kind::Hash if target < RubyVersion::V3_3 => {
                if node.bits & Node::IDENTITY_SUBCLASS != 0 {
                    self.nodes[id as usize].bits &= !Node::IDENTITY_SUBCLASS;
                } else if self
                    .class_of(id)
                    .is_some_and(|class| self.symbol_bytes(class) == b"Hash")
                {
                    self.clear_user_class(id);
                }
            }
            _ => {}
        }
    }

    fn retag_as(&mut self, id: ValueId, encoding: u8, custom: Option<&[u8]>) {
        match custom {
            Some(name) => self.set_encoding_name(id, name),
            None => self.set_encoding(id, encoding),
        };
    }

    /// The option byte and encoding Ruby `target` writes for a regexp that Ruby `source` wrote.
    fn convert_regexp(&mut self, id: ValueId, source: RubyVersion, target: RubyVersion, untagged: Option<Tag<'_>>) {
        let node = *self.node(id);
        let options = node.b as u8;
        let encoding = (node.b >> 8) as u8;
        let ascii = self.blob(node.a).is_ascii();
        let common = options & REGEXP_COMMON;
        let kcode = if source.is_1_8() { options & KCODE_MASK } else { 0 };
        let binary = if source.is_1_8() {
            kcode == KCODE_NONE
        } else {
            options & NO_ENCODING != 0
        };
        // The encoding the regexp is in, however its Ruby said it.
        let declared = match kcode {
            KCODE_EUC => Some(b"EUC-JP".as_slice()),
            KCODE_SJIS => Some(b"Windows-31J".as_slice()),
            KCODE_UTF8 => Some(b"UTF-8".as_slice()),
            _ if encoding == ENCODING_CUSTOM => self.custom_encoding_of(id),
            _ if encoding == ENCODING_ASCII_8BIT => None,
            _ => encoding_name(encoding),
        };

        if target.is_1_8() {
            let fixed = !source.is_1_8() && options & FIXED_ENCODING != 0;
            let code = match declared {
                _ if binary => KCODE_NONE,
                Some(b"EUC-JP") => KCODE_EUC,
                Some(b"Windows-31J" | b"Shift_JIS") => KCODE_SJIS,
                Some(b"UTF-8") if !ascii || fixed || kcode == KCODE_UTF8 => KCODE_UTF8,
                _ => 0,
            };
            self.set_encoding(id, ENCODING_ASCII_8BIT);
            self.set_regexp_options(id, common | code);
        } else if source.is_1_8() && binary {
            if ascii && !has_high_escape(self.blob(node.a)) {
                self.set_encoding(id, ENCODING_US_ASCII);
                self.set_regexp_options(id, common | NO_ENCODING);
            } else {
                self.set_encoding(id, ENCODING_ASCII_8BIT);
                self.set_regexp_options(id, common | NO_ENCODING | FIXED_ENCODING);
            }
        } else if source.is_1_8() && kcode != 0 {
            let name = declared.unwrap_or(b"UTF-8").to_vec();
            self.set_encoding_name(id, &name);
            self.set_regexp_options(id, common | FIXED_ENCODING);
        } else if !binary && declared.is_none() {
            // Ruby 1.9 and later say US-ASCII for a regexp that is plain ASCII. A later Ruby's regexp with an
            // encoding, or made with `/n`, stays as it is.
            if ascii {
                self.set_encoding(id, ENCODING_US_ASCII);
                self.set_regexp_options(id, common);
            } else if let Some((tag, custom)) = untagged {
                self.retag_as(id, tag, custom);
                self.set_regexp_options(id, common | FIXED_ENCODING);
            }
        }
    }

    fn set_regexp_options(&mut self, id: ValueId, options: u8) {
        let node = &mut self.nodes[id as usize];
        node.b = (node.b & !0xFF) | u32::from(options);
    }

    /// Tags a class or module reference that has no tag as Ruby 3.3 and later do, pushing the tag to `tags`.
    fn convert_path(
        &mut self,
        id: ValueId,
        target: RubyVersion,
        untagged: Option<Tag<'_>>,
        tags: &mut Vec<(ValueId, SymId, ValueId)>,
    ) {
        let node = *self.node(id);
        if target < RubyVersion::V3_3 || node.flags.contains(Flags::OLD_MODULE) {
            return;
        }
        let tagged = self
            .extra_ivars_of(id)
            .iter()
            .any(|ivar| matches!(self.symbol_bytes(ivar.1), b"E" | b"encoding"));
        let path = self.blob(node.a);
        if tagged || path.is_ascii() {
            return;
        }
        let name: &[u8] = match untagged {
            Some((tag, custom)) => custom.or_else(|| encoding_name(tag)).unwrap_or(b"UTF-8"),
            None if core::str::from_utf8(path).is_ok() => b"UTF-8",
            None => return,
        };
        // A tag the target would refuse on a reference is left off.
        if !crate::encoding::names_class_encoding(name) {
            return;
        }
        let (symbol, value) = if name == encoding_name(ENCODING_UTF_8).unwrap_or_default() {
            (b"E".as_slice(), self.push_bool(true))
        } else {
            (b"encoding".as_slice(), self.push_bytes(name.to_vec()))
        };
        let symbol = self.intern_symbol_tagged(Cow::Owned(symbol.to_vec()), ENCODING_ASCII_8BIT, None);
        tags.push((id, symbol, value));
    }
}
