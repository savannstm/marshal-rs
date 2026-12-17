//! Builds an [`Arena`] from a Marshal byte stream.
//!
//! Builds the tree iteratively with an explicit frame stack, so deep input cannot overflow the call stack.
//! Object links (`@n`) resolve through `Arena::resolve_link`.
//!
//! [`load`] reads one stream, [`load_many`] concatenated ones, and the `_as` forms follow one Ruby's rules.
//!
//! ```
//! use marshal_rs::{load, load_many};
//!
//! assert_eq!(load(b"\x04\x080")?.len(), 1);
//! assert_eq!(load_many(b"\x04\x080\x04\x08T")?.len(), 2);
//! # Ok::<(), marshal_rs::ReadError>(())
//! ```

use crate::{
    arena::{Arena, Flags, Kind, Node, SymId, ValueId},
    reader::{ReadError, Reader, Span, SymbolEncoding, Token},
    wire::RubyVersion,
};
use alloc::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

/// Loads a Marshal byte stream.
///
/// # Errors
///
/// Returns [`ReadError`] if `bytes` isn't a well-formed Marshal 4.8 stream.
pub fn load(bytes: &[u8]) -> Result<Arena<'_>, ReadError> {
    let (arena, len) = load_first(bytes, None)?;
    if len != bytes.len() {
        return Err(ReadError::TrailingData { offset: len });
    }
    Ok(arena)
}

/// Loads a Marshal byte stream as Ruby `version` does, as far as the bytes alone can tell.
///
/// What that Ruby refuses is an error, and what every Ruby accepts but [`load`] does not is accepted: negative
/// instance variable counts, `extend` on `nil`, `true` and `false`, and bytes after the value, which are ignored.
/// Nothing that needs the classes is checked, and no text is validated. The arena remembers the version, which its
/// builder methods then follow.
///
/// # Errors
///
/// Returns [`ReadError`] if `bytes` doesn't start with a Marshal 4.8 stream that Ruby `version` would take.
pub fn load_as(bytes: &[u8], version: RubyVersion) -> Result<Arena<'_>, ReadError> {
    load_first(bytes, Some(version)).map(|(arena, _)| arena)
}

/// Loads every Marshal stream concatenated in `bytes`, such as an RPG Maker XP/VX/VX Ace save file
/// that is a series of `Marshal.dump` calls into one file.
///
/// # Errors
///
/// Returns [`ReadError`] if any of the streams isn't a well-formed Marshal 4.8 stream. Its offset counts from
/// the start of that stream, not of `bytes`.
///
/// Every stream takes an [`Arena`] of its own, which weighs several hundred bytes however short the stream is: bound
/// the size of untrusted input.
pub fn load_many(bytes: &[u8]) -> Result<Vec<Arena<'_>>, ReadError> {
    load_all(bytes, None)
}

/// [`load_many`], reading each stream as [`load_as`] does.
///
/// # Errors
///
/// Returns [`ReadError`] if any of the streams isn't a Marshal 4.8 stream that Ruby `version` would take. Its
/// offset counts as for [`load_many`].
pub fn load_many_as(bytes: &[u8], version: RubyVersion) -> Result<Vec<Arena<'_>>, ReadError> {
    load_all(bytes, Some(version))
}

// shortcut: every remaining slice must fit in `i32::MAX` bytes (`Reader::new`), so a file over 2 GiB fails even when
// each stream in it is small; split such a file yourself. Each stream also costs an `Arena` (about 450 bytes) even
// when it is 3 bytes long, so cap the input size for untrusted data.
fn load_all(bytes: &[u8], version: Option<RubyVersion>) -> Result<Vec<Arena<'_>>, ReadError> {
    let mut arenas = Vec::new();
    let mut offset = 0;

    while offset < bytes.len() {
        let (arena, len) = load_first(&bytes[offset..], version)?;
        offset += len;
        arenas.push(arena);
    }

    Ok(arenas)
}

/// Loads the stream at the start of `bytes`, and says how many bytes it took.
fn load_first(bytes: &[u8], version: Option<RubyVersion>) -> Result<(Arena<'_>, usize), ReadError> {
    let mut arena = Arena::new();
    arena.version = version;
    let mut symbol_spans: Vec<Span> = Vec::new();
    let mut reader = Reader::new(bytes, &mut symbol_spans)?;
    if let Some(version) = version {
        reader.set_version(version);
    }
    arena.root = build(&mut reader, &mut arena)?;
    arena.finish_load();
    Ok((arena, reader.position()))
}

