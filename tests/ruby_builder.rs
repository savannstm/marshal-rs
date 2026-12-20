#![cfg(all(feature = "alloc", not(miri)))]

use marshal_rs::{Arena, RubyVersion, dump};
use std::{fmt::Write as _, fs, path::PathBuf, process::Command};

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/ruby_builder/load.rb");
const SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

struct Ruby {
    name: String,
    path: PathBuf,
    version: RubyVersion,
}

/// The Ruby version a `ruby -v` banner names, as marshal-rs follows it.
fn version_of(banner: &str) -> Option<RubyVersion> {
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
            Ruby {
                name: banner.split_whitespace().take(2).collect::<Vec<_>>().join(" "),
                path: PathBuf::from(path),
                version: version_of(&banner).unwrap_or_else(|| panic!("{path}: unknown Ruby {banner:?}")),
            }
        })
        .collect()
}

/// Whether `ruby` loads each of `streams`.
fn loads(ruby: &Ruby, label: &str, streams: &[Vec<u8>]) -> Vec<bool> {
    let mut text = String::new();
    for stream in streams {
        for byte in stream {
            write!(text, "{byte:02x}").unwrap();
        }
        text.push('\n');
    }
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let file = dir.join(format!("ruby-builder-{label}-{}.txt", ruby.name.replace(' ', "-")));
    fs::write(&file, text).expect("write the dumps for Ruby");
    let output = Command::new(&ruby.path)
        .arg(SCRIPT)
        .arg(&file)
        .output()
        .unwrap_or_else(|error| panic!("{}: {error}", ruby.name));
    assert!(
        output.status.success(),
        "{}: {}",
        ruby.name,
        String::from_utf8_lossy(&output.stderr)
    );
    let answers: Vec<bool> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line == "ok")
        .collect();
    assert_eq!(answers.len(), streams.len(), "{}: one answer per dump", ruby.name);
    answers
}

fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// `I c "A"` with the one instance variable `encoding` holding "UTF-8".
const CLASS_ENCODING: &str = "04 08 49 63 06 41 06 3a 0d 656e636f64696e67 22 0a 5554462d38";
/// An object of class `A` whose `encoding` instance variable holds a symbol, nil, and "UTF-8".
const OBJECT_ENCODING_SYMBOL: &str = "04 08 6f 3a 06 41 06 3a 0d 656e636f64696e67 3a 06 78";
const OBJECT_ENCODING_NIL: &str = "04 08 6f 3a 06 41 06 3a 0d 656e636f64696e67 30";
const OBJECT_ENCODING_STRING: &str = "04 08 6f 3a 06 41 06 3a 0d 656e636f64696e67 22 0a 5554462d38";
/// `I c "A"` with `encoding` holding a `B._dump` value, whose `_load` returns "UTF-8".
const CLASS_ENCODING_DUMPED: &str = "04 08 49 63 06 41 06 3a 0d 656e636f64696e67 75 3a 06 42 0a 5554462d38";

struct Case {
    name: &'static str,
    /// The stream Ruby gets for what the case builds, as the builder would dump it if it took every step.
    raw: &'static str,
    /// The dump of what the builder makes, or `None` where it refuses a step.
    build: fn(RubyVersion) -> Option<Vec<u8>>,
    /// Where the builder refuses what some Ruby takes, on purpose: `Some(why)`.
    stricter: Option<&'static str>,
}

fn finish(mut arena: Arena<'static>, root: u32) -> Vec<u8> {
    assert!(arena.set_root(root));
    dump(&arena)
}

fn class_encoding_once(version: RubyVersion) -> Option<Vec<u8>> {
    let mut arena = Arena::builder_for(version);
    let class = arena.push_class(b"A".to_vec())?;
    let name = arena.push_bytes(b"UTF-8".to_vec());
    arena.push_extra_ivar(class, b"encoding", name).then_some(())?;
    Some(finish(arena, class))
}

/// A second `encoding` replaces the first, as setting an instance variable twice does.
fn class_encoding_twice(version: RubyVersion) -> Option<Vec<u8>> {
    let mut arena = Arena::builder_for(version);
    let class = arena.push_class(b"A".to_vec())?;
    let first = arena.push_bytes(b"Shift_JIS".to_vec());
    let second = arena.push_bytes(b"UTF-8".to_vec());
    arena.push_extra_ivar(class, b"encoding", first).then_some(())?;
    arena.push_extra_ivar(class, b"encoding", second).then_some(())?;
    Some(finish(arena, class))
}

