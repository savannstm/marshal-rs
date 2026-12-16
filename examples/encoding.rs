use marshal_rs::{Arena, ValueRef, dump, load};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // "テスト" in Shift_JIS.
    let mut arena = Arena::builder();
    let text = arena.push_bytes(vec![0x83, 0x65, 0x83, 0x58, 0x83, 0x67]);
    // Tagging never touches the bytes.
    arena.set_encoding_name(text, b"Shift_JIS");
    arena.set_root(text);

    let bytes = dump(&arena);
    let loaded = load(&bytes)?;
    let root = ValueRef::root(&loaded);
    println!(
        "{:?}, {} bytes",
        root.encoding_name().map(String::from_utf8_lossy),
        root.as_bytes().map_or(0, <[u8]>::len)
    );
    Ok(())
}
