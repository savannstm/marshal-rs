# Python examples

Run from the repository root with the package installed (`maturin develop -m python/Cargo.toml --profile python-dev`).

## [`basic.py`](basic.py)

Edit the first element of a Ruby array and verify the reloaded values.

```sh
python python/examples/basic.py
```

## [`tokens.py`](tokens.py)

Read a stream token by token and write an edited copy into a bounded buffer.

```sh
python python/examples/tokens.py
```

## [`builder.py`](builder.py)

Build an object with a string and a bignum, serialize it and read its members back.

```sh
python python/examples/builder.py
```

## [`encoding.py`](encoding.py)

Tag bytes as Shift_JIS and read the tag back.

```sh
python python/examples/encoding.py
```

## [`convert.py`](convert.py)

Rewrite a Ruby 1.8 file into what Ruby 4.0 writes.

```sh
python python/examples/convert.py old.rxdata new.rxdata Shift_JIS
```

## [`to_json.py`](to_json.py)

Write a Marshal file as JSON, in the `serde` envelope.

```sh
python python/examples/to_json.py Map001.rvdata2 Map001.json
```

## [`fixture_check.py`](fixture_check.py)

Round-trip every RPG Maker XP, VX and VX Ace data file under a directory.

```sh
python python/examples/fixture_check.py Game/Data
```
