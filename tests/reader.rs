use marshal_rs::{FixedSymbolTable, ReadError, Reader, Span, Token};

// Tests use `FixedSymbolTable` (rather than the `alloc`-only `Vec<Span>`
// impl) so this module exercises correctly under `--no-default-features`
// too.
macro_rules! symtab {
    () => {
        [Span { offset: 0, len: 0 }; 16]
    };
}

fn first_token(bytes: &[u8]) -> Token<'_> {
    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    Reader::new(bytes, &mut syms).unwrap().next().unwrap()
}

#[test]
fn resume_keeps_symbol_metadata_and_version() {
    let bytes = b"\x04\x08I:\x06x\x06:\x0dencoding\"\x09SJIS;\x00l?\x00";
    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    let mut reader = Reader::new(bytes, &mut syms).unwrap();
    reader.set_version(marshal_rs::RubyVersion::V4_0);
    assert_eq!(reader.next_symbol().unwrap(), b"x");
    let state = reader.checkpoint();
    assert!(matches!(
        Reader::resume(&bytes[..2], &mut syms, &state),
        Err(ReadError::LengthOverflow)
    ));
    let mut resumed = Reader::resume(bytes, &mut syms, &state).unwrap();
    assert_eq!(
        resumed.last_symbol_encoding(),
        marshal_rs::SymbolEncoding::Named(b"SJIS")
    );
    assert_eq!(resumed.next_symbol().unwrap(), b"x");
    assert!(matches!(resumed.next(), Err(ReadError::Unsupported(_))));
}

#[test]
fn nil_true_false() {
    assert_eq!(first_token(&[4, 8, b'0']), Token::Nil);
    assert_eq!(first_token(&[4, 8, b'T']), Token::True);
    assert_eq!(first_token(&[4, 8, b'F']), Token::False);
}

#[test]
fn fixnum() {
    assert_eq!(first_token(&[4, 8, b'i', 0]), Token::Fixnum(0));
    assert_eq!(first_token(&[4, 8, b'i', 1 + 5]), Token::Fixnum(1));
    assert_eq!(first_token(&[4, 8, b'i', (-1i8 - 5) as u8]), Token::Fixnum(-1));
}

#[test]
fn bad_header_is_rejected() {
    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    assert!(matches!(
        Reader::new(&[4, 7, b'0'], &mut syms),
        Err(ReadError::InvalidHeader)
    ));
}

#[test]
fn symbol_then_symlink_resolve_to_same_bytes() {
    // Symbol/string chunk lengths are packed ints too: length 3 is
    // encoded as the byte `3 + 5`, not the literal `3`.
    let bytes = [4, 8, b'[', 2 + 5, b':', 3 + 5, b'a', b'b', b'c', b';', 0];
    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    let mut reader = Reader::new(&bytes, &mut syms).unwrap();
    assert_eq!(reader.next().unwrap(), Token::BeginArray(2));
    assert_eq!(reader.next().unwrap(), Token::Symbol(b"abc"));
    assert_eq!(reader.next().unwrap(), Token::Symbol(b"abc"));
}

#[test]
fn fixed_symbol_table_reports_full() {
    let mut slots = [Span { offset: 0, len: 0 }; 1];
    let mut table = FixedSymbolTable::new(&mut slots);
    let bytes = [4, 8, b'[', 2 + 5, b':', 1 + 5, b'a', b':', 1 + 5, b'b'];
    let mut reader = Reader::new(&bytes, &mut table).unwrap();
    assert_eq!(reader.next().unwrap(), Token::BeginArray(2));
    assert_eq!(reader.next().unwrap(), Token::Symbol(b"a"));
    assert_eq!(reader.next().unwrap_err(), ReadError::SymbolTableFull);
}

/// A buffer one byte over `i32::MAX` is refused before any byte past the header is read. The zeroed allocation is
/// virtual: the OS maps its pages only when touched, and only the first page is.
#[test]
fn a_buffer_over_two_gibibytes_is_rejected() {
    use std::alloc::{Layout, alloc_zeroed, dealloc};

    let len = i32::MAX as usize + 1;
    let layout = Layout::array::<u8>(len).unwrap();
    // SAFETY: `layout` has a non-zero size.
    let ptr = unsafe { alloc_zeroed(layout) };
    assert!(
        !ptr.is_null(),
        "could not reserve {len} bytes of address space for the oversized-buffer test"
    );
    // SAFETY: `ptr` owns `len` zeroed (initialized) bytes until the `dealloc` below, and nothing else aliases them.
    let buf = unsafe { std::slice::from_raw_parts_mut(ptr, len) };
    buf[0] = 4;
    buf[1] = 8;

    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    let result = Reader::new(buf, &mut syms).map(|_| ());
    // SAFETY: `ptr` came from `alloc_zeroed(layout)` and `buf` is not used after this.
    unsafe { dealloc(ptr, layout) };

    assert_eq!(result.unwrap_err(), ReadError::LengthOverflow);
}

