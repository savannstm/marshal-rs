//! Which Ruby reads which Ruby's data. Every interpreter in `RUBIES` (a list separated by `:`, or `;` on Windows) writes the values in
//! `tests/fixtures/matrix.rb`. marshal-rs must dump each of those files back to the same bytes. Then every
//! interpreter must read the marshal-rs output of its own version and of every version below it, and see the same
//! data as it sees in the original. Without `RUBIES` the test fails, unless `MARSHAL_SKIP_RUBIES` lists `matrix` (or
//! `all`).
//!
//! Ruby's own bugs are listed in `KNOWN_FAILURES`. Such a reader fails on the original too, and it must fail on the
//! marshal-rs output as well. An entry whose failure no longer happens is stale and fails the test.
#![cfg(all(feature = "alloc", not(miri)))]

use marshal_rs::{Arena, RubyVersion, ValueRef, dump, load_as, load_many, load_many_as};
use std::{
    collections::BTreeMap,
    fmt, fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Version(u32, u32, u32);

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

struct Interpreter {
    path: String,
    version: Version,
    /// A Ruby before 1.9.3 built for Windows, whose `printf` rounds 17-digit float text wrongly (MSVCRT).
    msvcrt: bool,
}

/// The version from `ruby -v`, which starts `ruby 1.9.3p551 ...` or `ruby 4.0.9 (...)`.
fn version_of(path: &str) -> Option<Version> {
    let output = Command::new(path).arg("-v").output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let number: String = text
        .strip_prefix("ruby ")?
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let mut parts = number.split('.').map(|part| part.parse::<u32>().ok());
    Some(Version(parts.next()??, parts.next()??, parts.next()??))
}

/// The conventions of a Ruby: those of the newest version in scope that is not newer than it.
fn conventions(version: Version) -> RubyVersion {
    match version {
        Version(1, 8, patch) if patch < 7 => RubyVersion::V1_8_1,
        Version(1, 8, _) => RubyVersion::V1_8_7,
        Version(1, 9, patch) if patch < 3 => RubyVersion::V1_9_2,
        Version(1, ..) => RubyVersion::V1_9_3,
        Version(2, ..) => RubyVersion::V2_7,
        Version(3, minor, _) if minor < 4 => RubyVersion::V3_3,
        Version(3, ..) => RubyVersion::V3_4,
        _ => RubyVersion::V4_0,
    }
}

/// The separator of `RUBIES`: `:` as in PATH, except on Windows, where a path can have a drive letter `:` in it.
const RUBIES_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

fn interpreters() -> Vec<Interpreter> {
    let Ok(list) = std::env::var("RUBIES") else {
        return Vec::new();
    };
    let mut rubies: Vec<Interpreter> = list
        .split(RUBIES_SEPARATOR)
        .filter(|path| !path.is_empty())
        .map(|path| {
            let version = version_of(path).unwrap_or_else(|| panic!("{path} is not a Ruby interpreter"));
            let banner = Command::new(path)
                .arg("-v")
                .output()
                .expect("run the Ruby named in RUBIES")
                .stdout;
            let banner = String::from_utf8_lossy(&banner);
            Interpreter {
                path: path.to_owned(),
                version,
                msvcrt: (banner.contains("mingw") || banner.contains("mswin")) && version <= Version(1, 9, 2),
            }
        })
        .collect();
    rubies.sort_by_key(|ruby| ruby.version);
    rubies
}

/// Ruby's own bugs: (reader, writer, file, why). The reader cannot load `file` as `writer` wrote it, original or not.
const KNOWN_FAILURES: &[(&str, &str, &str, &str)] = &[
    (
        "1.9.3",
        "1.9.3",
        "symbol_utf8.bin",
        "1.9.3 writes this binary symbol without an encoding, and reads an unencoded symbol as US-ASCII, which raises \
         EncodingError for non-ASCII bytes (2.7.8 and later read it back as binary)",
    ),
    (
        "1.9.3",
        "1.8.7",
        "symbol_utf8.bin",
        "1.8.7 writes a non-ASCII symbol without an encoding, which 1.9.3 reads as US-ASCII and rejects with \
         EncodingError",
    ),
    ("1.9.3", "1.8.1", "symbol_utf8.bin", "as 1.9.3 reading 1.8.7"),
    ("1.9.3", "1.9.2", "symbol_utf8.bin", "as 1.9.3 reading its own"),
    ("1.9.2", "1.8.1", "symbol_utf8.bin", "as 1.9.3 reading 1.8.7"),
    ("1.9.2", "1.8.7", "symbol_utf8.bin", "as 1.9.3 reading 1.8.7"),
    ("1.9.2", "1.9.2", "symbol_utf8.bin", "as 1.9.3 reading its own"),
];

fn known_reason(reader: Version, writer: Version, file: &str) -> Option<&'static str> {
    KNOWN_FAILURES
        .iter()
        .find(|&&(r, w, f, _)| r == reader.to_string() && w == writer.to_string() && f == file)
        .map(|&(.., why)| why)
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

/// Runs `script` with `ruby` on `dir`, returning its stdout, or its stderr if it failed.
fn run(ruby: &Interpreter, script: &Path, dir: &Path) -> Result<String, String> {
    let output = Command::new(&ruby.path)
        .arg(script)
        .arg(dir)
        .output()
        .expect("run the Ruby interpreter");
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// What a reader made of one stream of one file.
#[derive(Debug, PartialEq)]
enum Outcome {
    Described(String),
    Unmodeled,
    Failed(String),
}

/// Runs `matrix_read.rb` on `dir` with `reader`. Keys are `file#stream`.
fn read_all(reader: &Interpreter, dir: &Path) -> Result<BTreeMap<String, Outcome>, String> {
    let stdout = run(reader, &fixture("matrix_read.rb"), dir)?;
    let mut outcomes = BTreeMap::new();
    let mut finished = false;
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("DESC ") {
            let (key, desc) = rest.split_once(' ').ok_or_else(|| format!("bad line: {line}"))?;
            outcomes.insert(key.to_owned(), Outcome::Described(desc.to_owned()));
        } else if let Some(key) = line.strip_prefix("UNMODELED ") {
            outcomes.insert(key.to_owned(), Outcome::Unmodeled);
        } else if let Some(rest) = line.strip_prefix("FAIL ") {
            let (key, message) = rest.split_once(": ").unwrap_or((rest, ""));
            outcomes.insert(key.to_owned(), Outcome::Failed(message.to_owned()));
        } else if line.starts_with("loaded ") {
            finished = true;
        }
    }
    if finished {
        Ok(outcomes)
    } else {
        Err(format!("matrix_read.rb did not finish on {}", dir.display()))
    }
}

fn file_of(key: &str) -> &str {
    key.split('#').next().unwrap_or(key)
}

/// `convert_to` turns the newest Ruby's dump of a value into each older Ruby's dump of it, and back where the old
/// data says enough.
#[test]
fn convert_to_writes_what_the_target_ruby_writes() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ruby-convert");
    let written: Vec<(Interpreter, PathBuf)> = interpreters()
        .into_iter()
        .map(|ruby| {
            let dir = root.join(ruby.version.to_string());
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let stdout = run(&ruby, &fixture("convert.rb"), &dir).unwrap_or_else(|error| panic!("{error}"));
            assert!(
                stdout.trim_end().ends_with("done"),
                "{}: convert.rb did not finish",
                ruby.version
            );
            (ruby, dir)
        })
        .collect();
    let Some(((newest, newest_dir), older)) = written.split_last() else {
        return;
    };

    let converted = |bytes: &[u8], from: RubyVersion, to: RubyVersion, untagged: Option<&[u8]>| {
        let mut arena = load_as(bytes, from).map_err(|error| format!("load: {error}"))?;
        arena.convert_to(to, untagged).map_err(|error| error.to_string())?;
        let out = dump(&arena);
        load_as(&out, to).map_err(|error| format!("reload: {error}"))?;
        Ok::<_, String>(out)
    };
    let mut problems = Vec::new();
    let mut compared = 0;
    for (ruby, dir) in older {
        let (new, old) = (conventions(newest.version), conventions(ruby.version));
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            // The C runtime's `printf` rounds 17-digit text wrongly in these builds (Ruby 1.8 writes
            // `4.5125405932776628e-21` for the double `4.5125405932792036e-21`), so their float text is not compared.
            if ruby.msvcrt && name == "text_floats.bin" {
                continue;
            }
            let theirs = fs::read(&path).unwrap();
            let ours = fs::read(newest_dir.join(&name)).unwrap();
            let untagged = (ruby.version < Version(1, 9, 0)).then_some(&b"UTF-8"[..]);
            let mut check = |direction: &str, result: Result<Vec<u8>, String>, expected: &[u8]| {
                compared += 1;
                match result {
                    Ok(bytes) if bytes == expected => {}
                    Ok(bytes) => problems.push(format!(
                        "{} {name} {direction}:\n  {:?}\n  {:?}",
                        ruby.version,
                        String::from_utf8_lossy(&bytes),
                        String::from_utf8_lossy(expected)
                    )),
                    Err(error) => problems.push(format!("{} {name} {direction}: {error}", ruby.version)),
                }
            };
            check("from the newest", converted(&ours, new, old, None), &theirs);
            // 1.9 cannot load its own binary symbols; everything else it reads is converted back.
            if name.starts_with("text_") {
                check("to the newest", converted(&theirs, old, new, untagged), &ours);
            }
        }
    }
    assert!(older.is_empty() || compared > 20, "only {compared} files were compared");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Every Ruby writes a float as `push_f64` does for its version, and `as_f64` reads it back.
