use std::{env, fs};

use marshal_rs::{Arena, load};

fn main() {
    let mut args = env::args().skip(1);
    let input = args.next().expect("usage: to_json <input> <output.json>");
    let output = args.next().expect("usage: to_json <input> <output.json>");

    let bytes = fs::read(&input).expect("read input");
    let arena: Arena = load(&bytes).expect("valid Marshal data");

    let json = serde_json::to_string_pretty(&arena).expect("serialize to JSON");
    fs::write(&output, json).expect("write output");

    println!("wrote {output} (from {} bytes of Marshal data)", bytes.len());
}
