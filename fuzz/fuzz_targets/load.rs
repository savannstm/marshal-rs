//! Everything that reads Marshal bytes: the allocation-free reader, `load` and its versioned forms, the value
//! accessors, `convert_to`, `dump`, and the serde envelope through JSON and CBOR. The input is the raw stream, so any
//! real file is a seed.

use marshal_rs::ser::{BinaryMode, Envelope};
use marshal_rs::{
    Arena, FixedSymbolTable, Reader, RubyVersion, Span, ValueRef, dump, load, load_as, load_many, load_many_as,
};
use serde::Deserialize;

const VERSIONS: [RubyVersion; 8] = [
    RubyVersion::V1_8_1,
    RubyVersion::V1_8_7,
    RubyVersion::V1_9_2,
    RubyVersion::V1_9_3,
    RubyVersion::V2_7,
    RubyVersion::V3_3,
    RubyVersion::V3_4,
    RubyVersion::V4_0,
];

fn main() {
    afl::fuzz!(|data: &[u8]| run(data));
}

fn run(data: &[u8]) {
    // Options come from the last byte without consuming it, so that the input stays a plain Marshal stream.
    let options = data.last().copied().unwrap_or(0);
    let version = VERSIONS[usize::from(options % 8)];

    read_tokens(data, (options & 0x80 != 0).then_some(version));
    let _ = load_many(data);
    let _ = load_many_as(data, version);

    if let Ok(arena) = load(data) {
        walk(&arena);
        // Whatever loads must dump to something that loads again and dumps to the same bytes.
        let first = dump(&arena);
        let reloaded = load(&first).expect("own output must load");
        assert!(dump(&reloaded) == first, "dump is not stable");
        json_round_trip(&arena, BinaryMode::Base64);
        json_round_trip(&arena, BinaryMode::Bytes);
        cbor_round_trip(&arena);
        drop(arena.into_owned());
    }

    if let Ok(mut arena) = load_as(data, version) {
        walk(&arena);
        load_as(&dump(&arena), version).expect("own output must load as the same Ruby");

        let target = VERSIONS[usize::from(options >> 3) % 8];
        let untagged = (options & 0x40 != 0).then_some(&b"UTF-8"[..]);
        if arena.convert_to(target, untagged).is_ok() {
            load_as(&dump(&arena), target).expect("converted output must load as the target Ruby");
        }
    }
}

/// Any bytes must read to an error or the end of the stream through a fixed symbol table.
fn read_tokens(data: &[u8], version: Option<RubyVersion>) {
    let mut slots = [Span { offset: 0, len: 0 }; 64];
    let mut symbols = FixedSymbolTable::new(&mut slots);
    let Ok(mut reader) = Reader::new(data, &mut symbols) else {
        return;
    };
    if let Some(version) = version {
        reader.set_version(version);
    }
    // Every token reads at least its tag byte, so the loop ends at the end of input or at the first error.
    while reader.remaining() > 0 {
        if reader.next().is_err() {
            break;
        }
    }
}

/// Visits every value reachable from the root without recursion (the arena may be cyclic or very deep).
fn walk(arena: &Arena<'_>) {
    let mut seen = vec![false; arena.len()];
    let mut stack = vec![arena.root()];

    while let Some(id) = stack.pop() {
        if std::mem::replace(&mut seen[id as usize], true) {
            continue;
        }

        let value = ValueRef::new(arena, id);
        let _ = (value.kind(), value.class_name(), value.extensions().count());
        let _ = (
            value.as_bool(),
            value.as_i64(),
            value.as_f64(),
            value.as_str(),
            value.as_bytes(),
        );
        let _ = (value.as_regexp(), value.as_path(), value.as_bigint_decimal());
        let _ = (value.encoding_id(), value.encoding_name());
        let _ = (value.is_data(), value.is_user_marshal(), value.is_user_defined());
        let _ = (value.get("a"), value.lookup_symbol("a"), value.symbol_index());
        if let Some((key, _)) = value.entry_at(0) {
            let _ = value.lookup(key);
        }

        stack.extend(value.array().map(|child| child.id()));
        stack.extend(value.entries().flat_map(|(key, value)| [key.id(), value.id()]));
        stack.extend(value.default_value().map(|default| default.id()));
        stack.extend(value.members().map(|(_, value)| value.id()));
        stack.extend(value.body().map(|body| body.id()));
        stack.extend(value.extra_ivars().map(|(_, value)| value.id()));
    }
}

/// Whatever the serde envelope writes must read back to the same JSON. JSON has no object links, so shared values come
/// back as copies and their dump can differ; the JSON text itself must not change.
fn json_round_trip(arena: &Arena<'_>, binary: BinaryMode) {
    // Deep and cyclic values are refused by design; only what serializes must come back.
    let Ok(json) = serde_json::to_string(&Envelope { arena, binary }) else {
        return;
    };
    // The recursion limit is lifted so that depth serde_json would refuse by default does not fail the fuzzer.
    let mut de = serde_json::Deserializer::from_str(&json);
    de.disable_recursion_limit();
    let back = Arena::<'static>::deserialize(&mut de).expect("own JSON must parse");
    de.end().expect("own JSON must end");
    let again = serde_json::to_string(&Envelope { arena: &back, binary }).expect("own JSON must serialize");
    assert!(again == json, "JSON round trip changed the value");
}

/// The same through CBOR, whose byte strings take the envelope's binary paths that JSON's arrays of numbers do not.
fn cbor_round_trip(arena: &Arena<'_>) {
    let mut cbor = Vec::new();
    if ciborium::into_writer(
        &Envelope {
            arena,
            binary: BinaryMode::Bytes,
        },
        &mut cbor,
    )
    .is_err()
    {
        return;
    }
    // As above: the envelope's own nesting limit bounds the recursion.
    let back: Arena<'static> =
        ciborium::de::from_reader_with_recursion_limit(cbor.as_slice(), usize::MAX).expect("own CBOR must parse");
    let mut again = Vec::new();
    ciborium::into_writer(
        &Envelope {
            arena: &back,
            binary: BinaryMode::Bytes,
        },
        &mut again,
    )
    .expect("own CBOR must serialize");
    assert!(again == cbor, "CBOR round trip changed the value");
}
