//! Real Ruby 4 against marshal-rs, on fuzzing inputs. Every file in `MARSHAL_RUBY_CORPUS` (default: `fuzz/seeds`) is
//! read every way it can be: as a Marshal stream with `load_as` for 4.0, and with `load` followed by
//! `convert_to(V4_0)`; as JSON or CBOR through the serde envelope, followed by `convert_to(V4_0)`. Then
//! `tests/fixtures/corpus.rb`, after defining a stand-in for every class and module a stream names, requires Ruby to:
//!
//! * load whatever `load_as` accepts, and read marshal-rs's dump of it as the same data (`Marshal.dump` writes the same
//!   bytes for both);
//! * load marshal-rs's dump after every `convert_to(V4_0)` that succeeds.
//!
//! marshal-rs must then dump what Ruby wrote back to the same bytes. What Ruby cannot judge is left out: `_load_data`
//! (it needs a C class), names that are not plain constant paths or that Ruby already uses for something else, one
//! name used as two kinds of class, regexps Ruby cannot compile, `_dump` values with instance variables whose names
//! have no `@`, and, on Windows, fixnums past 31 bits.
//!
//! Failing inputs are listed, and copied to `MARSHAL_RUBY_FINDINGS` if it is set. One copied into `fuzz/seeds` stays a
//! regression test. Needs Ruby 4 on `PATH`, unless `MARSHAL_SKIP_RUBIES` lists `4` (or `all`).
#![cfg(not(miri))]

use marshal_rs::{Arena, Kind, RubyVersion, ValueRef, dump, load, load_as};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// What a stream needs a name to be.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Need {
    Object,
    Struct(Vec<Vec<u8>>),
    UserDefined,
    UserMarshal,
    /// A subclass of this core class.
    UserClass(&'static str),
    /// Any class (`c`).
    Class,
    /// A module (`m`, `e`).
    Module,
    /// A class or a module (`M`).
    Any,
}

impl Need {
    fn is_class(&self) -> bool {
        !matches!(self, Self::Module | Self::Any)
    }

    /// The more specific of two needs of one name, or `None` if no class or module meets both.
    fn merge(self, other: Self) -> Option<Self> {
        match (self, other) {
            (a, b) if a == b => Some(a),
            (Self::Any, need) | (need, Self::Any) => Some(need),
            (Self::Class, need) | (need, Self::Class) if need.is_class() => Some(need),
            _ => None,
        }
    }

    fn def(&self, name: &str) -> serde_json::Value {
        match self {
            Self::Object => json!([name, "object"]),
            Self::Struct(members) => json!([
                name,
                "struct",
                members.iter().map(|member| hex(member)).collect::<Vec<_>>()
            ]),
            Self::UserDefined => json!([name, "user_defined"]),
            Self::UserMarshal => json!([name, "user_marshal"]),
            Self::UserClass(base) => json!([name, "user_class", base]),
            Self::Class => json!([name, "class"]),
            Self::Module => json!([name, "module"]),
            Self::Any => json!([name, "any"]),
        }
    }
}

