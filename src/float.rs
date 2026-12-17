//! Float text, written and read as the Rubies do (`w_float`, `save_mantissa` and `load_mantissa` in Ruby's
//! `marshal.c`).
//!
//! This module is internal. Its effect shows in what [`dump`](crate::dump()) writes for a float.
//!
//! ```
//! use marshal_rs::{Arena, dump};
//!
//! let mut arena = Arena::builder();
//! let number = arena.push_f64(1.5);
//! arena.set_root(number);
//! assert_eq!(dump(&arena), b"\x04\x08f\x081.5");
//! ```

use crate::wire::RubyVersion;
use alloc::{format, vec::Vec};
use core::fmt::Write;

/// The low mantissa bits Ruby up to 1.9.2 appends after the text.
const TAIL_BITS: u32 = 16;

/// Room for one number as `{:e}` or `{:.16e}` writes it, and for one `{:.count$e}`: none is longer than this.
const SCRATCH: usize = 64;

/// A stack buffer for the formatter, so that writing a float's digits allocates nothing.
struct Scratch {
    bytes: [u8; SCRATCH],
    len: usize,
}

impl Scratch {
    const fn new() -> Self {
        Self {
            bytes: [0; SCRATCH],
            len: 0,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Write for Scratch {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(core::fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// The 53-bit mantissa of a finite, non-zero `value` with its top bit set, and the exponent `frexp` gives it.
const fn decompose(value: f64) -> (u64, i32) {
    let bits = value.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1 << 52) - 1);
    if exponent == 0 {
        let shift = fraction.leading_zeros() - 11;
        (fraction << shift, -1021 - shift as i32)
    } else {
        (fraction | 1 << 52, exponent - 1022)
    }
}

/// 2 to the power `exponent`, which is between -1022 and 1023.
const fn pow2(exponent: i32) -> f64 {
    f64::from_bits(((exponent + 1023) as u64) << 52)
}

/// `value * 2^exponent`, rounded once, for an `exponent` up to 1023 and a `value` of at most 2^53.
fn ldexp(value: f64, exponent: i32) -> f64 {
    if exponent >= -1022 {
        value * pow2(exponent)
    } else {
        // The first product is exact, so only the second one rounds.
        value * pow2(-512) * pow2((exponent + 512).max(-1022))
    }
}

/// Appends the text Ruby writes for `value`, without a mantissa tail, to `out`: 17 significant digits (`%.17g`) when
/// `seventeen` (Ruby 1.9.2 and earlier), else the fewest digits that read back to `value`. A caller writing many floats
/// reuses one buffer.
pub fn text_into(value: f64, seventeen: bool, out: &mut Vec<u8>) {
    let special: Option<&[u8]> = if value.is_nan() {
        Some(b"nan")
    } else if value.is_infinite() {
        Some(if value < 0.0 { b"-inf" } else { b"inf" })
    } else if value == 0.0 {
        Some(if value.is_sign_negative() { b"-0" } else { b"0" })
    } else {
        None
    };
    if let Some(text) = special {
        out.extend_from_slice(text);
        return;
    }

    let mut buf = Scratch::new();
    let _ = if seventeen {
        write!(buf, "{value:.16e}")
    } else {
        write!(buf, "{value:e}")
    };
    // `[-]d[.ddd]e<exponent>`
    let scientific = buf.as_bytes();
    let split = scientific
        .iter()
        .position(|&byte| byte == b'e')
        .unwrap_or(scientific.len());
    let exponent: i32 = core::str::from_utf8(&scientific[split..])
        .ok()
        .and_then(|rest| rest.strip_prefix('e'))
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(0);
    let mut digits = [0u8; SCRATCH];
    let mut count = 0;
    for &byte in &scientific[..split] {
        if byte.is_ascii_digit() {
            digits[count] = byte;
            count += 1;
        }
    }
    while count > 1 && digits[count - 1] == b'0' {
        count -= 1;
    }
    if !seventeen {
        // `f64::abs` needs `std`; clearing the sign bit works in `core`.
        let abs = f64::from_bits(value.to_bits() & (u64::MAX >> 1));
        if may_tie(abs) {
            ties_to_even(abs, exponent, &mut digits[..count]);
        }
    }
    let digits = &digits[..count];

    // Where the decimal point goes, counted from the first digit.
    let point = exponent + 1;
    let count_i = count as i32;
    let exponential = if seventeen {
        !(-4..17).contains(&exponent)
    } else {
        point < -3 || point > count_i
    };

    // The longest text is a 17-digit one with a sign, a point, an exponent and a tail.
    let text = out;
    if value < 0.0 {
        text.push(b'-');
    }
    if exponential {
        text.push(digits[0]);
        if digits.len() > 1 {
            text.push(b'.');
            text.extend_from_slice(&digits[1..]);
        }
        let mut power = Scratch::new();
        let _ = if seventeen {
            write!(power, "e{exponent:+03}")
        } else {
            write!(power, "e{exponent}")
        };
        text.extend_from_slice(power.as_bytes());
    } else if point <= 0 {
        text.extend_from_slice(b"0.");
        text.resize(text.len() + (-point) as usize, b'0');
        text.extend_from_slice(digits);
    } else if point < count_i {
        text.extend_from_slice(&digits[..point as usize]);
        text.push(b'.');
        text.extend_from_slice(&digits[point as usize..]);
    } else {
        text.extend_from_slice(digits);
        text.resize(text.len() + (point - count_i) as usize, b'0');
    }
}

/// The mantissa tail Ruby 1.9.2 and earlier append after 17-digit text (`save_mantissa`): the low 16 bits of the
/// mantissa, without a trailing zero byte. `None` when there is none, which includes every special value.
pub fn tail(value: f64) -> Option<Vec<u8>> {
    if !value.is_finite() || value == 0.0 {
        return None;
    }
    let [high, low] = (decompose(value).0 as u16).to_be_bytes();
    if low != 0 {
        Some(alloc::vec![high, low])
    } else if high != 0 {
        Some(alloc::vec![high])
    } else {
        None
    }
}

/// Copies the digits of the mantissa in `text` (`d.ddde…`) into `out`, and returns how many there are.
fn mantissa_digits(text: &[u8], out: &mut [u8]) -> usize {
    let mut len = 0;
    for &byte in text.iter().take_while(|&&byte| byte != b'e') {
        if byte.is_ascii_digit() {
            out[len] = byte;
            len += 1;
        }
    }
    len
}

/// Whether `value` (finite, positive) can sit exactly halfway between two shortest texts, which means being exactly
/// `D * 10^p` for an integer `D` of at most 18 digits (the shortest text has at most 17).
///
/// - With `p >= 0` the odd part of `value` is at most `2^53` and divisible by `5^p`, so `p <= 22` and `value < 1e40`.
/// - Otherwise `value = m / 2^k` with `m` odd, and `D * 10^p = m / 2^k` has `5^k` dividing `D`'s digits: `m * 5^k` has
///   at least 19 digits from `k = 27` on (`5^27` has 19), so `k` is at most 26 and only a multiple of 2^-26 qualifies.
///
/// Anything else skips two formatting passes, one of them 800 digits long.
const fn may_tie(value: f64) -> bool {
    let (mantissa, frexp) = decompose(value);
    // `value = mantissa * 2^(frexp - 53)`, so its lowest set bit is at 2^(frexp - 53 + trailing zeros).
    value < 1e40 && frexp - 53 + mantissa.trailing_zeros() as i32 >= -26
}

/// Of two shortest texts exactly as close to `value`, Ruby takes the one ending in an even digit; Rust's formatter
/// need not. `digits` is what it chose, and is replaced by Ruby's choice when that one reads back to `value`.
fn ties_to_even(value: f64, exponent: i32, digits: &mut [u8]) {
    let count = digits.len();
    // One digit more than the choice has: a tie ends in an exact 5 there.
    let mut longer = Scratch::new();
    let _ = write!(longer, "{value:.count$e}");
    let mut lower = [0u8; SCRATCH];
    let mut lower_len = mantissa_digits(longer.as_bytes(), &mut lower);
    if lower_len == 0 || lower[lower_len - 1] != b'5' {
        return;
    }
    lower_len -= 1;
    // No double has more significant digits than this, so the text is exact.
    let exact = format!("{value:.800e}");
    let mantissa = exact.split('e').next().unwrap_or_default();
    if !mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .skip(count + 1)
        .all(|digit| digit == b'0')
    {
        return;
    }
    // An odd lower neighbour leaves the upper one, which is what ends in an even digit (a 9 here would make a
    // shorter text, so there is none).
    if let Some(last) = lower[..lower_len].last_mut() {
        if (*last - b'0') % 2 == 1 {
            *last += 1;
        }
    }
    let mut candidate = Scratch::new();
    let _ = write!(
        candidate,
        "{}.{}e{exponent}",
        char::from(lower[0]),
        core::str::from_utf8(&lower[1..lower_len]).unwrap_or_default()
    );
    let reads_back = core::str::from_utf8(candidate.as_bytes())
        .ok()
        .and_then(|text| text.parse::<f64>().ok())
        .is_some_and(|read| read.to_bits() == value.to_bits());
    if reads_back {
        digits.copy_from_slice(&lower[..count]);
    }
}

/// What Ruby `version` reads from float text: the number it starts with, and the mantissa tail after its NUL, when
/// the number reaches the NUL and bytes follow (Ruby's `load_mantissa`).
pub fn parse(bytes: &[u8], version: RubyVersion) -> (f64, Option<&[u8]>) {
    let text = bytes.split(|&b| b == 0).next().unwrap_or_default();
    match text {
        b"nan" => return (f64::NAN, None),
        b"inf" => return (f64::INFINITY, None),
        b"-inf" => return (f64::NEG_INFINITY, None),
        _ => {}
    }
    let (value, used) = leading_number(text, version);
    // A mantissa tail follows only a number that reaches the NUL.
    match bytes.get(used + 1..) {
        Some(tail) if used == text.len() && !tail.is_empty() => (with_tail(value, tail, version), Some(tail)),
        _ => (value, None),
    }
}

/// The number `text` starts with, as `strtod` reads it, and its length; zero and no length if there is none.
fn leading_number(text: &[u8], version: RubyVersion) -> (f64, usize) {
    let digits_from = |at: usize| text[at..].iter().take_while(|b| b.is_ascii_digit()).count();
    let start = text.iter().take_while(|&&b| matches!(b, b' ' | b'\t'..=b'\r')).count();
    let negative = text.get(start) == Some(&b'-');
    let mut end = start + usize::from(matches!(text.get(start), Some(b'+' | b'-')));

    if !version.is_1_8() && matches!(text.get(end..end + 2), Some(b"0x" | b"0X")) {
        return hex_number(text, end + 2, version)
            .map_or((0.0, 0), |(value, used)| (if negative { -value } else { value }, used));
    }

    let whole = digits_from(end);
    end += whole;
    let mut fraction = 0;
    // Ruby before 3.4 reads a `.` only when a digit follows it, so `5.` and `5.e3` end at the point. Ruby 1.8 takes
    // the point as `strtod` does.
    let strict_point = !version.is_1_8() && version < RubyVersion::V3_4;
    if text.get(end) == Some(&b'.') && (!strict_point || text.get(end + 1).is_some_and(u8::is_ascii_digit)) {
        fraction = digits_from(end + 1);
        end += 1 + fraction;
    }
    if whole + fraction == 0 {
        return (0.0, 0);
    }
    if matches!(text.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(text.get(end + 1), Some(b'+' | b'-')));
        let exponent = text.get(end + 1 + sign..).map_or(0, |_| digits_from(end + 1 + sign));
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    let value = core::str::from_utf8(&text[start..end])
        .ok()
        .and_then(|number| number.parse().ok())
        .unwrap_or(0.0);
    (value, end)
}

/// The magnitude Ruby's `strtod` reads from a hexadecimal number whose digits start at `at` (after `0x`), and where it
/// ends; `None` where it reads nothing at all. A port of Ruby's code, which accumulates the digits in a double: 1.9.2's,
/// then the one of 1.9.3 to 3.3 (a point needs a digit after it, and a fraction needs an exponent), then 3.4's.
#[allow(clippy::suboptimal_flops)]
fn hex_number(text: &[u8], mut at: usize, version: RubyVersion) -> Option<(f64, usize)> {
    let digit = |at: usize| text.get(at).and_then(|&b| char::from(b).to_digit(16)).map(f64::from);

    if version == RubyVersion::V1_9_2 {
        let mut value = 0.0;
        while let Some(d) = digit(at) {
            value = value * 16.0 + d;
            at += 1;
        }
        if text.get(at) == Some(&b'.') {
            at += 1;
            let mut weight = 1.0;
            while let Some(d) = digit(at) {
                weight /= 16.0;
                value += weight * d;
                at += 1;
            }
        }
        if !matches!(text.get(at), Some(b'p' | b'P')) {
            return Some((value, at));
        }
        let (exponent, end) = p_exponent(text, at, |_, _| false)?;
        return Some((scale(value, exponent), end));
    }

    let lenient = version >= RubyVersion::V3_4;
    // The digits so far, the weight of the next one, and the binary exponent of the first one.
    let (mut value, mut weight, mut exponent) = (0.0, 1.0, -4i64);
    if digit(at).is_none() && !(lenient && text.get(at) == Some(&b'.')) {
        return None;
    }
    while text.get(at) == Some(&b'0') {
        at += 1;
    }
    // Ruby 1.9.3 reads past the end of the text here; this reads zero, as later Rubies do.
    if at == text.len() {
        return Some((0.0, at));
    }
    while let Some(d) = digit(at) {
        value += weight * d;
        exponent += 4;
        weight /= 16.0;
        at += 1;
    }
    let point = text.get(at) == Some(&b'.');
    if point {
        at += 1;
        if digit(at).is_some() {
            if exponent < 0 {
                while text.get(at) == Some(&b'0') {
                    at += 1;
                    exponent -= 4;
                }
            }
            while let Some(d) = digit(at) {
                value += weight * d;
                weight /= 16.0;
                at += 1;
                if weight == 0.0 {
                    while digit(at).is_some() {
                        at += 1;
                    }
                    break;
                }
            }
        } else if !lenient {
            return None;
        }
    }
    if matches!(text.get(at), Some(b'p' | b'P')) {
        // Ruby stops reading the exponent's digits once it is past any double.
        let (power, end) = p_exponent(text, at, |digits, sign| digits + sign * exponent > 2095)?;
        exponent += power;
        at = end;
    } else if point && !lenient {
        return None;
    }
    Some((scale(value, exponent), at))
}

/// The signed decimal exponent after the `p` at `at`, and where it ends; `None` if it has no digits. Digits stop
/// counting once `stop(digits so far, sign)` says so.
fn p_exponent(text: &[u8], mut at: usize, stop: impl Fn(i64, i64) -> bool) -> Option<(i64, usize)> {
    at += 1;
    let sign = match text.get(at) {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => 0,
    };
    at += usize::from(sign != 0);
    let sign = if sign == 0 { 1 } else { sign };
    if !text.get(at).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let mut digits = 0i64;
    while let Some(&c) = text.get(at).filter(|c| c.is_ascii_digit()) {
        digits = digits.saturating_mul(10).saturating_add(i64::from(c - b'0'));
        at += 1;
        if stop(digits, sign) {
            while text.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            break;
        }
    }
    Some((sign * digits, at))
}

/// `value * 2^exponent` for any `exponent`, rounded once to the nearest double (ties to even), as C's `ldexp`.
fn scale(value: f64, exponent: i64) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    let sign = value.to_bits() & 1 << 63;
    let (mantissa, frexp) = decompose(value);
    // `value` is `mantissa * 2^(e - 53)`; a normal double has an `e` from -1021 to 1024.
    let e = i64::from(frexp).saturating_add(exponent);
    let bits = if e > 1024 {
        f64::INFINITY.to_bits()
    } else if e >= -1021 {
        ((e + 1022) as u64) << 52 | (mantissa & ((1 << 52) - 1))
    } else {
        // Subnormal. A carry out of the rounding into bit 52 makes it the smallest normal, which the bits then say.
        let shift = (-1021 - e) as u64;
        if shift > 53 {
            0
        } else {
            let kept = mantissa >> shift;
            let rest = mantissa & ((1 << shift) - 1);
            let half = 1 << (shift - 1);
            kept + u64::from(rest > half || rest == half && kept & 1 == 1)
        }
    };
    f64::from_bits(sign | bits)
}

/// `value` with the mantissa bits of `tail` in place of its low ones.
#[allow(clippy::cast_precision_loss)]
fn with_tail(value: f64, tail: &[u8], version: RubyVersion) -> f64 {
    if !value.is_finite() {
        // Ruby 1.9 does arithmetic on an infinity here, and the NaN it gets is x86's default one, with the sign bit
        // set; a negative value flips it. Later Rubies keep the infinity.
        return if version.is_1_9() && value.is_infinite() {
            let nan = f64::from_bits(0xfff8_0000_0000_0000);
            if value < 0.0 { -nan } else { nan }
        } else {
            value
        };
    }
    let (mut sum, exponent) = if value == 0.0 {
        (0.0, 0)
    } else {
        let (mantissa, exponent) = decompose(value);
        ((mantissa >> TAIL_BITS) as f64, exponent)
    };
    let mut scale = 0;
    for chunk in tail.chunks(4) {
        let word = chunk.iter().fold(0u32, |word, &byte| word << 8 | u32::from(byte));
        {
            scale -= 8 * chunk.len() as i32;
        }
        // Everything further down is zero in a double.
        if scale < -1100 {
            break;
        }
        sum += ldexp(f64::from(word), scale);
    }
    let magnitude = ldexp(sum, exponent - (53 - TAIL_BITS as i32));
    if value < 0.0 { -magnitude } else { magnitude }
}
