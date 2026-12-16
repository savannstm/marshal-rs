use marshal_rs::{
    FixedSymbolTable, Reader, Span, Token,
    wire::Tag,
    writer::{SliceSink, Writer},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Ruby Marshal.dump([1, 2, true])
    let input = b"\x04\x08[\x08i\x06i\x07T";
    let mut slots = [Span { offset: 0, len: 0 }; 8];
    let mut symbols = FixedSymbolTable::new(&mut slots);
    let mut reader = Reader::new(input, &mut symbols)?;

    let mut buffer = [0; 32];
    let mut writer = Writer::new(SliceSink::new(&mut buffer));
    writer.write_header()?;

    let Token::BeginArray(len) = reader.next()? else {
        return Err("expected an array".into());
    };
    writer.write_tag(Tag::Array)?;
    writer.write_len(len)?;
    // Copy the array, adding one to every integer, without allocating.
    for _ in 0..len {
        match reader.next()? {
            Token::Fixnum(value) => writer.write_fixnum(value + 1)?,
            Token::True => writer.write_bool(true)?,
            Token::False => writer.write_bool(false)?,
            Token::Nil => writer.write_nil()?,
            _ => return Err("unexpected value".into()),
        }
    }

    println!("{:?}", writer.into_inner().written());
    Ok(())
}
