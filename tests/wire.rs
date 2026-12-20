use marshal_rs::wire::{MAJOR_VERSION, MINOR_VERSION, Tag, decode_int, encode_int, packed_int_tail_len};

fn roundtrip(value: i32) {
    let mut buf = [0u8; 5];
    let encoded = encode_int(value, &mut buf);
    let lead = encoded[0] as i8;
    let tail = &encoded[1..];
    assert_eq!(tail.len(), packed_int_tail_len(lead));
    assert_eq!(decode_int(lead, tail), value, "value={value} encoded={encoded:?}");
}

#[test]
fn packed_int_roundtrip() {
    for value in [
        0,
        1,
        -1,
        122,
        -123,
        123,
        -124,
        255,
        -255,
        256,
        i32::from(i16::MAX),
        i32::from(i16::MIN),
        i32::MAX,
        i32::MIN,
        1 << 20,
        -(1 << 20),
    ] {
        roundtrip(value);
    }
    // Dense around the one-, two- and three-byte boundaries (too slow under Miri).
    #[cfg(not(miri))]
    for value in -70_000..=70_000 {
        roundtrip(value);
    }
}

#[test]
fn multi_byte_packed_ints_are_little_endian() {
    let mut buf = [0u8; 5];
    assert_eq!(encode_int(256, &mut buf), &[2, 0x00, 0x01]);
    assert_eq!(encode_int(70_000, &mut buf), &[3, 0x70, 0x11, 0x01]);
    assert_eq!(encode_int(-70_000, &mut buf), &[0xfd, 0x90, 0xee, 0xfe]);
    assert_eq!(encode_int(-256, &mut buf), &[0xff, 0x00]);
    assert_eq!(encode_int(i32::MAX, &mut buf), &[4, 0xff, 0xff, 0xff, 0x7f]);
    assert_eq!(encode_int(i32::MIN, &mut buf), &[0xfc, 0x00, 0x00, 0x00, 0x80]);
    assert_eq!(decode_int(-3, &[0x90, 0xee, 0xfe]), -70_000);
    assert_eq!(decode_int(3, &[0x70, 0x11, 0x01]), 70_000);
}

/// The type bytes of Marshal 4.8, from the format's specification: no more, no fewer.
const SPEC_TAG_BYTES: &[u8; 25] = b"0TFieCodufl\"/[{}SMcm:;I@U";

#[test]
fn every_defined_tag_byte_maps_back_to_itself() {
    for byte in 0..=u8::MAX {
        match Tag::from_byte(byte) {
            Some(tag) => {
                assert_eq!(tag.byte(), byte);
                assert!(SPEC_TAG_BYTES.contains(&byte), "{byte:#04x} is not in the spec");
            }
            None => assert!(!SPEC_TAG_BYTES.contains(&byte), "{byte:#04x} has no tag"),
        }
    }
}

#[test]
fn format_version_is_4_8() {
    assert_eq!((MAJOR_VERSION, MINOR_VERSION), (4, 8));
}