fn object_with_encoding(arena: &mut Arena<'static>) -> Option<u32> {
    let name = arena.push_bytes(b"UTF-8".to_vec());
    arena.push_object(b"A".to_vec(), &[(b"encoding".to_vec(), name)])
}

fn object_encoding_string(version: RubyVersion) -> Option<Vec<u8>> {
    let mut arena = Arena::builder_for(version);
    let object = object_with_encoding(&mut arena)?;
    Some(finish(arena, object))
}

fn object_encoding_set_to_a_symbol(version: RubyVersion) -> Option<Vec<u8>> {
    let mut arena = Arena::builder_for(version);
    let object = object_with_encoding(&mut arena)?;
    arena.set_member_symbol(object, b"encoding", b"x".to_vec())?;
    Some(finish(arena, object))
}

fn object_encoding_set_to_nil(version: RubyVersion) -> Option<Vec<u8>> {
    let mut arena = Arena::builder_for(version);
    let object = object_with_encoding(&mut arena)?;
    let nil = arena.push_nil();
    arena.set_member_value(object, b"encoding", nil)?;
    Some(finish(arena, object))
}

fn class_encoding_dumped(version: RubyVersion) -> Option<Vec<u8>> {
    let mut arena = Arena::builder_for(version);
    let class = arena.push_class(b"A".to_vec())?;
    let name = arena.push_bytes(b"UTF-8".to_vec());
    assert!(arena.set_user_defined(name, b"B".to_vec()));
    arena.push_extra_ivar(class, b"encoding", name).then_some(())?;
    Some(finish(arena, class))
}

/// What the builder refuses, against what real Ruby loads. A dump the builder makes must load in Ruby. A step the
/// builder refuses must be one Ruby refuses too, unless the case says why the builder is stricter.
#[test]
fn the_builder_refuses_what_ruby_refuses_and_dumps_what_ruby_loads() {
    let cases = [
        Case {
            name: "a class reference's encoding",
            raw: CLASS_ENCODING,
            build: class_encoding_once,
            stricter: None,
        },
        Case {
            name: "a class reference's encoding given twice",
            raw: CLASS_ENCODING,
            build: class_encoding_twice,
            stricter: None,
        },
        Case {
            name: "an object's encoding string",
            raw: OBJECT_ENCODING_STRING,
            build: object_encoding_string,
            stricter: None,
        },
        Case {
            name: "an object's encoding set to a symbol",
            raw: OBJECT_ENCODING_SYMBOL,
            build: object_encoding_set_to_a_symbol,
            stricter: None,
        },
        Case {
            name: "an object's encoding set to nil",
            raw: OBJECT_ENCODING_NIL,
            build: object_encoding_set_to_nil,
            stricter: None,
        },
        Case {
            name: "a class reference's encoding from a `_dump` value",
            raw: CLASS_ENCODING_DUMPED,
            build: class_encoding_dumped,
            stricter: Some(
                "a `_dump` value that cycles back into its own instance variables dumps as nil, which no Ruby takes as \
                 an encoding name, and a later edit can close that cycle, so the builder refuses every such value",
            ),
        },
    ];

    let rubies = rubies();
    if rubies.is_empty() {
        let skip = std::env::var("MARSHAL_SKIP_RUBIES")
            .is_ok_and(|list| list.split(',').any(|item| matches!(item.trim(), "matrix" | "all")));
        assert!(
            skip,
            "RUBIES names no interpreter: set it, or list `matrix` in MARSHAL_SKIP_RUBIES"
        );
        eprintln!("the builder differential test is skipped: MARSHAL_SKIP_RUBIES lists it");
        return;
    }

    let mut problems = Vec::new();
    for ruby in &rubies {
        let raw: Vec<Vec<u8>> = cases.iter().map(|case| hex(case.raw)).collect();
        let ruby_takes_raw = loads(ruby, "raw", &raw);
        let built: Vec<Option<Vec<u8>>> = cases.iter().map(|case| (case.build)(ruby.version)).collect();
        let dumps: Vec<Vec<u8>> = built.iter().flatten().cloned().collect();
        let mut ruby_takes_dump = loads(ruby, "built", &dumps).into_iter();
        for ((case, takes_raw), built) in cases.iter().zip(ruby_takes_raw).zip(&built) {
            match built {
                Some(_) if !ruby_takes_dump.next().unwrap() => problems.push(format!(
                    "{}: {}: the builder dumps what this Ruby refuses",
                    ruby.name, case.name
                )),
                None if takes_raw && case.stricter.is_none() => problems.push(format!(
                    "{}: {}: the builder refuses what this Ruby takes",
                    ruby.name, case.name
                )),
                _ => {}
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
