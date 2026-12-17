//! Everything that reads Marshal bytes: the allocation-free reader, `load` and its versioned forms, the value
//! accessors, `convert_to`, `dump`, and the serde envelope through JSON and CBOR. The input is the raw stream, so any
//! real file is a seed.

use marshal_rs::ser::{BinaryMode, Envelope};
use marshal_rs::{
    Arena, FixedSymbolTable, Reader, ResumableReader, RubyVersion, Span, ValueRef, dump, load, load_as, load_many,
    load_many_as,
};
use serde::Deserialize;

const VERSIONS: [RubyVersion; 8] = RubyVersion::ALL;

fn main() {
    afl::fuzz!(|data: &[u8]| run(data));
}

fn run(data: &[u8]) {
    // Options come from the last byte without consuming it, so that the input stays a plain Marshal stream.
    let options = data.last().copied().unwrap_or(0);
    let version = VERSIONS[usize::from(options % 8)];

    read_tokens(data, (options & 0x80 != 0).then_some(version));
    assert_resumable_matches(data, (options & 0x80 != 0).then_some(version));
    for arena in load_many(data).unwrap_or_default() {
        walk(&arena);
        assert_stable(&arena);
    }
    for arena in load_many_as(data, version).unwrap_or_default() {
        walk(&arena);
        load_as(&dump(&arena), version).expect("own output must load as the same Ruby");
    }

    // A single stream is also the first of `load_many`, whose dump is already checked: only the serde forms are left.
    if let Ok(arena) = load(data) {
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
        let before = dump(&arena);
        if arena.convert_to(target, untagged).is_ok() {
            load_as(&dump(&arena), target).expect("converted output must load as the target Ruby");
        } else {
            assert!(dump(&arena) == before, "a failed conversion changed the arena");
        }
    }
}

/// Whatever loads must dump to something that loads again and dumps to the same bytes.
fn assert_stable(arena: &Arena<'_>) {
    let first = dump(arena);
    let reloaded = load(&first).expect("own output must load");
    assert!(dump(&reloaded) == first, "dump is not stable");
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

/// One read the two readers below both make: a token, or, every third time, an instance-variable count.
type Step = Result<String, marshal_rs::ReadError>;

fn describe(reader: &mut Reader<'_, '_>, count: bool) -> Step {
    if count {
        return reader.next_ivar_count().map(|count| format!("count {count}"));
    }
    let token = reader.next()?;
    Ok(format!(
        "{token:?} {} {:?} {}",
        reader.last_symbol(),
        reader.last_symbol_encoding(),
        reader.last_symbol_wrapped()
    ))
}

/// A `ResumableReader`, stepping one read at a time, must give what one `Reader` gives: same tokens, same error.
fn assert_resumable_matches(data: &[u8], version: Option<RubyVersion>) {
    let mut symbols = Vec::new();
    let Ok(mut plain) = Reader::new(data, &mut symbols) else {
        assert!(ResumableReader::new(data, None).is_err());
        return;
    };
    let mut resumable = ResumableReader::new(data, None).expect("a stream with a header resumes");
    if let Some(version) = version {
        plain.set_version(version);
        resumable.state_mut().set_version(version);
    }
    for index in 0..data.len() {
        let count = index % 3 == 2;
        let want = describe(&mut plain, count);
        let got = resumable.step(data, |reader| describe(reader, count));
        assert!(want == got, "the resumable reader differs at read {index}");
        if want.is_err() {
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
