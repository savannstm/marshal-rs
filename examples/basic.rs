use marshal_rs::{ValueRef, dump, load};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Ruby Marshal.dump([1, 2, 3])
    let bytes: &[u8] = &[0x04, 0x08, 0x5b, 0x08, 0x69, 0x06, 0x69, 0x07, 0x69, 0x08];
    let mut arena = load(bytes)?;
    let first = ValueRef::root(&arena).at(0).ok_or("empty array")?.id();
    arena.set_fixnum_value(first, 42).ok_or("not a fixnum")?;

    let saved = dump(&arena);
    let copy = load(&saved)?;
    let values: Vec<_> = ValueRef::root(&copy).array().filter_map(|v| v.as_i64()).collect();
    assert_eq!(values, [42, 2, 3]);
    println!("{values:?}");
    Ok(())
}