/// A Ruby constant path in ASCII, such as `A` or `A::B_2`: the names Ruby can define a stand-in for.
fn is_constant_path(name: &[u8]) -> bool {
    name.split(|&b| b == b':').enumerate().all(|(index, part)| {
        // `A::B` splits into `A`, ``, `B`: every second part is the empty one between the colons.
        if index % 2 == 1 {
            return part.is_empty();
        }
        matches!(part.first(), Some(b'A'..=b'Z')) && part.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// The class and module every value reachable from the root needs, or why Ruby cannot judge this arena.
fn needs(arena: &Arena<'_>) -> Result<BTreeMap<String, Need>, &'static str> {
    let mut needs = BTreeMap::new();
    let mut add = |name: &[u8], need: Need| -> Result<(), &'static str> {
        if !is_constant_path(name) {
            return Err("a class name that is not a constant path");
        }
        // Checked ASCII above.
        let name = String::from_utf8(name.to_vec()).expect("an ASCII name");
        match needs.entry(name) {
            Entry::Vacant(entry) => {
                entry.insert(need);
            }
            Entry::Occupied(mut entry) => {
                let merged = entry
                    .get()
                    .clone()
                    .merge(need)
                    .ok_or("one name used as two kinds of class")?;
                entry.insert(merged);
            }
        }
        Ok(())
    };

    let mut seen = vec![false; arena.len()];
    let mut stack = vec![arena.root()];
    while let Some(id) = stack.pop() {
        if std::mem::replace(&mut seen[id as usize], true) {
            continue;
        }
        let value = ValueRef::new(arena, id);
        // Ruby on Windows has a 32-bit `long`, and drops the top bit of a fixnum past 31 bits as it loads. CI's Linux
        // Ruby judges these. marshal-rs keeps one as a bignum that fits `i32`.
        if cfg!(windows) && value.kind() == Kind::Bignum && value.as_i64().is_some_and(|n| i32::try_from(n).is_ok()) {
            return Err("a fixnum past 31 bits, which Ruby on Windows misreads");
        }
        // Ruby 4 dumps such a string differently from one run to the next.
        let hidden = |name: &[u8]| !name.starts_with(b"@") && !matches!(name, b"E" | b"encoding");
        if value.is_user_defined() && value.extra_ivars().any(|(name, _)| hidden(name)) {
            return Err("a _dump value with an instance variable whose name has no @");
        }
        if value.is_data() {
            return Err("_load_data, which needs a class written in C");
        }
        for module in value.extensions() {
            add(module, Need::Module)?;
        }
        if let Some(class) = value.class_name() {
            // Checked before the kind, which reads through a `marshal_dump` wrapper to its body.
            let need = if value.is_user_marshal() {
                Need::UserMarshal
            } else if value.is_user_defined() {
                Need::UserDefined
            } else {
                match value.kind() {
                    Kind::Object => Need::Object,
                    Kind::Struct => {
                        let members: Vec<Vec<u8>> = value.members().map(|(name, _)| name.to_vec()).collect();
                        if !members.iter().all(|member| member.is_ascii()) {
                            return Err("a struct member that is not ASCII");
                        }
                        Need::Struct(members)
                    }
                    Kind::Bytes | Kind::Str => Need::UserClass("String"),
                    Kind::Array => Need::UserClass("Array"),
                    Kind::Hash => Need::UserClass("Hash"),
                    Kind::Regexp => Need::UserClass("Regexp"),
                    _ => return Err("a class on a value that cannot have one"),
                }
            };
            add(class, need)?;
        }
        match value.kind() {
            Kind::Class => add(value.as_path().unwrap_or_default(), Need::Class)?,
            Kind::Module if value.is_old_module() => add(value.as_path().unwrap_or_default(), Need::Any)?,
            Kind::Module => add(value.as_path().unwrap_or_default(), Need::Module)?,
            _ => {}
        }

        stack.extend(value.array().map(|child| child.id()));
        stack.extend(value.entries().flat_map(|(key, value)| [key.id(), value.id()]));
        stack.extend(value.default_value().map(|default| default.id()));
        stack.extend(value.members().map(|(_, value)| value.id()));
        stack.extend(value.extra_ivars().map(|(_, value)| value.id()));
        stack.extend(value.body().map(|body| body.id()));
    }
    Ok(needs)
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex from corpus.rb"))
        .collect()
}

struct Case {
    file: PathBuf,
    how: &'static str,
    /// The input, when `load_as` read it.
    orig: Option<Vec<u8>>,
    out: Vec<u8>,
    needs: BTreeMap<String, Need>,
}

/// `arena` as Ruby 4.0 writes it, if it can be. Untagged text stays binary: naming an encoding for it is for Ruby 1.8
/// data, and tags bytes whatever they are, so a binary symbol that is not valid in that encoding would not load.
fn converted(mut arena: Arena<'_>) -> Option<Arena<'_>> {
    arena.convert_to(RubyVersion::V4_0, None).is_ok().then_some(arena)
}

/// Every case `bytes` makes, as described in the module docs.
fn cases_of(file: &Path, bytes: &[u8], cases: &mut Vec<Case>) {
    let mut add = |how, orig: Option<&[u8]>, arena: &Arena<'_>| {
        if let Ok(needs) = needs(arena) {
            cases.push(Case {
                file: file.to_owned(),
                how,
                orig: orig.map(<[u8]>::to_vec),
                out: dump(arena),
                needs,
            });
        }
    };

    if let Ok(arena) = load_as(bytes, RubyVersion::V4_0) {
        add("load_as(V4_0)", Some(bytes), &arena);
    }
    if let Some(arena) = load(bytes).ok().and_then(converted) {
        add("load + convert_to(V4_0)", None, &arena);
    }
    let mut json = serde_json::Deserializer::from_slice(bytes);
    if let Ok(arena) = Arena::<'static>::deserialize(&mut json) {
        if let Some(arena) = json.end().ok().and_then(|()| converted(arena)) {
            add("JSON + convert_to(V4_0)", None, &arena);
        }
    }
    // The envelope's own nesting limit bounds the recursion, as in the fuzz targets.
    let mut rest = bytes;
    if let Ok(arena) = ciborium::de::from_reader_with_recursion_limit::<Arena<'static>, _>(&mut rest, usize::MAX) {
        if let Some(arena) = rest.is_empty().then_some(arena).and_then(converted) {
            add("CBOR + convert_to(V4_0)", None, &arena);
        }
    }
}

fn skipped() -> bool {
    std::env::var("MARSHAL_SKIP_RUBIES")
        .is_ok_and(|list| list.split(',').any(|item| matches!(item.trim(), "4" | "all")))
}

/// Whether Ruby 4 is on `PATH`. Panics if it is not, unless `MARSHAL_SKIP_RUBIES` allows that.
fn has_ruby4() -> bool {
    let found = Command::new("ruby")
        .arg("-v")
        .output()
        .is_ok_and(|output| output.stdout.starts_with(b"ruby 4."));
    if !found {
        assert!(skipped(), "no Ruby 4 on PATH (or list 4 in MARSHAL_SKIP_RUBIES)");
        eprintln!("skipped: MARSHAL_SKIP_RUBIES lists 4");
    }
    found
}

#[test]
fn ruby_reads_what_marshal_rs_accepts_and_writes() {
    if !has_ruby4() {
        return;
    }

    let corpus = std::env::var_os("MARSHAL_RUBY_CORPUS").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/seeds"),
        PathBuf::from,
    );
    let mut files: Vec<PathBuf> = fs::read_dir(&corpus)
        .unwrap_or_else(|error| panic!("{}: {error}", corpus.display()))
        .map(|entry| entry.expect("a corpus entry").path())
        .filter(|path| {
            path.is_file()
                && !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with('.'))
        })
        .collect();
    files.sort();

    let mut cases = Vec::new();
    for file in &files {
        cases_of(file, &fs::read(file).expect("a corpus file"), &mut cases);
    }

    let mut problems = Vec::new();
    let mut failing = Vec::new();
    for (case, problem) in cases.iter().zip(judge(&cases)) {
        if let Some(problem) = problem {
            problems.push(format!("{} ({}): {problem}", case.file.display(), case.how));
            if !failing.contains(&case.file) {
                failing.push(case.file.clone());
            }
        }
    }
    eprintln!("{} files, {} cases", files.len(), cases.len());

    if let Some(findings) = std::env::var_os("MARSHAL_RUBY_FINDINGS").filter(|_| !failing.is_empty()) {
        let findings = PathBuf::from(findings);
        fs::create_dir_all(&findings).expect("create MARSHAL_RUBY_FINDINGS");
        for (index, file) in failing.iter().enumerate() {
            // Numbered: AFL's file names have `:` in them, which artifact uploads refuse.
            fs::copy(file, findings.join(format!("ruby-{}", index + 1))).expect("copy a finding");
        }
        fs::write(findings.join("ruby.txt"), problems.join("\n")).expect("write the findings");
    }
    assert!(
        problems.is_empty(),
        "{} problems in {} files:\n{}",
        problems.len(),
        failing.len(),
        problems.join("\n")
    );
}

