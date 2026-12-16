use marshal_rs::{Arena, ValueRef, bignum::decimal_to_le_bytes, dump, load};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arena = Arena::builder();
    let name = arena.push_string("Alice".to_owned());
    let (negative, magnitude) = decimal_to_le_bytes("18446744073709551616").ok_or("not a number")?;
    let gold = arena.push_bignum(negative, magnitude);
    let actor = arena
        .push_object(
            b"Actor".to_vec(),
            &[(b"@name".to_vec(), name), (b"@gold".to_vec(), gold)],
        )
        .ok_or("not values of this arena")?;
    arena.set_root(actor);

    let bytes = dump(&arena);
    let loaded = load(&bytes)?;
    for (member, value) in ValueRef::root(&loaded).members() {
        println!("{}: {:?}", member.escape_ascii(), value.kind());
    }
    Ok(())
}
