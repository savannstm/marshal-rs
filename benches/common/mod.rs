use marshal_rs::{Arena, dump};

pub fn build_fixture(records: usize) -> Vec<u8> {
    let mut arena = Arena::builder();
    let mut elements = Vec::with_capacity(records);

    for i in 0..records {
        let name = arena.push_string(format!("Record {i}"));
        let hp = arena.push_fixnum((i % 9999) as i32);
        let mp = arena.push_fixnum((i % 999) as i32);
        let tag = arena.push_symbol(b"active".to_vec());
        let ivars = [
            (b"@name".to_vec(), name),
            (b"@hp".to_vec(), hp),
            (b"@mp".to_vec(), mp),
            (b"@tag".to_vec(), tag),
        ];
        elements.push(arena.push_object(b"Record".to_vec(), &ivars).unwrap());
    }

    let root = arena.push_array(&elements).unwrap();
    arena.set_root(root);
    dump(&arena)
}