#[test]
fn every_ruby_writes_floats_as_push_f64_does() {
    let unhex = |text: &str| -> Vec<u8> {
        text.as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    };
    let mut problems = Vec::new();
    for ruby in interpreters() {
        if ruby.msvcrt {
            // The C runtime's `printf` rounds 17-digit text wrongly in this build, so its floats are not the ones
            // marshal-rs writes, and its loads of them may differ too.
            eprintln!(
                "{}: floats are not compared, its printf rounds them wrongly",
                ruby.version
            );
            continue;
        }
        let stdout = run(&ruby, &fixture("floats.rb"), Path::new(".")).expect("write the floats");
        assert!(
            stdout.trim_end().ends_with("done"),
            "{}: floats.rb did not finish",
            ruby.version
        );
        let version = conventions(ruby.version);
        let mut differences = Vec::new();
        for line in stdout.lines().filter(|line| line.contains(' ')) {
            let (bits, dumped) = line.trim_end().split_once(' ').unwrap();
            let value = f64::from_bits(u64::from_str_radix(bits, 16).unwrap());
            let dumped = unhex(dumped);
            let mut arena = Arena::builder_for(version);
            let float = arena.push_f64(value);
            arena.set_root(float);
            let built = dump(&arena);
            let read = ValueRef::root(&load_as(&dumped, version).unwrap()).as_f64().unwrap();
            if built != dumped || read.to_bits() != value.to_bits() {
                differences.push(format!(
                    "{value:e}: built {:?}, Ruby {:?}, read {read:e}",
                    String::from_utf8_lossy(&built[2..]),
                    String::from_utf8_lossy(&dumped[2..])
                ));
            }
        }
        if !differences.is_empty() {
            problems.push(format!(
                "{}: {} floats differ, such as\n{}",
                ruby.version,
                differences.len(),
                differences[..differences.len().min(8)].join("\n")
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_ruby_reads_its_own_data_and_the_data_of_the_versions_below_it() {
    let rubies = interpreters();
    if rubies.is_empty() {
        // Nothing would be tested, so say so loudly unless the machine opted out.
        let skip = std::env::var("MARSHAL_SKIP_RUBIES")
            .is_ok_and(|list| list.split(',').any(|item| matches!(item.trim(), "matrix" | "all")));
        assert!(
            skip,
            "RUBIES names no interpreter: set it, or list `matrix` in MARSHAL_SKIP_RUBIES"
        );
        eprintln!("the Ruby version matrix is skipped: MARSHAL_SKIP_RUBIES lists it");
        return;
    }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ruby-matrix");
    let mut problems = Vec::new();

    // Each version writes the matrix. marshal-rs must dump every file back to the same bytes; the redump goes to
    // `marshal/`, and the readers below read it there.
    for ruby in &rubies {
        let dir = root.join(ruby.version.to_string());
        let _ = fs::remove_dir_all(&dir);
        let original = dir.join("original");
        let produced = dir.join("marshal");
        fs::create_dir_all(&original).unwrap();
        fs::create_dir_all(&produced).unwrap();
        if let Err(stderr) = run(ruby, &fixture("matrix.rb"), &original) {
            problems.push(format!("{} cannot write the matrix: {stderr}", ruby.version));
            continue;
        }

        let mut files: Vec<PathBuf> = fs::read_dir(&original)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        files.sort();
        for path in files {
            let bytes = fs::read(&path).unwrap();
            let redump: Vec<u8> = match load_many(&bytes) {
                Ok(arenas) => arenas.iter().flat_map(|arena| dump(arena)).collect(),
                Err(error) => {
                    problems.push(format!(
                        "{} {}: marshal-rs cannot load it: {error}",
                        ruby.version,
                        path.display()
                    ));
                    continue;
                }
            };
            // The Ruby that wrote the file takes it, so loading as that version does.
            let file = path.file_name().unwrap().to_string_lossy();
            match load_many_as(&bytes, conventions(ruby.version)) {
                Ok(arenas) if arenas.iter().flat_map(|arena| dump(arena)).eq(redump.iter().copied()) => {}
                Ok(_) => problems.push(format!("{} {file}: the dump after load_as differs", ruby.version)),
                Err(error) => problems.push(format!("{} {file}: not loadable as its writer: {error}", ruby.version)),
            }
            if redump != bytes {
                problems.push(format!(
                    "{} {}: marshal-rs dumps it as {} bytes, Ruby wrote {}",
                    ruby.version,
                    path.display(),
                    redump.len(),
                    bytes.len()
                ));
            }
            fs::write(produced.join(path.file_name().unwrap()), &redump).unwrap();
        }
    }

    // A reader must read every stream of its own version's and the lower versions' marshal-rs output, with the same
    // data as its reading of the original.
    for reader in &rubies {
        for writer in rubies.iter().filter(|writer| writer.version <= reader.version) {
            let label = format!("{} reads {}'s data", reader.version, writer.version);
            let written = root.join(writer.version.to_string());
            let original = match read_all(reader, &written.join("original")) {
                Ok(outcomes) => outcomes,
                Err(error) => {
                    problems.push(format!("{label}: {error}"));
                    continue;
                }
            };
            let marshal = match read_all(reader, &written.join("marshal")) {
                Ok(outcomes) => outcomes,
                Err(error) => {
                    problems.push(format!("{label}: {error}"));
                    continue;
                }
            };

            // A known failure has to happen on the original, or it is stale.
            for &(_, _, file, _) in KNOWN_FAILURES
                .iter()
                .filter(|&&(r, w, _, _)| r == reader.version.to_string() && w == writer.version.to_string())
            {
                let fails = original
                    .iter()
                    .any(|(key, outcome)| file_of(key) == file && matches!(outcome, Outcome::Failed(_)));
                if !fails {
                    problems.push(format!(
                        "{label}: the known failure of {file} no longer happens; remove it"
                    ));
                }
            }

            for (key, original_outcome) in &original {
                let Some(marshal_outcome) = marshal.get(key) else {
                    problems.push(format!("{label}: {key} is missing from the marshal-rs output"));
                    continue;
                };
                match (original_outcome, marshal_outcome) {
                    (Outcome::Failed(_), Outcome::Failed(message)) => {
                        if known_reason(reader.version, writer.version, file_of(key)).is_none() {
                            problems.push(format!("{label}: {key} does not load, as Ruby's original: {message}"));
                        }
                    }
                    (_, Outcome::Failed(message)) => problems.push(format!(
                        "{label}: {key} does not load from the marshal-rs output, though the original loads: {message}"
                    )),
                    // Ruby cannot read its own original; marshal-rs's output is the same bytes, so this is Ruby's bug.
                    (Outcome::Failed(_), _) => {}
                    (loaded, redumped) => {
                        if loaded != redumped {
                            problems.push(format!(
                                "{label}: {key} reads different data from the marshal-rs output"
                            ));
                        }
                    }
                }
            }
        }
    }

    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