#[test]
fn a_length_past_the_remaining_input_is_rejected() {
    // Claims 100 elements with nothing after the length.
    let bytes = [4, 8, b'[', 100 + 5];
    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    let mut reader = Reader::new(&bytes, &mut syms).unwrap();
    assert_eq!(reader.next().unwrap_err(), ReadError::LengthOverflow);

    // A length field cut short is a different error.
    let bytes = [4, 8, b'[', 4];
    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    let mut reader = Reader::new(&bytes, &mut syms).unwrap();
    assert!(matches!(reader.next(), Err(ReadError::UnexpectedEof { .. })));
}

#[test]
fn last_symbol_is_the_table_index_of_the_symbol_just_resolved() {
    // [:a, :b, ;0, ;1]
    let bytes = b"\x04\x08[\x09:\x06a:\x06b;\x00;\x06";
    let mut slots = [Span { offset: 0, len: 0 }; 4];
    let mut syms = FixedSymbolTable::new(&mut slots);
    let mut reader = Reader::new(bytes, &mut syms).unwrap();
    assert!(matches!(reader.next(), Ok(Token::BeginArray(4))));
    let mut seen = Vec::new();
    for _ in 0..4 {
        let Ok(Token::Symbol(name)) = reader.next() else {
            panic!("expected a symbol")
        };
        seen.push((name, reader.last_symbol()));
    }
    assert_eq!(seen, [(&b"a"[..], 0), (&b"b"[..], 1), (&b"a"[..], 0), (&b"b"[..], 1)]);
}

#[test]
fn next_symbol_resolves_symlinks() {
    let bytes = [4, 8, b':', 1 + 5, b'a', b';', 0];
    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    let mut reader = Reader::new(&bytes, &mut syms).unwrap();
    assert_eq!(reader.next_symbol().unwrap(), b"a");
    assert_eq!(reader.next_symbol().unwrap(), b"a");
    assert_eq!(reader.remaining(), 0);
}

#[test]
fn next_ivar_count_reads_the_count_and_checks_it_fits() {
    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    let bytes = [4, 8, 2 + 5, b'x', b'y'];
    assert_eq!(Reader::new(&bytes, &mut syms).unwrap().next_ivar_count(), Ok(2));

    let bytes = [4, 8, 2 + 5];
    assert_eq!(
        Reader::new(&bytes, &mut syms).unwrap().next_ivar_count(),
        Err(ReadError::LengthOverflow)
    );

    // A one-byte count of -1 (lead byte -6).
    let bytes = [4, 8, -6i8 as u8];
    assert_eq!(
        Reader::new(&bytes, &mut syms).unwrap().next_ivar_count(),
        Err(ReadError::NegativeLength { value: -1, offset: 2 })
    );
}

#[test]
fn tag_errors_name_the_tag_found() {
    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    // Not a type tag at all.
    let bytes = [4, 8, 0x2a];
    let Err(error) = Reader::new(&bytes, &mut syms).unwrap().next() else {
        panic!("expected an error")
    };
    assert_eq!(error, ReadError::InvalidTag { byte: 0x2a, offset: 2 });

    let mut slots = symtab!();
    let mut syms = FixedSymbolTable::new(&mut slots);
    // A known tag where a symbol must be: a nested `I`.
    let bytes = [4, 8, b'I', b'I', b'0'];
    let Err(error) = Reader::new(&bytes, &mut syms).unwrap().next_symbol() else {
        panic!("expected an error")
    };
    assert_eq!(error, ReadError::InvalidTag { byte: 0x49, offset: 3 });
}

#[test]
fn a_symbol_link_to_a_slot_no_symbol_filled_is_unknown() {
    // Slots left over from an earlier use, pointing past this buffer.
    let mut slots = [Span { offset: 100, len: 5 }; 4];
    let mut syms = FixedSymbolTable::new(&mut slots);
    let mut reader = Reader::new(&[4, 8, b';', 1 + 5], &mut syms).unwrap();
    assert_eq!(reader.next().unwrap_err(), ReadError::UnknownSymbolLink { idx: 1 });
}

#[test]
fn a_symbol_table_with_spans_of_another_buffer_does_not_panic() {
    let mut slots = [Span { offset: 0, len: 0 }; 4];
    let mut syms = FixedSymbolTable::new(&mut slots);
    let long = [4, 8, b':', 3 + 5, b'a', b'b', b'c'];
    Reader::new(&long, &mut syms).unwrap().next().unwrap();

    let mut reader = Reader::new(&[4, 8, b';', 0], &mut syms).unwrap();
    assert_eq!(reader.next().unwrap_err(), ReadError::UnknownSymbolLink { idx: 0 });
}
