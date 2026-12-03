#![cfg(feature = "alloc")]

use marshal_rs::bignum::*;

#[test]
fn zero() {
    assert_eq!(le_bytes_to_decimal(false, &[]), "0");
    assert_eq!(le_bytes_to_decimal(true, &[0, 0]), "0");
}

#[test]
fn roundtrip() {
    for s in [
        "0",
        "1",
        "255",
        "256",
        "36893488147419103232",
        "-1",
        "-36893488147419103232",
    ] {
        let (neg, bytes) = decimal_to_le_bytes(s).unwrap();
        assert_eq!(le_bytes_to_decimal(neg, &bytes), s);
    }
}

#[test]
fn magnitudes_are_little_endian() {
    assert_eq!(le_bytes_to_decimal(false, &[0, 1]), "256");
    assert_eq!(
        le_bytes_to_decimal(true, &[0, 0, 0, 0, 0, 0, 0, 0, 2]),
        "-36893488147419103232"
    );
    assert_eq!(decimal_to_le_bytes("256"), Some((false, vec![0, 1])));
    assert_eq!(decimal_to_le_bytes("-65535"), Some((true, vec![0xff, 0xff])));
}

#[test]
fn rejects_garbage() {
    assert!(decimal_to_le_bytes("").is_none());
    assert!(decimal_to_le_bytes("12a").is_none());
    assert!(decimal_to_le_bytes("-").is_none());
}

/// Multi-limb magnitudes convert in nine-digit groups; each group but the first keeps its zeros.
#[test]
fn multi_limb_magnitudes_keep_their_zero_groups() {
    for text in [
        "1267650600228229401496703205376",
        "1267650600228229401496703205377",
        "1000000000000000000",
        "1000000001000000000",
        "1000000000000000001",
        "18446744073709551616",
    ] {
        let (negative, bytes) = decimal_to_le_bytes(text).unwrap();
        assert_eq!(le_bytes_to_decimal(negative, &bytes), text);
        assert_eq!(le_bytes_to_decimal(true, &bytes), format!("-{text}"));
    }
}
