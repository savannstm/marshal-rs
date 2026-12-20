# Benchmarks

Run from the repository root.

| Benchmark | What it measures | Run |
| --- | --- | --- |
| [`load_dump.rs`](load_dump.rs) | Load and dump throughput on a synthetic payload shaped like a game's data file: many small objects sharing a few symbols. | `cargo bench --bench load_dump` |
| [`marshal_c_compare.rs`](marshal_c_compare.rs) | Wall-clock comparison with Ruby's `marshal.c`, timed by [`marshal_c_compare.rb`](marshal_c_compare.rb). Needs `ruby` on `PATH`. | `cargo bench --bench marshal_c_compare` |
