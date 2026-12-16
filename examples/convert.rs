use marshal_rs::{RubyVersion, dump, load_as};
use std::{env, fs, fs::File, io::Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [input, output, encoding] = args.as_slice() else {
        return Err("usage: convert <ruby-1.8-file> <output> <text encoding>".into());
    };

    let bytes = fs::read(input)?;
    let mut arena = load_as(&bytes, RubyVersion::V1_8_7)?;
    // Nothing is transcoded: `encoding` names what the old strings already are, e.g. Shift_JIS.
    arena.convert_to(RubyVersion::V4_0, Some(encoding.as_bytes()))?;
    File::create_new(output)?.write_all(&dump(&arena))?;
    Ok(())
}
