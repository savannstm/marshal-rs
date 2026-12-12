//! How each Ruby in `RUBIES` writes, loads and round-trips floats, against marshal-rs. The Ruby side is
//! `tests/ruby_floats/floats.rb`, which prints the doubles it is given and what it writes and reads for them; the
//! tests take the doubles from Ruby's output, so they need no generator here. Without `RUBIES` they do nothing.
//!
//!   RUBIES=<ruby>;<ruby>;... cargo test --test `ruby_floats`
//!
//! Use `RUBIES` as in `ruby_matrix.rs`: every interpreter to compare, separated by `:` (`;` on Windows).
#![cfg(feature = "alloc")]

use marshal_rs::{Arena, RubyVersion, ValueRef, dump, load_as};
use std::fmt::Write as _;
use std::{path::PathBuf, process::Command};

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/ruby_floats/floats.rb");
const SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

struct Ruby {
    name: String,
    path: PathBuf,
    version: RubyVersion,
    /// Built for Windows with MSVCRT, whose `printf` writes exponents of three digits.
    msvcrt: bool,
}

/// The Ruby version a `ruby -v` banner names, as marshal-rs follows it. Every 1.8.x and 1.9.x patch release takes
/// the conventions of the first one listed for it.
fn version_of(banner: &str) -> Option<RubyVersion> {
    // `1.9.2p330`: the patch level is not part of the version.
    let number = banner
        .strip_prefix("ruby ")?
        .split_whitespace()
        .next()?
        .split('p')
        .next()?;
    Some(match number {
        "1.8.1" => RubyVersion::V1_8_1,
        n if n.starts_with("1.8.") => RubyVersion::V1_8_7,
        "1.9.2" => RubyVersion::V1_9_2,
        n if n.starts_with("1.9.") => RubyVersion::V1_9_3,
        n if n.starts_with("2.7.") => RubyVersion::V2_7,
        n if n.starts_with("3.3.") => RubyVersion::V3_3,
        n if n.starts_with("3.4.") => RubyVersion::V3_4,
        n if n.starts_with("4.") => RubyVersion::V4_0,
        _ => return None,
    })
}

fn rubies() -> Vec<Ruby> {
    let Ok(list) = std::env::var("RUBIES") else {
        return Vec::new();
    };
    list.split(SEPARATOR)
        .filter(|path| !path.is_empty())
        .map(|path| {
            let output = Command::new(path)
                .arg("-v")
                .output()
                .expect("run the Ruby named in RUBIES");
            let banner = String::from_utf8_lossy(&output.stdout).into_owned();
            let version = version_of(&banner).unwrap_or_else(|| panic!("{path}: unknown Ruby {banner:?}"));
            Ruby {
                name: banner.split_whitespace().take(2).collect::<Vec<_>>().join(" "),
                path: PathBuf::from(path),
                version,
                msvcrt: (banner.contains("mingw") || banner.contains("mswin")) && version <= RubyVersion::V1_9_2,
            }
        })
        .collect()
}

fn run_script(ruby: &Ruby, args: &[&str]) -> String {
    let output = Command::new(&ruby.path)
        .arg(SCRIPT)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("{}: {error}", ruby.name));
    assert!(
        output.status.success(),
        "{}: {}",
        ruby.name,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the script prints ASCII")
}

/// One double Ruby printed, with the Marshal dump it wrote for it.
struct Written {
    bits: u64,
    dump: Vec<u8>,
}

fn written(ruby: &Ruby) -> Vec<Written> {
    run_script(ruby, &["dump"])
        .lines()
        .map(|line| {
            let (bits, dump) = line.split_once(' ').expect("`<bits> <dump>`");
            Written {
                bits: u64::from_str_radix(bits, 16).expect("hex bits"),
                dump: from_hex(dump),
            }
        })
        .collect()
}

fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex byte"))
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            write!(out, "{byte:02x}").unwrap();
            out
        })
}