/// A pending resume point in the iterative builder; see the module doc for the algorithm.
#[derive(Clone, Copy)]
enum Frame {
    /// A `TYPE_UCLASS`-wrapped value: apply the class name to whatever
    /// resolves next, then bubble it up unchanged.
    DecorateUClass { class: SymId },
    /// A `TYPE_EXTENDED`-wrapped value: record the extension, then bubble
    /// the same value up.
    DecorateExtended { module: SymId },
    /// A `TYPE_DATA`/`TYPE_USRMARSHAL` wrapper (`id`, already link-registered,
    /// carrying the wrapper's class and flag) awaiting its single body; once
    /// resolved, that node becomes the wrapper's body.
    DecorateWrap { id: ValueId },
    /// A `TYPE_IVAR`-wrapped value has fully resolved; read its ivar count
    /// next.
    IvarWrap,
    /// Awaiting one ivar pair's value; `name` is that pair's already-read
    /// key.
    IvarPairValue {
        target: ValueId,
        remaining: u32,
        name: SymId,
    },
    /// Awaiting the next `Array` element.
    ArrayElem { id: ValueId, slot: u32, remaining: u32 },
    /// Awaiting the next `Hash` pair's key.
    HashKey {
        id: ValueId,
        slot: u32,
        remaining: u32,
        has_default: bool,
    },
    /// Awaiting the value half of the pair whose key just resolved.
    HashValue {
        id: ValueId,
        slot: u32,
        remaining: u32,
        has_default: bool,
        key: ValueId,
    },
    /// Awaiting a `Hash`'s trailing default value.
    HashDefault { id: ValueId },
    /// Awaiting the value half of an `Object`/`Struct` member; `name` is
    /// that member's already-read key.
    MemberValue {
        id: ValueId,
        slot: u32,
        remaining: u32,
        name: SymId,
    },
}

enum Bubble {
    /// The frame needs another value read from the stream before it can
    /// resolve further.
    More,
    /// The frame is fully resolved; keep bubbling `ValueId` up the stack.
    Done(ValueId),
}

fn build<'a>(reader: &mut Reader<'a, '_>, arena: &mut Arena<'a>) -> Result<ValueId, ReadError> {
    let mut scratch = Scratch {
        version: arena.version,
        ..Scratch::default()
    };
    let mut stack: Vec<Frame> = Vec::new();
    let mut resolved = read_value(reader, arena, &mut stack, &mut scratch)?;

    loop {
        let Some(frame) = stack.pop() else {
            return Ok(resolved);
        };
        match apply_frame(frame, resolved, reader, arena, &mut stack, &mut scratch)? {
            Bubble::Done(id) => resolved = id,
            Bubble::More => {
                resolved = read_value(reader, arena, &mut stack, &mut scratch)?;
            }
        }
    }
}

/// Reads a symbol expected to name an `Object`/`Struct` member or an ivar.
fn read_member_name<'a>(
    reader: &mut Reader<'a, '_>,
    arena: &mut Arena<'a>,
    scratch: &mut Scratch,
) -> Result<SymId, ReadError> {
    let bytes = reader.next_symbol()?;
    let sym = scratch.symbol(reader, arena, bytes)?;
    scratch.flush(arena);
    Ok(sym)
}

