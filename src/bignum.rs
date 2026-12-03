//! Bignum <-> decimal-string conversion over plain byte arrays.

use alloc::{string::String, vec::Vec};
use core::fmt::Write;

/// Largest magnitude, in bytes, converted to decimal. The conversion is quadratic, so the limit keeps hostile input
/// from stalling callers. 4096 bytes takes about 2 ms.
pub const MAX_CONVERTIBLE_BYTES: usize = 4096;

/// Most digits [`decimal_to_le_bytes`] accepts, not counting the sign. A [`MAX_CONVERTIBLE_BYTES`] magnitude has
/// at most 9,865 decimal digits; this limit rounds that up.
pub const MAX_CONVERTIBLE_DIGITS: usize = 10_000;

/// Converts a little-endian magnitude to a decimal string, with `-` if `negative` and nonzero.
/// Quadratic: keep untrusted input within [`MAX_CONVERTIBLE_BYTES`].
#[allow(clippy::cast_possible_truncation)]
#[must_use]
pub fn le_bytes_to_decimal(negative: bool, magnitude_le: &[u8]) -> String {
    let magnitude = normalize_magnitude(magnitude_le);
    if magnitude.is_empty() {
        return String::from("0");
    }

    // Base 10^9 over little-endian u32 limbs: each pass divides by 10^9, and its remainder is nine digits.
    let mut limbs: Vec<u32> = magnitude
        .chunks(4)
        .map(|chunk| chunk.iter().rev().fold(0, |limb, &byte| limb << 8 | u32::from(byte)))
        .collect();
    // `limbs[top..]` is zero: each pass only walks the limbs that can still be nonzero.
    let mut top = limbs.len();
    let mut groups = Vec::<u32>::new();

    while top > 0 {
        let mut remainder: u64 = 0;
        for limb in limbs[..top].iter_mut().rev() {
            let acc = remainder << 32 | u64::from(*limb);
            *limb = (acc / 1_000_000_000) as u32;
            remainder = acc % 1_000_000_000;
        }
        groups.push(remainder as u32);
        while top > 0 && limbs[top - 1] == 0 {
            top -= 1;
        }
    }

    let mut out = String::with_capacity(groups.len() * 9 + 1);
    if negative {
        out.push('-');
    }
    let mut most_first = groups.iter().rev();
    if let Some(first) = most_first.next() {
        let _ = write!(out, "{first}");
    }
    for group in most_first {
        let _ = write!(out, "{group:09}");
    }
    out
}

/// `magnitude_le` without its high zero bytes. Ruby's integers never carry them, so a stream padded with them
/// loads as the same number and dumps without the padding. Zero is the empty magnitude.
#[must_use]
pub(crate) fn normalize_magnitude(magnitude_le: &[u8]) -> &[u8] {
    let end = magnitude_le
        .iter()
        .rposition(|&byte| byte != 0)
        .map_or(0, |last| last + 1);
    &magnitude_le[..end]
}

/// Parses a decimal string (optionally `-`-prefixed) into a little-endian
/// magnitude and its sign. Returns `None` if `s` is not a valid decimal
/// integer literal.
#[must_use]
pub fn decimal_to_le_bytes(s: &str) -> Option<(bool, Vec<u8>)> {
    let (negative, digits) = s.strip_prefix('-').map_or((false, s), |rest| (true, rest));
    if digits.is_empty() || digits.len() > MAX_CONVERTIBLE_DIGITS || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }

    let mut magnitude: Vec<u8> = alloc::vec![0];
    for byte in digits.bytes() {
        let digit = u32::from(byte - b'0');
        let mut carry = digit;
        for limb in &mut magnitude {
            let acc = u32::from(*limb) * 10 + carry;
            *limb = (acc & 0xff) as u8;
            carry = acc >> 8;
        }
        while carry > 0 {
            magnitude.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }

    while magnitude.len() > 1 && magnitude.last() == Some(&0) {
        magnitude.pop();
    }
    let negative = negative && magnitude != [0];
    Some((negative, magnitude))
}
