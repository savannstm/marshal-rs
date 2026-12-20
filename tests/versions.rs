#![cfg(feature = "alloc")]

use marshal_rs::{Arena, ReadError, RubyVersion, ValueRef, dump, load, load_as, load_many_as};

const VERSIONS: [RubyVersion; 8] = [
    RubyVersion::V1_8_1,
    RubyVersion::V1_8_7,
    RubyVersion::V1_9_2,
    RubyVersion::V1_9_3,
    RubyVersion::V2_7,
    RubyVersion::V3_3,
    RubyVersion::V3_4,
    RubyVersion::V4_0,
];

fn no_version(_: RubyVersion) -> bool {
    false
}

fn is_1_8(version: RubyVersion) -> bool {
    version <= RubyVersion::V1_8_7
}

fn is_1_9(version: RubyVersion) -> bool {
    matches!(version, RubyVersion::V1_9_2 | RubyVersion::V1_9_3)
}

fn from_1_9(version: RubyVersion) -> bool {
    version >= RubyVersion::V1_9_2
}

fn from_2_7(version: RubyVersion) -> bool {
    version >= RubyVersion::V2_7
}

fn from_3_4(version: RubyVersion) -> bool {
    version >= RubyVersion::V3_4
}

fn only_2_7(version: RubyVersion) -> bool {
    version == RubyVersion::V2_7
}