/// Reads tokens, pushing a [`Frame`] for each container/decorator opener
/// encountered, until an actual leaf value (or an already-empty container)
/// resolves.
#[allow(clippy::too_many_lines)]
fn read_value<'a>(
    reader: &mut Reader<'a, '_>,
    arena: &mut Arena<'a>,
    stack: &mut Vec<Frame>,
    scratch: &mut Scratch,
) -> Result<ValueId, ReadError> {
    loop {
        let token = reader.next()?;
        match token {
            Token::Nil => return Ok(arena.push_node(Node::new(Kind::Nil))),
            Token::True => return Ok(arena.push_node(Node::new(Kind::True))),
            Token::False => return Ok(arena.push_node(Node::new(Kind::False))),

            // Outside Ruby's range this is a bignum; it takes no object-link slot either way.
            Token::Fixnum(value) => return Ok(arena.push_fixnum(value)),

            Token::Link(idx) => {
                return arena.resolve_link(idx).ok_or(ReadError::UnknownObjectLink { idx });
            }

            Token::Symbol(bytes) => {
                let sym = scratch.symbol(reader, arena, bytes)? as usize;
                scratch.flush(arena);
                if sym >= scratch.symbol_values.len() {
                    scratch.symbol_values.resize(sym + 1, ValueId::MAX);
                }
                if scratch.symbol_values[sym] != ValueId::MAX {
                    return Ok(scratch.symbol_values[sym]);
                }
                let mut node = Node::new(Kind::Symbol);
                node.a = sym as u32;
                let id = arena.push_node(node);
                scratch.symbol_values[sym] = id;
                return Ok(id);
            }

            Token::Bignum { negative, magnitude_le } => {
                let magnitude = crate::bignum::normalize_magnitude(magnitude_le);
                let blob = arena.push_blob(Cow::Borrowed(magnitude));
                let mut node = Node::new(Kind::Bignum);
                node.a = blob;
                // Zero is never negative.
                if negative && !magnitude.is_empty() {
                    node.flags = node.flags.with(Flags::NEGATIVE);
                }
                let id = arena.push_node(node);
                arena.push_link_entry(id);
                return Ok(id);
            }

            Token::Float(ascii) => {
                let id = arena.push_float_read(Cow::Borrowed(ascii));
                arena.push_link_entry(id);
                return Ok(id);
            }

            Token::Str(bytes) => {
                let blob = arena.push_blob(Cow::Borrowed(bytes));
                let mut node = Node::new(Kind::Bytes);
                node.a = blob;
                let id = arena.push_node(node);
                arena.push_link_entry(id);
                return Ok(id);
            }

            Token::Regexp { source, options } => {
                let blob = arena.push_blob(Cow::Borrowed(source));
                let mut node = Node::new(Kind::Regexp);
                node.a = blob;
                node.b = u32::from(options);
                let id = arena.push_node(node);
                arena.push_link_entry(id);
                return Ok(id);
            }

            Token::Class(bytes) => {
                let blob = arena.push_blob(Cow::Borrowed(bytes));
                let mut node = Node::new(Kind::Class);
                node.a = blob;
                let id = arena.push_node(node);
                arena.push_link_entry(id);
                return Ok(id);
            }

            Token::Module(bytes) | Token::OldModule(bytes) => {
                let old = matches!(token, Token::OldModule(_));
                let blob = arena.push_blob(Cow::Borrowed(bytes));
                let mut node = Node::new(Kind::Module);
                node.a = blob;
                if old {
                    node.flags = node.flags.with(Flags::OLD_MODULE);
                }
                let id = arena.push_node(node);
                arena.push_link_entry(id);
                return Ok(id);
            }

            Token::UserDefined { class, data } => {
                let sym = scratch.symbol(reader, arena, class)?;
                let blob = arena.push_blob(Cow::Borrowed(data));
                let mut node = Node::new(Kind::Bytes);
                node.class = sym;
                node.a = blob;
                node.flags = node.flags.with(Flags::USER_DEFINED);
                let id = arena.push_node(node);
                // Ruby numbers a `_dump` value after its class name (an encoding name there is an object too) and,
                // when it is wrapped in `TYPE_IVAR`, after its instance variables: see `Frame::IvarWrap`.
                scratch.flush(arena);
                // Extended modules sit between the wrap and the value, and don't change when the value is numbered.
                let wrapped = stack
                    .iter()
                    .rev()
                    .find(|frame| !matches!(frame, Frame::DecorateExtended { .. }))
                    .is_some_and(|frame| matches!(frame, Frame::IvarWrap));
                if wrapped {
                    scratch.unnumbered.push(id);
                } else {
                    arena.push_link_entry(id);
                }
                return Ok(id);
            }

            Token::BeginArray(len) => {
                owe(&mut scratch.owed, (len as usize).saturating_sub(1), reader)?;
                let start = arena.reserve_children(len as usize);
                let mut node = Node::new(Kind::Array);
                node.a = start;
                node.b = len;
                let id = arena.push_node(node);
                arena.push_link_entry(id);
                if len == 0 {
                    return Ok(id);
                }
                stack.push(Frame::ArrayElem {
                    id,
                    slot: 0,
                    remaining: len,
                });
            }

            Token::BeginHash { len, has_default } => {
                let extra = usize::from(has_default);
                owe(&mut scratch.owed, (len as usize * 2 + extra).saturating_sub(1), reader)?;
                let start = arena.reserve_children(len as usize * 2 + extra);
                let mut node = Node::new(Kind::Hash);
                node.a = start;
                node.b = len;
                if has_default {
                    node.flags = node.flags.with(Flags::HAS_DEFAULT);
                }
                let id = arena.push_node(node);
                arena.push_link_entry(id);
                if len > 0 {
                    stack.push(Frame::HashKey {
                        id,
                        slot: 0,
                        remaining: len,
                        has_default,
                    });
                } else if has_default {
                    stack.push(Frame::HashDefault { id });
                } else {
                    return Ok(id);
                }
            }

            Token::BeginStruct { class, len } | Token::BeginObject { class, len } => {
                let kind = if matches!(token, Token::BeginStruct { .. }) {
                    Kind::Struct
                } else {
                    Kind::Object
                };
                let sym = scratch.symbol(reader, arena, class)?;
                owe(&mut scratch.owed, (len as usize).saturating_sub(1), reader)?;
                let start = arena.reserve_members(len as usize);
                let mut node = Node::new(kind);
                node.class = sym;
                node.a = start;
                node.b = len;
                let id = arena.push_node(node);
                arena.push_link_entry(id);
                scratch.flush(arena);
                if len == 0 {
                    return Ok(id);
                }
                let name = read_member_name(reader, arena, scratch)?;
                stack.push(Frame::MemberValue {
                    id,
                    slot: 0,
                    remaining: len,
                    name,
                });
            }

            Token::BeginUserMarshal { class } | Token::BeginData { class } => {
                let sym = scratch.symbol(reader, arena, class)?;
                let flag = if matches!(token, Token::BeginUserMarshal { .. }) {
                    Flags::USER_MARSHAL
                } else {
                    Flags::DATA
                };
                let mut node = Node::new(Kind::Nil);
                node.flags = flag;
                node.class = sym;
                let id = arena.push_node(node);
                // A `marshal_dump`/`_dump_data` wrapper is numbered after its class name, unlike an object.
                scratch.flush(arena);
                arena.push_link_entry(id);
                stack.push(Frame::DecorateWrap { id });
            }

            Token::BeginUClass { class } => {
                let sym = scratch.symbol(reader, arena, class)?;
                // The marker's class name comes before the object it marks, and so does its encoding name.
                scratch.flush(arena);
                stack.push(Frame::DecorateUClass { class: sym });
            }

            Token::BeginExtended { module } => {
                let sym = scratch.symbol(reader, arena, module)?;
                scratch.flush(arena);
                stack.push(Frame::DecorateExtended { module: sym });
            }

            Token::BeginIvar => {
                stack.push(Frame::IvarWrap);
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
fn apply_frame<'a>(
    frame: Frame,
    resolved: ValueId,
    reader: &mut Reader<'a, '_>,
    arena: &mut Arena<'a>,
    stack: &mut Vec<Frame>,
    scratch: &mut Scratch,
) -> Result<Bubble, ReadError> {
    Ok(match frame {
        Frame::DecorateUClass { class } => {
            let mut node = *arena.node(resolved);
            // Ruby only ever writes `C` for a string, regexp, array or hash, and twice only for a hash subclass that
            // compares by identity: `C:Sub C:Hash {`.
            let builtin = matches!(node.kind, Kind::Bytes | Kind::Regexp | Kind::Array | Kind::Hash);
            let identity = node.kind == Kind::Hash
                && node.flags.contains(Flags::USER_CLASS)
                && node.bits & Node::IDENTITY_SUBCLASS == 0
                && arena.symbol_bytes(node.class) == b"Hash";
            let excluded = Flags::USER_DEFINED.with(Flags::USER_CLASS).with(Flags::WRAPPER);
            if identity {
                node.bits |= Node::IDENTITY_SUBCLASS;
            } else if !builtin || node.flags.intersects(excluded) {
                return Err(ReadError::Unsupported(
                    "subclass marker on a value that is not a plain built-in",
                ));
            }
            node.class = class;
            node.flags = node.flags.with(Flags::USER_CLASS);
            arena.set_node(resolved, node);
            Bubble::Done(resolved)
        }

        Frame::DecorateExtended { module } => {
            // An immediate (or the node every use of a symbol shares) cannot be extended. Every Ruby does take an
            // extended `nil`, `true` or `false`, though none writes one.
            let immediate = matches!(arena.node(resolved).kind, Kind::Nil | Kind::True | Kind::False);
            if !(arena.can_carry_extras(resolved) || immediate && scratch.version.is_some()) {
                return Err(ReadError::Unsupported(
                    "extend marker on nil, a boolean, a fixnum or a symbol",
                ));
            }
            refuse(
                scratch
                    .version
                    .and_then(|version| arena.extension_refusal(version, resolved)),
            )?;
            arena.add_extension(resolved, module);
            let mut node = *arena.node(resolved);
            node.flags = node.flags.with(Flags::EXTENDED);
            arena.set_node(resolved, node);
            Bubble::Done(resolved)
        }

        Frame::DecorateWrap { id } => {
            arena.wrappers.push((id, resolved));
            Bubble::Done(id)
        }

        Frame::IvarWrap => {
            let count = reader.next_ivar_count()?;
            refuse(
                scratch
                    .version
                    .and_then(|version| arena.ivar_wrap_refusal(version, resolved, count)),
            )?;
            if count == 0 {
                // Ruby 1.8 writes this around a `marshal_dump` value; elsewhere it says nothing and is dropped.
                let mut node = *arena.node(resolved);
                if node.flags.intersects(Flags::WRAPPER) {
                    node.bits |= Node::EMPTY_IVARS;
                    arena.set_node(resolved, node);
                }
                scratch.number_unnumbered(arena, resolved);
                Bubble::Done(resolved)
            } else {
                let name = read_member_name(reader, arena, scratch)?;
                stack.push(Frame::IvarPairValue {
                    target: resolved,
                    remaining: count,
                    name,
                });
                Bubble::More
            }
        }

        Frame::IvarPairValue {
            target,
            remaining,
            name,
        } => {
            refuse_ivar(arena, scratch, target, name, resolved)?;
            apply_ivar_pair(arena, scratch, target, name, resolved);
            let remaining = remaining - 1;
            if remaining == 0 {
                scratch.number_unnumbered(arena, target);
                Bubble::Done(target)
            } else {
                let name = read_member_name(reader, arena, scratch)?;
                stack.push(Frame::IvarPairValue {
                    target,
                    remaining,
                    name,
                });
                Bubble::More
            }
        }

        Frame::ArrayElem { id, slot, remaining } => {
            let start = arena.node(id).a;
            arena.children[start as usize + slot as usize] = resolved;
            let remaining = remaining - 1;
            if remaining == 0 {
                Bubble::Done(id)
            } else {
                scratch.owed = scratch.owed.saturating_sub(1);
                stack.push(Frame::ArrayElem {
                    id,
                    slot: slot + 1,
                    remaining,
                });
                Bubble::More
            }
        }

        Frame::HashKey {
            id,
            slot,
            remaining,
            has_default,
        } => {
            scratch.owed = scratch.owed.saturating_sub(1);
            stack.push(Frame::HashValue {
                id,
                slot,
                remaining,
                has_default,
                key: resolved,
            });
            Bubble::More
        }

        Frame::HashValue {
            id,
            slot,
            remaining,
            has_default,
            key,
        } => {
            let start = arena.node(id).a;
            arena.children[start as usize + (slot * 2) as usize] = key;
            arena.children[start as usize + (slot * 2 + 1) as usize] = resolved;
            let remaining = remaining - 1;
            if remaining == 0 {
                if has_default {
                    scratch.owed = scratch.owed.saturating_sub(1);
                    stack.push(Frame::HashDefault { id });
                    Bubble::More
                } else {
                    Bubble::Done(id)
                }
            } else {
                scratch.owed = scratch.owed.saturating_sub(1);
                stack.push(Frame::HashKey {
                    id,
                    slot: slot + 1,
                    remaining,
                    has_default,
                });
                Bubble::More
            }
        }

        Frame::HashDefault { id } => {
            let node = *arena.node(id);
            let idx = node.a as usize + node.b as usize * 2;
            arena.children[idx] = resolved;
            Bubble::Done(id)
        }

        Frame::MemberValue {
            id,
            slot,
            remaining,
            name,
        } => {
            // An object's members are its instance variables, so the same rules hold.
            if arena.node(id).kind == Kind::Object {
                refuse_ivar(arena, scratch, id, name, resolved)?;
            }
            let start = arena.node(id).a;
            arena.members[start as usize + slot as usize] = (name, resolved);
            let remaining = remaining - 1;
            if remaining == 0 {
                Bubble::Done(id)
            } else {
                scratch.owed = scratch.owed.saturating_sub(1);
                let next_name = read_member_name(reader, arena, scratch)?;
                stack.push(Frame::MemberValue {
                    id,
                    slot: slot + 1,
                    remaining,
                    name: next_name,
                });
                Bubble::More
            }
        }
    })
}

/// The error for what the version being loaded refuses, if it does.
fn refuse(reason: Option<&'static str>) -> Result<(), ReadError> {
    reason.map_or(Ok(()), |reason| Err(ReadError::Unsupported(reason)))
}

fn refuse_ivar(
    arena: &Arena<'_>,
    scratch: &Scratch,
    target: ValueId,
    name: SymId,
    value: ValueId,
) -> Result<(), ReadError> {
    refuse(
        scratch
            .version
            .and_then(|version| arena.ivar_refusal(version, target, arena.symbol_bytes(name), value)),
    )
}

/// Applies one already-read ivar to `target`: `E`/`encoding` tag a string or regexp, others are kept beside the
/// value, and those on a shared node are dropped. The bytes are never checked.
fn apply_ivar_pair(arena: &mut Arena<'_>, scratch: &mut Scratch, target: ValueId, name: SymId, value: ValueId) {
    let node = *arena.node(target);
    // A symbol's own ivar is its encoding, which the symbol table does not keep; and the node of a
    // symbol, like those of `nil` and the booleans, is shared between every use of it.
    if !arena.can_carry_extras(target) {
        return;
    }
    let taggable = matches!(node.kind, Kind::Bytes | Kind::Str | Kind::Regexp);
    let value_kind = arena.node(value).kind;
    let flag = matches!(value_kind, Kind::True | Kind::False);
    let string = matches!(value_kind, Kind::Bytes | Kind::Str);
    match arena.symbol_bytes(name) {
        // `:E => true` means UTF-8, `:E => false` means US-ASCII. Any other value is an ordinary ivar.
        b"E" if taggable && flag => {
            let id = if value_kind == Kind::True {
                crate::encoding::ENCODING_UTF_8
            } else {
                crate::encoding::ENCODING_US_ASCII
            };
            tag_encoding(arena, target, node, id, None);
        }
        b"encoding" if taggable && string => {
            let value_node = *arena.node(value);
            if value_node.kind == Kind::Bytes
                && value_node.flags == Flags::NONE
                && value_node.class == crate::arena::NO_SYM
                && !scratch.ivar_targets.contains(&value)
                && scratch.named.insert(value)
            {
                arena.name_nodes.push(value);
            }
            if let Some(id) = crate::encoding::encoding_id(arena.blob(value_node.a)) {
                tag_encoding(arena, target, node, id, None);
            } else {
                let blob = scratch.custom_name(arena, value_node.a);
                tag_encoding(arena, target, node, crate::encoding::ENCODING_CUSTOM, Some(blob));
            }
        }
        _ => {
            scratch.ivar_targets.insert(target);
            arena.extra_ivars.push((target, name, value));
        }
    }
}

/// Stamps `id` as `target`'s declared encoding. For `Bytes`/`Str`, `ASCII-8BIT` keeps/restores `Kind::Bytes`
/// and any other encoding sets `Kind::Str`; for `Regexp` only the encoding byte changes.
fn tag_encoding(arena: &mut Arena<'_>, target: ValueId, node: Node, id: u8, custom: Option<u32>) {
    let mut updated = node;
    let was_custom = match node.kind {
        // A binary string is `Bytes`, whether or not the stream says so.
        Kind::Bytes if id == crate::encoding::ENCODING_ASCII_8BIT => return,
        Kind::Bytes | Kind::Str if id == crate::encoding::ENCODING_ASCII_8BIT => {
            updated.kind = Kind::Bytes;
            updated.b = 0;
            node.kind == Kind::Str && node.b as u8 == crate::encoding::ENCODING_CUSTOM
        }
        Kind::Bytes | Kind::Str => {
            updated.kind = Kind::Str;
            updated.b = u32::from(id);
            node.kind == Kind::Str && node.b as u8 == crate::encoding::ENCODING_CUSTOM
        }
        Kind::Regexp => {
            updated.b = (node.b & 0xFF) | (u32::from(id) << 8);
            (node.b >> 8) as u8 == crate::encoding::ENCODING_CUSTOM
        }
        _ => unreachable!("apply_ivar_pair only calls this for Bytes/Str/Regexp targets"),
    };
    if let Some(blob) = custom {
        arena.custom_encodings.insert(target, blob);
    } else if was_custom {
        arena.custom_encodings.remove(&target);
    }
    arena.set_node(target, updated);
}

/// Per-stream state of the builder.
#[derive(Default)]
struct Scratch {
    /// The Ruby whose refusals apply, for [`load_as`].
    version: Option<RubyVersion>,
    /// Elements the open containers still owe. Each takes at least one byte, so this is capped by the input size.
    owed: usize,
    /// The one `Symbol` value per [`SymId`], so a repeated symbol is a single node.
    symbol_values: Vec<ValueId>,
    /// The arena's [`SymId`] for each entry of the reader's symbol table, in table order (`UNSEEN` for those not
    /// met yet).
    symbol_ids: Vec<SymId>,
    /// The string nodes of the encoding names a symbol carried inline. Ruby numbers them right after the object the
    /// symbol belongs to, so they take their slots in the object-link table only once that object has: see
    /// [`Scratch::flush`].
    pending_names: Vec<ValueId>,
    /// `_dump` values read inside a `TYPE_IVAR` wrapper, which take their slot in the object-link table after
    /// their instance variables: see [`Scratch::number_unnumbered`].
    unnumbered: Vec<ValueId>,
    /// The values in `Arena::extra_ivars` so far, which cannot serve as encoding names.
    ivar_targets: BTreeSet<ValueId>,
    /// The values in `Arena::name_nodes`, so that each is listed once.
    named: BTreeSet<ValueId>,
    /// The result of [`Scratch::custom_name`] for each source blob.
    custom_names: BTreeMap<u32, u32>,
}

impl Scratch {
    /// Marks an entry of `symbol_ids` whose symbol the loader has not met.
    const UNSEEN: SymId = SymId::MAX;

    /// The [`SymId`] of the symbol `reader` just resolved to `bytes`. A back-reference is found by its
    /// table index; only a symbol's first appearance is looked up by content, and it keeps the encoding it
    /// declared.
    fn symbol<'a>(
        &mut self,
        reader: &Reader<'a, '_>,
        arena: &mut Arena<'a>,
        bytes: &'a [u8],
    ) -> Result<SymId, ReadError> {
        for &name in reader.shadowed_names() {
            self.name_node(arena, name);
        }
        let index = reader.last_symbol() as usize;
        if let Some(&id) = self.symbol_ids.get(index) {
            if id != Self::UNSEEN {
                // A wrapper on a symbol link leaves the symbol alone, but its name string is still an object.
                if let SymbolEncoding::Named(name) = reader.last_symbol_encoding() {
                    self.name_node(arena, name);
                }
                return Ok(id);
            }
        }
        let (encoding, custom) = match reader.last_symbol_encoding() {
            SymbolEncoding::Bare => (crate::encoding::ENCODING_ASCII_8BIT, None),
            SymbolEncoding::Utf8 => {
                self.refuse_symbol(bytes, b"UTF-8")?;
                (crate::encoding::ENCODING_UTF_8, None)
            }
            SymbolEncoding::UsAscii => {
                self.refuse_symbol(bytes, b"US-ASCII")?;
                (crate::encoding::ENCODING_US_ASCII, None)
            }
            SymbolEncoding::Named(name) => {
                self.refuse_symbol(bytes, name)?;
                let blob = self.name_node(arena, name);
                self.encoding_of_name(arena, blob)
            }
            SymbolEncoding::NamedLink(idx) => {
                let linked = arena.resolve_link(idx).ok_or(ReadError::UnknownObjectLink { idx })?;
                let node = *arena.node(linked);
                if !matches!(node.kind, Kind::Bytes | Kind::Str) {
                    return Err(ReadError::Unsupported("symbol encoding that is not a string"));
                }
                self.refuse_symbol(bytes, arena.blob(node.a))?;
                self.encoding_of_name(arena, node.a)
            }
        };
        let id = arena.intern_symbol_tagged(Cow::Borrowed(bytes), encoding, custom);
        // Ruby 1.8 never writes the wrapper, and refuses it where a symbol names a class or an instance variable. The
        // keys of an encoding are always written bare, and one cannot be read wrapped.
        let bare_only =
            arena.version.is_some_and(crate::wire::RubyVersion::is_1_8) || matches!(bytes, b"E" | b"encoding");
        if reader.last_symbol_wrapped() && encoding == crate::encoding::ENCODING_ASCII_8BIT && !bare_only {
            arena.mark_symbol_wrapped(id);
        }
        // The reader numbers every symbol it reads, including the `E`/`encoding` inside a symbol's own wrapper,
        // which this never sees: those indexes stay unseen.
        if index >= self.symbol_ids.len() {
            self.symbol_ids.resize(index + 1, Self::UNSEEN);
        }
        self.symbol_ids[index] = id;
        Ok(id)
    }

    /// Keeps an encoding name read inside a symbol's wrapper as a string node, pending its object-link slot.
    /// Returns its blob.
    fn name_node<'a>(&mut self, arena: &mut Arena<'a>, name: &'a [u8]) -> u32 {
        let mut node = Node::new(Kind::Bytes);
        node.a = arena.push_blob(Cow::Borrowed(name));
        let id = arena.push_node(node);
        self.named.insert(id);
        arena.name_nodes.push(id);
        self.pending_names.push(id);
        node.a
    }

    /// Refuses, for Ruby 1.9 and later, a symbol tagged with an encoding `name` that has a NUL in it, or whose `bytes`
    /// are not characters of that encoding: Ruby raises on both.
    fn refuse_symbol(&self, bytes: &[u8], name: &[u8]) -> Result<(), ReadError> {
        let Some(version) = self.version.filter(|version| !version.is_1_8()) else {
            return Ok(());
        };
        if name.contains(&0) {
            return Err(ReadError::Unsupported("encoding name with a NUL byte"));
        }
        if !crate::encoding::takes_symbol(version, bytes, name) {
            return Err(ReadError::Unsupported(
                "symbol whose bytes are not valid in its encoding",
            ));
        }
        Ok(())
    }

    /// The encoding id for the name in blob `source`, and the name's shared blob if the id is custom.
    fn encoding_of_name(&mut self, arena: &mut Arena<'_>, source: u32) -> (u8, Option<u32>) {
        crate::encoding::encoding_id(arena.blob(source)).map_or_else(
            || (crate::encoding::ENCODING_CUSTOM, Some(self.custom_name(arena, source))),
            |id| (id, None),
        )
    }

    /// The shared blob of the custom encoding name in blob `source`. Remembered by index, so that a long name
    /// is read once however many values link to it.
    fn custom_name(&mut self, arena: &mut Arena<'_>, source: u32) -> u32 {
        *self.custom_names.entry(source).or_insert_with(|| {
            let name = arena.blobs[source as usize].clone();
            arena.intern_encoding_name(name)
        })
    }

    /// Gives `id` its slot in the object-link table if it is the `_dump` value waiting for one, now that its
    /// instance variables are read.
    fn number_unnumbered(&mut self, arena: &mut Arena<'_>, id: ValueId) {
        if self.unnumbered.last() == Some(&id) {
            self.unnumbered.pop();
            arena.push_link_entry(id);
        }
    }

    /// Gives the encoding names the last symbol carried inline their slots in the object-link table. Ruby numbers
    /// an `Object` or `Struct` before its class name's encoding (so this runs once the object has its slot), and
    /// every other value after it (so this runs before).
    fn flush(&mut self, arena: &mut Arena<'_>) {
        for id in self.pending_names.drain(..) {
            arena.push_link_entry(id);
        }
    }
}

/// Records that a new container owes `count` more elements; errors if the open containers together
/// owe more elements than there are bytes left.
const fn owe(owed: &mut usize, count: usize, reader: &Reader<'_, '_>) -> Result<(), ReadError> {
    *owed = owed.saturating_add(count);
    if *owed > reader.remaining() {
        return Err(ReadError::LengthOverflow);
    }
    Ok(())
}
