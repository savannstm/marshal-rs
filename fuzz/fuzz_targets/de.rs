//! Arbitrary JSON and CBOR into the serde envelope: whatever it accepts must dump to a stream that loads and dumps to
//! the same bytes. CBOR has real byte strings, which reach the envelope's `visit_bytes` paths that JSON never calls.

use marshal_rs::{Arena, dump, load};
use serde::Deserialize;

fn main() {
    afl::fuzz!(|data: &[u8]| run(data));
}

fn run(data: &[u8]) {
    // Without serde_json's own limit, so that the envelope's nesting limit is what gets tested.
    let mut de = serde_json::Deserializer::from_slice(data);
    de.disable_recursion_limit();
    if let Ok(arena) = Arena::<'static>::deserialize(&mut de)
        && de.end().is_ok()
    {
        check(&arena);
    }

    // The same for ciborium's limit. Its tags go to `visit_enum`, which the envelope refuses, so they do not recurse.
    let mut rest = data;
    if let Ok(arena) = ciborium::de::from_reader_with_recursion_limit::<Arena<'static>, _>(&mut rest, usize::MAX)
        && rest.is_empty()
    {
        check(&arena);
    }
}

fn check(arena: &Arena<'_>) {
    let bytes = dump(arena);
    let reloaded = load(&bytes).expect("own output must load");
    assert!(dump(&reloaded) == bytes, "dump is not stable");
}