/// A stream without its header, and which versions refuse it.
type Case = (&'static [u8], fn(RubyVersion) -> bool);

/// What each Ruby does is measured by `tests/ruby_versions/probe.rb`, under the id given.
const LOADS: &[Case] = &[
    // L01
    (b"l?\x06\x01\x00", from_3_4),
    // L05, X01, X02, L11: every Ruby takes these.
    (b"I\"\x06a\xfa", no_version),
    (b"o:\x0aPlain\xfa", no_version),
    (b"e:\x08Ext0", no_version),
    (b"e:\x08ExtT", no_version),
    (b"e:\x08ExtF", no_version),
    (b"i\x06garbage", no_version),
    // X04: names with an encoding.
    (b"oI:\x07\xc3\xa9\x06:\x06ET\x00", is_1_8),
    (b"o:\x0aPlain\x06I:\x08@\xc3\xa9\x06:\x06ETi\x06", is_1_8),
    // X05, D38: bare symbols, and the empty wrapper 1.9 writes.
    (b":\x07\xc3\xa9", is_1_9),
    (b"I:\x07\xff\xfe\x00", no_version),
    // X01, X02: numbers and immediates.
    (b"I0\x06:\x07@ai\x06", from_2_7),
    (b"If\x061\x06:\x07@ai\x06", from_2_7),
    (b"Il+\x07\x00\x00\x00@\x06:\x07@ai\x06", from_2_7),
    (b"e:\x08Extf\x061", from_2_7),
    (b"e:\x08Extl+\x07\x00\x00\x00@", from_2_7),
    // X14
    (b"[\x07:\x06qI;\x00\x06:\x06ET", from_1_9),
    // X08, X03: class and module references.
    (b"Ic\x0aPlain\x00", only_2_7),
    (b"Ic\x0aPlain\x06:\x06ET", only_2_7),
    (b"Ic\x0aPlain\x06:\x07@ai\x06", from_2_7),
    (b"Ic\x0aPlain\x07:\x06ET:\x07@ai\x06", from_2_7),
    (b"IM\x08Ext\x00", from_2_7),
    (b"IM\x08Ext\x06:\x06ET", from_2_7),
    // 3.3 takes a known encoding name, under any case, and nothing else.
    (b"Ic\x0aPlain\x06:\x0dencoding\"\x09sjis", only_2_7),
    (b"Ic\x0aPlain\x06:\x0dencoding\"\x08Zzz", from_2_7),
    (b"Ic\x0aPlain\x06:\x0dencoding\"\x0bUTF-16", from_2_7),
    (b"Ic\x0aPlain\x06:\x06Ei\x06", from_2_7),
    // X09, X10
    (b"I[\x00\x06:\x06ET", from_2_7),
    (b"I{\x00\x06:\x06ET", from_2_7),
    (b"o:\x0aPlain\x06:\x06ET", from_2_7),
    (b"IS:\x07St\x00\x06:\x06ET", from_2_7),
    (b"I[\x00\x06:\x0dencoding\"\x0aUTF-8", from_2_7),
    (b"I[\x00\x06:\x06KT", from_2_7),
    (b"o:\x0aPlain\x06:\x06KT", from_2_7),
    (b"I{\x00\x06:\x06KT", no_version),
    // X11
    (b"I\"\x06a\x06:\x0dencodingi\x06", from_1_9),
];

#[test]
fn load_as_refuses_what_that_ruby_refuses() {
    let mut problems = Vec::new();
    for &(body, refuses) in LOADS {
        let bytes = [b"\x04\x08", body].concat();
        for version in VERSIONS {
            match load_as(&bytes, version) {
                Ok(_) if refuses(version) => problems.push(format!("{version:?} takes {bytes:?}")),
                Err(error) if !refuses(version) => problems.push(format!("{version:?} refuses {bytes:?}: {error}")),
                Err(error) if !matches!(error, ReadError::Unsupported(_)) => {
                    problems.push(format!("{version:?} refuses {bytes:?} for another reason: {error}"));
                }
                _ => {}
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_bignum_sign_byte_means_what_the_version_says() {
    let bytes = b"\x04\x08l?\x06\x01\x00";
    for (version, negative) in [
        (RubyVersion::V1_8_7, true),
        (RubyVersion::V1_9_3, true),
        (RubyVersion::V2_7, false),
        (RubyVersion::V3_3, false),
    ] {
        let arena = load_as(bytes, version).unwrap();
        assert_eq!(
            ValueRef::root(&arena).as_i64(),
            Some(if negative { -1 } else { 1 }),
            "{version:?}"
        );
    }
}

#[test]
fn load_stays_as_strict_as_it_was() {
    assert!(load(b"\x04\x08i\x06x").is_err());
    assert!(load(b"\x04\x08I\"\x06a\xfa").is_err());
    assert!(load(b"\x04\x08e:\x08Ext0").is_err());
    assert_eq!(load(b"\x04\x080").unwrap().version(), None);
}

#[test]
fn what_only_load_as_accepts_dumps_as_it_means() {
    for bytes in [&b"\x04\x08e:\x08Ext0"[..], b"\x04\x08[\x07e:\x08ExtTe;\x00F"] {
        let arena = load_as(bytes, RubyVersion::V4_0).unwrap();
        assert_eq!(dump(&arena), bytes);
        assert_eq!(arena.into_owned().version(), Some(RubyVersion::V4_0));
    }
    let arena = load_as(b"\x04\x08i\x06garbage", RubyVersion::V4_0).unwrap();
    assert_eq!(dump(&arena), b"\x04\x08i\x06");
    let arenas = load_many_as(b"\x04\x08i\x06\x04\x080", RubyVersion::V1_8_7).unwrap();
    assert_eq!(arenas.len(), 2);
}

/// `L07` and `L08`: what every Ruby loads from a float's text.
#[test]
fn float_text_is_read_as_ruby_reads_it() {
    let read = |text: &[u8], version| {
        let mut arena = Arena::builder_for(version);
        let float = arena.push_float(text.to_vec());
        ValueRef::new(&arena, float).as_f64().unwrap()
    };
    let cases: &[(&[u8], f64)] = &[
        (b"NaN", 0.0),
        (b"Infinity", 0.0),
        (b"-Infinity", 0.0),
        (b"+inf", 0.0),
        (b"abc", 0.0),
        (b"", 0.0),
        (b"1_000", 1.0),
        (b" 1.5", 1.5),
        (b"1.5abc", 1.5),
        (b"1e5", 100_000.0),
        (b"1e", 1.0),
        (b"1.", 1.0),
        (b".5", 0.5),
        (b"-2.5", -2.5),
        (b"inf", f64::INFINITY),
        (b"-inf", f64::NEG_INFINITY),
        (b"inf\0\xff\xfe", f64::INFINITY),
        (b"1.5\0\xff\xfe", 1.500_000_000_014_551_5),
        (b"1.5\0\0\x01", 1.500_000_000_000_000_2),
        (b"1.5\0\x99\x9a", 1.500_000_000_008_731_2),
        (b"-1.5\0\x99\x9a", -1.500_000_000_008_731_2),
        (b"1.5\0", 1.5),
        (b"0.10000000000000001\0\x99\x9a", 0.1),
        (b"0.1\0\x99\x9a", 0.1),
        (b"1.2\x0033", 1.2),
        // Far more tail than a double holds.
        (
            b"1.5\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            1.500_000_000_000_000_2,
        ),
    ];
    for &(text, expected) in cases {
        for version in VERSIONS {
            assert_eq!(
                read(text, version).to_bits(),
                expected.to_bits(),
                "{text:?} on {version:?}"
            );
        }
    }
    assert!(read(b"nan", RubyVersion::V4_0).is_nan());
    assert_eq!(read(b"0x10", RubyVersion::V1_8_7), 0.0);
    assert_eq!(read(b"0x10", RubyVersion::V1_9_2), 16.0);
}

/// `D33` and `D75`.
#[test]
fn push_f64_writes_what_that_ruby_writes() {
    let cases: &[(f64, &[u8], &[u8])] = &[
        (0.1, b"0.10000000000000001\0\x99\x9a", b"0.1"),
        (1.0 / 3.0, b"0.33333333333333331\0UU", b"0.3333333333333333"),
        (1.5, b"1.5", b"1.5"),
        (100.0, b"100", b"1e2"),
        (-100.0, b"-100", b"-1e2"),
        (12.5, b"12.5", b"12.5"),
        (1e16, b"10000000000000000\0\x80", b"1e16"),
        (1e17, b"1e+17\0\xa0", b"1e17"),
        (1.5e-9, b"1.5e-09\0A\xdf", b"1.5e-9"),
        (0.001, b"0.001\0\xa9\xfc", b"0.001"),
        (0.0001, b"0.0001\0C-", b"0.0001"),
        (1e100, b"1e+100\0\xc3}", b"1e100"),
        (123_456_789_012_345.0, b"123456789012345\0\xde@", b"123456789012345"),
        (5e-324, b"4.9406564584124654e-324", b"5e-324"),
        (
            f64::MAX,
            b"1.7976931348623157e+308\0\xff\xff",
            b"1.7976931348623157e308",
        ),
        (f64::NAN, b"nan", b"nan"),
        (f64::INFINITY, b"inf", b"inf"),
        (f64::NEG_INFINITY, b"-inf", b"-inf"),
        (0.0, b"0", b"0"),
        (-0.0, b"-0", b"-0"),
        // Half way between two shortest texts: the even one.
        (
            82_661_585_802_976.62,
            b"82661585802976.625\0\xb8\x28",
            b"82661585802976.62",
        ),
    ];
    for &(value, old, new) in cases {
        for version in VERSIONS {
            let mut arena = Arena::builder_for(version);
            let float = arena.push_f64(value);
            assert!(arena.set_root(float));
            let expected = if version <= RubyVersion::V1_9_2 { old } else { new };
            assert_eq!(dump(&arena), float_dump_of(expected), "{value:?} on {version:?}");
        }
    }
}

/// The whole dump of a root float whose Marshal chunk is `chunk`: the header, the `f` tag, and the length.
fn float_dump_of(chunk: &[u8]) -> Vec<u8> {
    let mut out = b"\x04\x08f".to_vec();
    out.push((chunk.len() + 5) as u8);
    out.extend_from_slice(chunk);
    out
}

#[test]
fn builder_for_writes_names_and_strings_as_that_ruby_does() {
    let built = |version| {
        let mut arena = Arena::builder_for(version);
        let text = arena.push_string("é".to_owned());
        let name = arena.push_symbol("é".as_bytes().to_vec());
        let binary = arena.push_symbol(vec![0xff]);
        let class = arena.push_class("É".as_bytes().to_vec()).unwrap();
        let array = arena.push_array(&[text, name, binary, class]).unwrap();
        arena.set_root(array);
        let bytes = dump(&arena);
        // What the builder wrote, that Ruby takes.
        if let Err(error) = load_as(&bytes, version) {
            panic!("{version:?}: {error}");
        }
        bytes
    };
    assert_eq!(
        built(RubyVersion::V1_8_7),
        b"\x04\x08[\x09\"\x07\xc3\xa9:\x07\xc3\xa9:\x06\xffc\x07\xc3\x89"
    );
    assert_eq!(
        built(RubyVersion::V1_9_3),
        b"\x04\x08[\x09I\"\x07\xc3\xa9\x06:\x06ETI:\x07\xc3\xa9\x06;\x00TI:\x06\xff\x00c\x07\xc3\x89"
    );
    assert_eq!(
        built(RubyVersion::V4_0),
        b"\x04\x08[\x09I\"\x07\xc3\xa9\x06:\x06ETI:\x07\xc3\xa9\x06;\x00T:\x06\xffIc\x07\xc3\x89\x06;\x00T"
    );
}

#[test]
fn builder_for_refuses_what_that_ruby_cannot_load() {
    for version in VERSIONS {
        let takes = version < RubyVersion::V2_7;
        let mut arena = Arena::builder_for(version);
        let float = arena.push_f64(1.5);
        let array = arena.push_array(&[]).unwrap();
        let hash = arena.push_hash(&[], None).unwrap();
        let class = arena.push_class(b"A".to_vec()).unwrap();
        let yes = arena.push_bool(true);
        assert_eq!(arena.push_extra_ivar(float, b"@a", yes), takes, "{version:?}");
        assert_eq!(arena.push_extension(float, b"M".to_vec()), takes, "{version:?}");
        assert_eq!(arena.push_extra_ivar(array, b"E", yes), takes, "{version:?}");
        assert_eq!(arena.push_extra_ivar(array, b"K", yes), takes, "{version:?}");
        assert_eq!(arena.push_extra_ivar(class, b"@a", yes), takes, "{version:?}");
        assert!(arena.push_extra_ivar(array, b"@a", yes));
        assert!(arena.push_extra_ivar(hash, b"K", yes));
        assert_eq!(
            arena.set_compare_by_identity(hash),
            version >= RubyVersion::V3_3,
            "{version:?}"
        );
    }
}

/// `body` loaded as `from` and converted to `to`, without its header.
fn converted(body: &[u8], from: RubyVersion, to: RubyVersion, untagged: Option<&[u8]>) -> Vec<u8> {
    let bytes = [b"\x04\x08", body].concat();
    let mut arena = load_as(&bytes, from).unwrap();
    arena.convert_to(to, untagged).unwrap();
    assert_eq!(arena.version(), Some(to));
    dump(&arena)[2..].to_vec()
}

#[test]
fn convert_to_changes_nothing_when_the_target_cannot_load_it() {
    for (body, to) in [
        // A float, a bignum and a class with an instance variable; a float with an extend; a `marshal_dump` value.
        (
            &b"[\x07I\"\x06a\x06:\x06ETIf\x061\x06:\x07@ai\x06"[..],
            RubyVersion::V4_0,
        ),
        (b"Il+\x07\x00\x00\x00@\x06:\x07@ai\x06", RubyVersion::V2_7),
        (b"Ic\x06A\x06:\x07@ai\x06", RubyVersion::V3_4),
        (b"e:\x08Extf\x061", RubyVersion::V3_3),
        (b"IU:\x06Ai\x06\x06:\x07@ai\x06", RubyVersion::V4_0),
        (b"o:\x06A\x06:\x06ET", RubyVersion::V4_0),
        // Symbols 1.8 cannot have.
        (b":\x00", RubyVersion::V1_8_7),
        (b"o:\x06A\x06:\x08@\x00ai\x06", RubyVersion::V1_8_1),
    ] {
        let bytes = [b"\x04\x08", body].concat();
        let mut arena = load_as(&bytes, RubyVersion::V1_9_3).unwrap();
        assert!(arena.convert_to(to, Some(b"UTF-8")).is_err(), "{body:?}");
        assert_eq!(dump(&arena), bytes);
        assert_eq!(arena.version(), Some(RubyVersion::V1_9_3));
    }
}

#[test]
fn convert_to_drops_what_the_target_never_writes() {
    let identity = b"C:\x07H2C:\x09Hash{\x00";
    assert_eq!(
        converted(identity, RubyVersion::V4_0, RubyVersion::V3_3, None),
        identity
    );
    assert_eq!(
        converted(identity, RubyVersion::V4_0, RubyVersion::V2_7, None),
        b"C:\x07H2{\x00"
    );
    assert_eq!(
        converted(b"C:\x09Hash{\x00", RubyVersion::V4_0, RubyVersion::V1_9_3, None),
        b"{\x00"
    );
    // The `ruby2_keywords` flag.
    assert_eq!(
        converted(b"I{\x00\x06:\x06KT", RubyVersion::V4_0, RubyVersion::V1_9_3, None),
        b"{\x00"
    );
    // The empty wrapper of 1.8, and the modules only 1.8.1 writes around `marshal_dump` values.
    let empty = b"IU:\x06Ai\x06\x00";
    assert_eq!(converted(empty, RubyVersion::V1_8_7, RubyVersion::V1_8_1, None), empty);
    assert_eq!(
        converted(empty, RubyVersion::V1_8_7, RubyVersion::V4_0, None),
        b"U:\x06Ai\x06"
    );
    let extended = b"e:\x08ExtU:\x06Ai\x06";
    assert_eq!(
        converted(extended, RubyVersion::V1_8_1, RubyVersion::V1_8_1, None),
        extended
    );
    assert_eq!(
        converted(extended, RubyVersion::V1_8_1, RubyVersion::V1_8_7, None),
        b"U:\x06Ai\x06"
    );
}

#[test]
fn convert_to_gives_untagged_text_the_encoding_it_is_told() {
    // A string, a symbol, `_dump` bytes and a class path, as Ruby 1.8 writes them.
    let old = b"[\x09\"\x07\x82\xa0:\x07\x82\xa0u:\x06A\x07\x82\xa0c\x07\x82\xa0";
    assert_eq!(converted(old, RubyVersion::V1_8_7, RubyVersion::V4_0, None), old);
    assert_eq!(
        converted(old, RubyVersion::V1_8_7, RubyVersion::V4_0, Some(b"Shift_JIS")),
        b"[\x09I\"\x07\x82\xa0\x06:\x0dencoding\"\x0eShift_JISI:\x07\x82\xa0\x06;\x00@\x07u:\x06A\x07\x82\xa0\
          Ic\x07\x82\xa0\x06;\x00\"\x0eShift_JIS"
    );
    // 1.8 has no encodings to be told about.
    assert_eq!(
        converted(old, RubyVersion::V1_8_7, RubyVersion::V1_8_1, Some(b"UTF-8")),
        old
    );
}

#[test]
fn a_regexp_made_with_n_keeps_its_bytes_across_versions() {
    // `/\xff/n` written out, as a later Ruby has it: not an ASCII regexp, whatever its source looks like.
    let escaped = b"/\x09\\xff0";
    assert_eq!(
        converted(escaped, RubyVersion::V4_0, RubyVersion::V1_9_3, None),
        escaped
    );
    let old = b"/\x09\\xff\x10";
    assert_eq!(converted(escaped, RubyVersion::V4_0, RubyVersion::V1_8_7, None), old);
    assert_eq!(converted(old, RubyVersion::V1_8_7, RubyVersion::V4_0, None), escaped);
}

fn round_trips(bytes: &[u8]) {
    let arena = load(bytes).unwrap_or_else(|error| panic!("{bytes:?}: {error}"));
    assert_eq!(dump(&arena), bytes);
}

/// Ruby 3.3+ marks a hash subclass that compares by identity twice.
#[test]
fn an_identity_hash_subclass_loads_dumps_and_builds() {
    let bytes = b"\x04\x08C:\x07H2C:\x09Hash{\x00";
    let arena = load(bytes).unwrap();
    let root = ValueRef::root(&arena);
    assert!(root.compare_by_identity());
    assert_eq!(root.class_name(), Some(&b"H2"[..]));
    assert_eq!(dump(&arena), bytes);

    for identity_first in [false, true] {
        let mut built = Arena::builder();
        let hash = built.push_hash(&[], None).unwrap();
        built.set_root(hash);
        if identity_first {
            assert!(built.set_compare_by_identity(hash));
            assert_eq!(dump(&built), b"\x04\x08C:\x09Hash{\x00");
            assert!(built.set_user_class(hash, b"H2".to_vec()));
        } else {
            assert!(built.set_user_class(hash, b"H2".to_vec()));
            assert!(!ValueRef::root(&built).compare_by_identity());
            assert!(built.set_compare_by_identity(hash));
        }
        assert_eq!(dump(&built), bytes);
        assert!(built.clear_user_class(hash));
        assert_eq!(dump(&built), b"\x04\x08{\x00");
    }

    let mut other = Arena::builder();
    let array = other.push_array(&[]).unwrap();
    assert!(!other.set_compare_by_identity(array));
}

#[cfg(feature = "serde")]
#[test]
fn an_identity_hash_subclass_goes_through_the_envelope() {
    let bytes = b"\x04\x08C:\x07H2C:\x09Hash{\x00";
    let json = serde_json::to_string(&load(bytes).unwrap()).unwrap();
    let back: Arena<'static> = serde_json::from_str(&json).unwrap();
    assert_eq!(dump(&back), bytes);

    let wrong = r#"{"__type":"array","__class":"A","__flags":["user_class","identity"],"__value":[]}"#;
    assert!(serde_json::from_str::<Arena<'static>>(wrong).is_err());
}

#[test]
fn wrappers_ruby_writes_with_nothing_in_them_are_kept() {
    // 1.8: a `marshal_dump` array subclass that had instance variables.
    round_trips(b"\x04\x08IU:\x09UArri\x06\x00");
    // 1.9: a binary symbol, and a link to it.
    round_trips(b"\x04\x08[\x07I:\x07\xff\xfe\x00;\x00");
}

#[test]
fn an_encoding_ivar_with_an_unexpected_value_is_kept_as_it_is() {
    round_trips(b"\x04\x08I\"\x06a\x06:\x06Ei\x06");
    round_trips(b"\x04\x08I\"\x06a\x06:\x0dencodingi\x06");
}

/// Ruby before 3.4 reads a `.` only when a digit follows it: `5230.` ends at the point, so the tail after it is not
/// read. Ruby 3.4 reads on through the point, as `strtod` does.
#[test]
fn a_point_without_a_digit_ends_the_number_before_ruby_3_4() {
    let read = |text: &[u8], version| {
        let mut arena = Arena::builder_for(version);
        let float = arena.push_float(text.to_vec());
        ValueRef::new(&arena, float).as_f64().unwrap().to_bits()
    };
    let text = b"5230.\0\xa8\xd3";
    for version in [
        RubyVersion::V1_9_2,
        RubyVersion::V1_9_3,
        RubyVersion::V2_7,
        RubyVersion::V3_3,
    ] {
        assert_eq!(read(text, version), 5230f64.to_bits(), "{version:?}");
    }
    for version in [RubyVersion::V3_4, RubyVersion::V4_0] {
        assert_eq!(read(text, version), 0x40b4_6e00_0000_a8d3, "{version:?}");
    }
    assert_eq!(read(b"1.E2", RubyVersion::V2_7), 1f64.to_bits());
    assert_eq!(read(b"1.E2", RubyVersion::V3_4), 100f64.to_bits());
}

/// Ruby 1.9 does arithmetic on an overflowed infinity when a tail follows, and gets a NaN (negative, as x86 makes
/// it); Ruby 2.7 and later keep the infinity.
#[test]
fn a_tail_on_an_infinite_text_is_nan_on_ruby_1_9() {
    let read = |version| {
        let mut arena = Arena::builder_for(version);
        let float = arena.push_float(b"+398E488\0\x6e\xbb".to_vec());
        ValueRef::new(&arena, float).as_f64().unwrap().to_bits()
    };
    for version in [RubyVersion::V1_9_2, RubyVersion::V1_9_3] {
        assert_eq!(read(version), 0xfff8_0000_0000_0000, "{version:?}");
    }
    for version in [
        RubyVersion::V2_7,
        RubyVersion::V3_3,
        RubyVersion::V3_4,
        RubyVersion::V4_0,
    ] {
        assert_eq!(read(version), f64::INFINITY.to_bits(), "{version:?}");
    }
}

/// A loaded float with a tail keeps the text it came with, so Ruby 1.8's `1e+017` dumps as it was read, though it
/// reads as `1e17` and the 17-digit text would be `1e+17`.
#[test]
fn a_loaded_float_with_a_tail_dumps_its_own_text() {
    let bytes = b"\x04\x08f\x0d1e+017\x00\xa0";
    let arena = load_as(bytes, RubyVersion::V1_8_7).unwrap();
    assert_eq!(ValueRef::root(&arena).as_f64(), Some(1e17));
    assert_eq!(dump(&arena), bytes);
}

#[test]
fn repeated_encoding_ivars_use_the_last_one_and_clear_stale_custom_names() {
    let binary = load(b"\x04\x08I\"\x06a\x07:\x06ET:\x0dencoding\"\x0fASCII-8BIT").unwrap();
    assert_eq!(ValueRef::root(&binary).kind(), marshal_rs::Kind::Bytes);

    let regexp = load(b"\x04\x08I/\x06a\x00\x07:\x0dencoding\"\x0aBogus:\x06ET").unwrap();
    let view = ValueRef::root(&regexp);
    assert_eq!(view.encoding_id(), Some(marshal_rs::ENCODING_UTF_8));
    assert_eq!(regexp.custom_encoding_of(regexp.root()), None);

    let custom = load(b"\x04\x08I/\x06a\x00\x07:\x0dencoding\"\x0aBogus:\x0dencoding\"\x0aOther").unwrap();
    let custom_view = ValueRef::root(&custom);
    assert_eq!(custom_view.encoding_id(), Some(marshal_rs::ENCODING_CUSTOM));
    assert_eq!(custom.custom_encoding_of(custom.root()), Some(&b"Other"[..]));
}

#[test]
fn convert_to_rewrites_1_8_and_untagged_regexps() {
    use marshal_rs::{ENCODING_ASCII_8BIT, ENCODING_CUSTOM, ENCODING_US_ASCII};

    // 1.8 EUC-JP and SJIS kcodes -> 2.7 named encodings with FIXED_ENCODING.
    let mut euc = load_as(b"\x04\x08/\x06a\x20", RubyVersion::V1_8_7).unwrap();
    euc.convert_to(RubyVersion::V2_7, None).unwrap();
    assert_eq!(ValueRef::root(&euc).encoding_name(), Some(&b"EUC-JP"[..]));
    assert_eq!(ValueRef::root(&euc).as_regexp().map(|(_, opts)| opts), Some(0x10));

    let mut sjis = load_as(b"\x04\x08/\x06a\x30", RubyVersion::V1_8_7).unwrap();
    sjis.convert_to(RubyVersion::V2_7, None).unwrap();
    assert_eq!(ValueRef::root(&sjis).encoding_name(), Some(&b"Windows-31J"[..]));
    assert_eq!(ValueRef::root(&sjis).as_regexp().map(|(_, opts)| opts), Some(0x10));

    // 1.8 KCODE_NONE (/n): ASCII without high escapes -> US-ASCII; with \x80 / \200 -> ASCII-8BIT + FIXED;
    // escaped `\\x80` or trailing `\` is not a high escape -> US-ASCII.
    for (source, expected_enc, expected_opts) in [
        (b"abc".as_slice(), ENCODING_US_ASCII, 0x20),
        (b"\\\\x80".as_slice(), ENCODING_US_ASCII, 0x20),
        (b"a\\".as_slice(), ENCODING_US_ASCII, 0x20),
        (b"\\x80".as_slice(), ENCODING_ASCII_8BIT, 0x30),
        (b"\\200".as_slice(), ENCODING_ASCII_8BIT, 0x30),
    ] {
        let mut raw = Vec::from(&b"\x04\x08/"[..]);
        raw.push((source.len() as u8) + 5);
        raw.extend_from_slice(source);
        raw.push(0x10);
        let mut arena = load_as(&raw, RubyVersion::V1_8_7).unwrap();
        arena.convert_to(RubyVersion::V2_7, None).unwrap();
        let view = ValueRef::root(&arena);
        assert_eq!(view.encoding_id(), Some(expected_enc), "{source:?}");
        assert_eq!(
            view.as_regexp().map(|(_, opts)| opts),
            Some(expected_opts),
            "{source:?}"
        );
    }

    // Shift_JIS regexp -> 1.8 KCODE_SJIS (0x30).
    let mut arena = Arena::builder_for(RubyVersion::V2_7);
    let re = arena.push_regexp(b"a".to_vec(), 0x10);
    assert!(arena.set_encoding_name(re, b"Shift_JIS"));
    arena.set_root(re);
    arena.convert_to(RubyVersion::V1_8_7, None).unwrap();
    assert_eq!(ValueRef::root(&arena).encoding_id(), Some(ENCODING_ASCII_8BIT));
    assert_eq!(ValueRef::root(&arena).as_regexp().map(|(_, opts)| opts), Some(0x30));

    // Non-ASCII untagged regexp -> 3.3 with custom `untagged` encoding.
    let mut untagged = load_as(b"\x04\x08/\x07\xc3\xa9\x00", RubyVersion::V2_7).unwrap();
    untagged.convert_to(RubyVersion::V3_3, Some(b"CustomEnc")).unwrap();
    let view = ValueRef::root(&untagged);
    assert_eq!(view.encoding_id(), Some(ENCODING_CUSTOM));
    assert_eq!(view.encoding_name(), Some(&b"CustomEnc"[..]));
    assert_eq!(view.as_regexp().map(|(_, opts)| opts), Some(0x10));
}

#[test]
#[allow(clippy::similar_names)]
fn convert_to_rewrites_symbols_ivars_and_old_modules() {
    use marshal_rs::{ENCODING_ASCII_8BIT, ENCODING_CUSTOM};

    let mut arena = Arena::builder_for(RubyVersion::V1_9_3);
    let sym_val = arena.push_symbol(b"\xff\xfe".to_vec());
    let t = arena.push_bool(true);

    // Unreachable node with an extra ivar stays untouched by drop_unwritten_ivars.
    let orphan = arena.push_user_marshal(b"Orphan".to_vec(), t).unwrap();
    assert!(arena.push_extra_ivar(orphan, b"E", t));

    // `data` wrapper with K ivar, and `user_marshal` wrapper with E ivar.
    let ud_wrapper = arena.push_data(b"Wrap".to_vec(), sym_val).unwrap();
    assert!(arena.push_extra_ivar(ud_wrapper, b"K", t));

    let um_wrapper = arena.push_user_marshal(b"WrapM".to_vec(), sym_val).unwrap();
    assert!(arena.push_extra_ivar(um_wrapper, b"E", t));

    let root = arena.push_array(&[sym_val, ud_wrapper, um_wrapper]).unwrap();
    arena.set_root(root);

    // Convert to 2.7 with custom untagged symbol encoding: symbol gets CustomEnc, ud_wrapper keeps K, um_wrapper drops E.
    arena.convert_to(RubyVersion::V2_7, Some(b"CustomEnc")).unwrap();
    assert_eq!(ValueRef::new(&arena, sym_val).encoding_id(), Some(ENCODING_CUSTOM));
    assert_eq!(ValueRef::new(&arena, sym_val).encoding_name(), Some(&b"CustomEnc"[..]));
    let ud_ivars: Vec<&[u8]> = ValueRef::new(&arena, ud_wrapper)
        .extra_ivars()
        .map(|(k, _)| k)
        .collect();
    assert_eq!(ud_ivars, [b"K"]);
    assert_eq!(ValueRef::new(&arena, um_wrapper).extra_ivars().count(), 0);
    assert_eq!(ValueRef::new(&arena, orphan).extra_ivars().count(), 1);

    // Convert to 1.8.7: sym_custom is cleared, ud_wrapper drops K.
    arena.convert_to(RubyVersion::V1_8_7, None).unwrap();
    assert_eq!(ValueRef::new(&arena, sym_val).encoding_id(), Some(ENCODING_ASCII_8BIT));
    assert_eq!(ValueRef::new(&arena, sym_val).encoding_name(), Some(&b"ASCII-8BIT"[..]));
    assert_eq!(ValueRef::new(&arena, ud_wrapper).extra_ivars().count(), 0);

    // Wrapper in 1.9.3 keeps E and drops K.
    let mut a19 = Arena::builder_for(RubyVersion::V2_7);
    let t19 = a19.push_bool(true);
    let w19 = a19.push_user_marshal(b"Wrap".to_vec(), t19).unwrap();
    assert!(a19.push_extra_ivar(w19, b"K", t19));
    assert!(a19.push_extra_ivar(w19, b"E", t19));
    a19.set_root(w19);
    a19.convert_to(RubyVersion::V1_9_3, None).unwrap();
    let w19_ivars: Vec<&[u8]> = ValueRef::root(&a19).extra_ivars().map(|(k, _)| k).collect();
    assert_eq!(w19_ivars, [b"E"]);

    // OLD_MODULE with E ivar loaded in 1.9.3 drops E when converted to 2.7.
    let mut old_mod = load_as(b"\x04\x08IM\x09OldM\x06:\x06ET", RubyVersion::V1_9_3).unwrap();
    assert_eq!(ValueRef::root(&old_mod).extra_ivars().count(), 1);
    old_mod.convert_to(RubyVersion::V2_7, None).unwrap();
    assert_eq!(ValueRef::root(&old_mod).extra_ivars().count(), 0);
}

#[test]
fn convert_error_formats_value_and_reason() {
    let mut arena = Arena::builder_for(RubyVersion::V2_7);
    let val = arena.push_symbol(Vec::new());
    arena.set_root(val);
    let err = arena.convert_to(RubyVersion::V1_8_7, None).unwrap_err();
    let formatted = format!("{err}");
    assert!(formatted.contains("cannot be converted"), "{formatted}");
    assert!(formatted.contains(err.reason), "{formatted}");
}

/// Every `encoding` string in a symbol's wrapper takes an object-link slot, not only the one that wins, and so does
/// the string of a wrapper on a symbol link.
#[test]
fn every_encoding_name_in_a_symbol_wrapper_takes_a_link_slot() {
    let twice = b"\x04\x08[\x07I:\x06a\x07:\x0dencoding\"\x0aUTF-8:\x0dencoding\"\x0eShift_JIS@\x06";
    for arena in [load(twice).unwrap(), load_as(twice, RubyVersion::V4_0).unwrap()] {
        let link = ValueRef::root(&arena).array().nth(1).unwrap();
        assert_eq!(link.as_bytes(), Some(b"UTF-8".as_slice()));
    }

    let on_link = b"\x04\x08[\x08:\x06aI;\x00\x06:\x0dencoding\"\x0aUTF-8@\x06";
    let arena = load(on_link).unwrap();
    let link = ValueRef::root(&arena).array().nth(2).unwrap();
    assert_eq!(link.as_bytes(), Some(b"UTF-8".as_slice()));
}

#[test]
fn a_versioned_builder_refuses_object_ivars_the_version_cannot_load() {
    let mut arena = Arena::builder_for(RubyVersion::V4_0);
    let yes = arena.push_bool(true);
    for name in [b"E".as_slice(), b"encoding", b"K"] {
        assert!(arena.push_object(b"Foo".to_vec(), &[(name.to_vec(), yes)]).is_none());
    }
    assert!(arena.push_object(b"Foo".to_vec(), &[(b"@a".to_vec(), yes)]).is_some());
    // A struct's members are not instance variables.
    assert!(arena.push_struct(b"Foo".to_vec(), &[(b"E".to_vec(), yes)]).is_some());
}

#[test]
fn a_versioned_builder_refuses_symbol_bytes_its_encoding_does_not_have() {
    let e_acute = "é".as_bytes();
    for version in [RubyVersion::V1_9_2, RubyVersion::V2_7, RubyVersion::V4_0] {
        let mut arena = Arena::builder_for(version);
        // Ruby 2.7 takes any bytes in US-ASCII.
        let takes = version == RubyVersion::V2_7;
        assert_eq!(
            arena
                .push_symbol_with_encoding_name(e_acute.to_vec(), b"US-ASCII")
                .is_some(),
            takes
        );
        assert!(
            arena
                .push_symbol_with_encoding(vec![0xff], marshal_rs::ENCODING_UTF_8)
                .is_none()
        );
        let symbol = arena.push_symbol(e_acute.to_vec());
        assert_eq!(arena.set_encoding_name(symbol, b"US-ASCII"), takes);
        assert_eq!(arena.set_encoding(symbol, marshal_rs::ENCODING_US_ASCII), takes);
        arena.set_root(symbol);
        load_as(&dump(&arena), version).expect("a refusal leaves the symbol loadable");
    }
    // Ruby 1.8 has no encodings to check, and an unversioned arena follows no Ruby.
    for mut arena in [Arena::builder(), Arena::builder_for(RubyVersion::V1_8_7)] {
        assert!(
            arena
                .push_symbol_with_encoding_name(e_acute.to_vec(), b"US-ASCII")
                .is_some()
        );
    }
}

#[test]
fn the_last_encoding_ivar_wins_over_an_earlier_custom_one() {
    // `I"" 2 :encoding "zz" ; 0 "yy"`, then the same with `:E true` last.
    let custom = b"\x04\x08I\"\x00\x07:\x0dencoding\"\x07zz;\x00\"\x07yy";
    let utf8 = b"\x04\x08I\"\x00\x07:\x0dencoding\"\x07zz:\x06ET";
    for (bytes, name) in [(&custom[..], &b"yy"[..]), (&utf8[..], &b"UTF-8"[..])] {
        let arena = load(bytes).unwrap();
        let value = marshal_rs::ValueRef::root(&arena);
        assert_eq!(value.encoding_name(), Some(name));
        assert_eq!(arena.custom_encoding_of(value.id()), (name == b"yy").then_some(name));
    }
}

#[test]
fn ruby_1_9_takes_more_lead_bytes_in_the_big5_extensions() {
    for (version, takes) in [(RubyVersion::V1_9_3, true), (RubyVersion::V2_7, false)] {
        let mut arena = Arena::builder_for(version);
        for name in [&b"Big5-HKSCS"[..], b"Big5-UAO", b"CP951"] {
            assert_eq!(
                arena.push_symbol_with_encoding_name(vec![0x88, b'm'], name).is_some(),
                takes
            );
        }
        assert!(
            arena
                .push_symbol_with_encoding_name(vec![0x88, b'm'], b"Big5")
                .is_none()
        );
    }
}

#[test]
fn version_names_round_trip_and_unknown_names_are_refused() {
    for version in RubyVersion::ALL {
        assert_eq!(RubyVersion::from_name(version.name()), Some(version));
    }
    assert_eq!(RubyVersion::from_name("4.1"), None);
    assert_eq!(RubyVersion::from_name(""), None);
}
