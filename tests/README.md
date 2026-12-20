# Tests

Run from the repository root. Several suites run real Ruby. A missing Ruby fails them: list what to leave out in `MARSHAL_SKIP_RUBIES` (comma separated: `4`, `1.8.1`, `1.8.7`, `1.9.2`, `1.9.3`, `2.7`, `3.3`, `3.4`, `matrix`, or `all`).

```sh
MARSHAL_SKIP_RUBIES=all cargo test --all-features
```

Add `--test <name>` to run one suite.

| Suite | What it checks |
| --- | --- |
| [`wire`](wire.rs), [`reader`](reader.rs), [`writer`](writer.rs) | Packed integers, tokens and emitted bytes. They also run without `alloc`. |
| [`arena_accessors`](arena_accessors.rs) | Read accessors on values built with the builder. |
| [`builder`](builder.rs) | The builder and mutation API refuse ids and indexes that don't fit. |
| [`bignum`](bignum.rs), [`encoding`](encoding.rs) | Bignum conversion and the encoding table. |
| [`versions`](versions.rs) | What only some Ruby versions write, and the version-aware loader and builder. |
| [`serde`](serde.rs), [`serde_binary`](serde_binary.rs), [`serde_envelope`](serde_envelope.rs) | The serde envelope through JSON and binary formats, including its limits and errors. |
| [`error_messages`](error_messages.rs) | The wording of every load and write error. |
| [`malformed`](malformed.rs), [`fuzz_regressions`](fuzz_regressions.rs) | Fuzzing finds: hostile input is an error, found streams round-trip. |
| [`ruby_fixtures`](ruby_fixtures.rs) | Data written by real Ruby loads, dumps back bit for bit and is read by that Ruby again. |
| [`ruby_floats`](ruby_floats.rs) | How each Ruby in `RUBIES` writes and reads floats. Does nothing without it. |
| [`ruby_builder`](ruby_builder.rs) | What the builder refuses and dumps, against what each Ruby in `RUBIES` loads. |
| [`ruby_matrix`](ruby_matrix.rs) | Which Ruby reads which Ruby's data, for every interpreter in `RUBIES`. |
| [`ruby_corpus`](ruby_corpus.rs) | Ruby 4 judges what marshal-rs accepts and writes for fuzzing inputs. |

## Ruby version probes

[`ruby_versions/`](ruby_versions/) holds the Ruby scripts behind [Ruby version differences](../docs/ruby-versions.md). They are not part of `cargo test`.

```sh
ruby tests/ruby_versions/run.rb <ruby> <ruby> ...
```

## Real Ruby

`ruby_fixtures` needs Ruby 4 on `PATH` and the older ones named by `RUBY181`, `RUBY187` (also looked for in `C:\Ruby187`), `RUBY192`, `RUBY193`, `RUBY278`, `RUBY333` and `RUBY3412`. [`fixtures/install-rubies.sh`](fixtures/install-rubies.sh) installs 1.8.7, 1.9.3, 2.7, 3.3, 3.4 and 4.0, but not 1.8.1 or 1.9.2.

`ruby_floats`, `ruby_builder` and `ruby_matrix` take every interpreter in `RUBIES`, separated by `:` (`;` on Windows). Ruby's own bugs are listed in `KNOWN_FAILURES` in `ruby_matrix.rs`.

`ruby_corpus` reads `MARSHAL_RUBY_CORPUS` (default `fuzz/seeds`) and copies failing inputs to `MARSHAL_RUBY_FINDINGS`, if set.