/// Whether two doubles are the same number: equal, or both NaN (the bits of a NaN are not part of the value).
#[allow(
    clippy::float_cmp,
    reason = "The test requires exact round trips, including special float values."
)]
fn same_float(a: f64, b: f64) -> bool {
    a == b || (a.is_nan() && b.is_nan())
}

/// What Ruby writes for each double is what marshal-rs writes for that version.
#[test]
fn every_ruby_writes_floats_as_marshal_rs_does() {
    for ruby in rubies() {
        if ruby.msvcrt {
            // The C runtime's `printf` rounds 17-digit text wrongly in this build, so its floats are not the ones
            // marshal-rs writes.
            eprintln!("{}: floats are not compared, its printf rounds them wrongly", ruby.name);
            continue;
        }
        let mut problems = Vec::new();
        for Written { bits, dump: expected } in written(&ruby) {
            let mut arena = Arena::builder_for(ruby.version);
            let float = arena.push_f64(f64::from_bits(bits));
            assert!(arena.set_root(float));
            let got = dump(&arena);
            if got != expected {
                problems.push(format!(
                    "{bits:016x}: marshal-rs writes {} but {} writes {}",
                    to_hex(&got),
                    ruby.name,
                    to_hex(&expected)
                ));
            }
        }
        assert!(
            problems.is_empty(),
            "{} differs:\n{}",
            ruby.name,
            problems[..problems.len().min(10)].join("\n")
        );
    }
}

/// Each dump Ruby wrote loads to the double it was written from, and dumps back to the same bytes.
#[test]
fn every_ruby_dump_loads_and_dumps_back_as_it_was() {
    for ruby in rubies() {
        let mut problems = Vec::new();
        for Written { bits, dump: bytes } in written(&ruby) {
            match load_as(&bytes, ruby.version) {
                Ok(arena) => {
                    let loaded = ValueRef::root(&arena).as_f64();
                    if !loaded.is_some_and(|value| same_float(value, f64::from_bits(bits))) {
                        problems.push(format!("{}: loads {loaded:?}, not {bits:016x}", to_hex(&bytes)));
                    }
                    if dump(&arena) != bytes {
                        problems.push(format!("{}: dumps back differently", to_hex(&bytes)));
                    }
                }
                Err(error) => problems.push(format!("{}: {error}", to_hex(&bytes))),
            }
        }
        assert!(
            problems.is_empty(),
            "{} differs:\n{}",
            ruby.name,
            problems[..problems.len().min(10)].join("\n")
        );
    }
}

/// Each Ruby loads the dumps marshal-rs writes for the same doubles exactly as it loads its own.
#[test]
fn every_ruby_loads_what_marshal_rs_writes_as_it_loads_its_own() {
    for (index, ruby) in rubies().iter().enumerate() {
        let doubles: Vec<f64> = written(ruby)
            .iter()
            .map(|written| f64::from_bits(written.bits))
            .collect();
        let mut ours = String::new();
        let mut own = String::new();
        for &value in &doubles {
            let mut arena = Arena::builder_for(ruby.version);
            let float = arena.push_f64(value);
            assert!(arena.set_root(float));
            ours.push_str(&to_hex(&dump(&arena)));
            ours.push('\n');
        }
        for Written { dump: bytes, .. } in written(ruby) {
            own.push_str(&to_hex(&bytes));
            own.push('\n');
        }
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let ours_path = dir.join(format!("ruby-floats-{index}-ours.hex"));
        let own_path = dir.join(format!("ruby-floats-{index}-own.hex"));
        std::fs::write(&ours_path, ours).expect("write marshal-rs's dumps");
        std::fs::write(&own_path, own).expect("write the Ruby's dumps");

        let loaded_ours = run_script(ruby, &["load", ours_path.to_str().expect("UTF-8 path")]);
        let loaded_own = run_script(ruby, &["load", own_path.to_str().expect("UTF-8 path")]);
        let ours_lines: Vec<&str> = loaded_ours.lines().collect();
        let own_lines: Vec<&str> = loaded_own.lines().collect();
        assert_eq!(ours_lines.len(), doubles.len(), "{}: one line per dump", ruby.name);
        assert_eq!(own_lines.len(), doubles.len(), "{}: one line per dump", ruby.name);

        let mut problems = Vec::new();
        for (index, &value) in doubles.iter().enumerate() {
            // Ruby may read its own dump wrongly (1.8.1 on the MinGW build loses the tail of some doubles, as
            // `docs/ruby-versions.md` records). That is not a difference to report: only a difference between how Ruby
            // reads our bytes and its own is.
            if ours_lines[index] != own_lines[index] {
                problems.push(format!(
                    "{:016x}: {} loads ours as {} and its own as {}",
                    value.to_bits(),
                    ruby.name,
                    ours_lines[index],
                    own_lines[index]
                ));
            }
            if let Some(bits) = own_lines[index].strip_prefix("ok ") {
                let read = f64::from_bits(u64::from_str_radix(bits, 16).expect("hex bits"));
                if !same_float(read, value) {
                    eprintln!("{}: reads its own {:016x} as {read:?}", ruby.name, value.to_bits());
                }
            }
        }
        assert!(
            problems.is_empty(),
            "{} differs:\n{}",
            ruby.name,
            problems[..problems.len().min(10)].join("\n")
        );
    }
}