/// Runs `corpus.rb` over `cases`, and returns the problem with each case, if any.
fn judge(cases: &[Case]) -> Vec<Option<String>> {
    let mut input = String::new();
    for (id, case) in cases.iter().enumerate() {
        let defs: Vec<_> = case.needs.iter().map(|(name, need)| need.def(name)).collect();
        let line = json!({"id": id, "defs": defs, "out": hex(&case.out), "orig": case.orig.as_deref().map(hex)});
        input.push_str(&line.to_string());
        input.push('\n');
    }
    let cases_path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ruby_corpus.jsonl");
    fs::write(&cases_path, input).expect("write the cases");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/corpus.rb");
    let output = Command::new("ruby")
        .arg(&script)
        .arg(&cases_path)
        .output()
        .expect("run Ruby");
    assert!(
        output.status.success(),
        "corpus.rb failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let mut verdicts = vec![None; cases.len()];
    let (mut ok, mut skips) = (0, 0);
    for line in String::from_utf8(output.stdout)
        .expect("corpus.rb prints ASCII")
        .lines()
    {
        let mut parts = line.splitn(3, ' ');
        let (verdict, id, rest) = (parts.next(), parts.next(), parts.next().unwrap_or_default());
        let id = id.and_then(|id| id.parse::<usize>().ok()).expect("a case id");
        verdicts[id] = match verdict {
            Some("OK") => {
                ok += 1;
                // Ruby's own writing of the value: marshal-rs must give it back byte for byte.
                let written = from_hex(rest);
                match load_as(&written, RubyVersion::V4_0) {
                    Ok(arena) if dump(&arena) == written => None,
                    Ok(arena) => Some(format!(
                        "marshal-rs does not write Ruby's dump {rest} back, but {}",
                        hex(&dump(&arena))
                    )),
                    Err(error) => Some(format!("marshal-rs refuses Ruby's dump {rest}: {error:?}")),
                }
            }
            Some("SKIP") => {
                skips += 1;
                None
            }
            Some("FAIL") => Some(rest.to_owned()),
            _ => panic!("corpus.rb printed {line:?}"),
        };
    }
    eprintln!("Ruby judged {ok} cases and skipped {skips}");
    verdicts
}

/// For every encoding name Ruby 4 knows, `load_as` accepts a symbol exactly when Ruby finds its bytes valid: every
/// single byte, and random strings of up to six, mostly high bytes.
#[test]
fn symbols_are_valid_in_an_encoding_when_ruby_says_so() {
    if !has_ruby4() {
        return;
    }
    // `locale` and its like follow the machine; marshal-rs takes them as UTF-8.
    let script = r##"
        random = Random.new(1)
        samples = (0..255).map { |byte| byte.chr }
        pool = [0, 0x30, 0x39, 0x41, 0x7F, 0x80, 0x81, 0x8E, 0x8F, 0x90, 0xA0, 0xA1, 0xC2, 0xD8, 0xDC, 0xE0, 0xED, 0xF0, 0xF4, 0xFE, 0xFF]
        3000.times do
          samples << Array.new(random.rand(2..6)) { random.rand(3) == 0 ? random.rand(256) : pool.sample(random: random) }.pack("C*")
        end
        (Encoding.name_list - %w[locale external filesystem]).each do |name|
          samples.each do |bytes|
            puts "#{name} #{bytes.unpack1("H*")} #{bytes.dup.force_encoding(name).valid_encoding? ? 1 : 0}"
          end
        end
    "##;
    let output = Command::new("ruby").args(["-e", script]).output().expect("run Ruby");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let mut problems = BTreeMap::new();
    for line in String::from_utf8(output.stdout).expect("ASCII").lines() {
        let mut parts = line.split(' ');
        let (name, symbol, valid) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
        let bytes = from_hex(symbol);
        // Counts below 123 are one byte, offset by 5.
        let count = |len: usize| u8::try_from(len + 5).expect("a short string");
        let stream = [
            &[4, 8, b'I', b':', count(bytes.len())][..],
            &bytes,
            b"\x06:\x0dencoding\"",
            &[count(name.len())],
            name.as_bytes(),
        ]
        .concat();
        if load_as(&stream, RubyVersion::V4_0).is_ok() != (valid == "1") {
            problems
                .entry(name.to_owned())
                .or_insert_with(|| format!("{symbol}: Ruby says {valid}"));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