/// Hexadecimal float text, which no Ruby writes but 1.9 and later read, each in its own way.
#[test]
fn every_ruby_reads_hex_float_text_as_marshal_rs_does() {
    const TEXTS: &[&str] = &[
        "0x",
        "0x.",
        "0x.8",
        "0x1",
        "-0x1A",
        "0x000",
        "0x1.",
        "0x1.8",
        "0X3333.30",
        "0x1.8p3",
        "0x1.p3",
        "0x.8p1",
        "-0x10p-4",
        "0xp1",
        "0x1p",
        "0x1p+",
        "0x0.0001p20",
        "0x00.00ffp8",
        "0x1p1023",
        "0x1p1024",
        "0x1p-1074",
        "0x1p-1075",
        "0x1.8p-1075",
        "0x1.fffffffffffff8p0",
        "0x123456789abcdef0123.456789p-3",
        "0x1p99999999999999999999",
        "0x1p-99999999999999999999",
    ];
    // `f`, then the length as Marshal writes a small count.
    let dumps: Vec<Vec<u8>> = TEXTS
        .iter()
        .map(|text| {
            let len = u8::try_from(text.len() + 5).expect("a short text");
            [&[4, 8, b'f', len][..], text.as_bytes()].concat()
        })
        .collect();
    for (index, ruby) in rubies().iter().enumerate() {
        if ruby.version < RubyVersion::V1_9_2 {
            continue;
        }
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ruby-floats-{index}-hex.hex"));
        let lines: String = dumps.iter().map(|dump| to_hex(dump) + "\n").collect();
        std::fs::write(&path, lines).expect("write the dumps");
        let loaded = run_script(ruby, &["load", path.to_str().expect("UTF-8 path")]);
        assert_eq!(loaded.lines().count(), TEXTS.len(), "{}: one line per dump", ruby.name);

        let mut problems = Vec::new();
        for ((text, bytes), line) in TEXTS.iter().zip(&dumps).zip(loaded.lines()) {
            let theirs = line
                .strip_prefix("ok ")
                .map(|bits| f64::from_bits(u64::from_str_radix(bits, 16).expect("hex bits")));
            let ours = load_as(bytes, ruby.version)
                .ok()
                .and_then(|arena| ValueRef::root(&arena).as_f64());
            // The `ldexp` of the old Windows builds rounds this subnormal down to zero.
            if cfg!(windows) && ruby.version <= RubyVersion::V1_9_3 && *text == "0x1.8p-1075" {
                continue;
            }
            if theirs.map(f64::to_bits) != ours.map(f64::to_bits) {
                problems.push(format!("{text}: Ruby reads {line}, marshal-rs {ours:?}"));
            }
        }
        assert!(problems.is_empty(), "{} differs:\n{}", ruby.name, problems.join("\n"));
    }
}
