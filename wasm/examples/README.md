# WebAssembly examples

Run from the repository root. Build the Node.js package once before running a `.mjs` example.

```sh
wasm-pack build wasm --release --target nodejs --out-dir pkg-node
```

## [`basic.mjs`](basic.mjs)

Edit a Ruby array and verify the reloaded values.

```sh
node wasm/examples/basic.mjs
```

## [`tokens.mjs`](tokens.mjs)

Read a stream token by token and write an edited copy.

```sh
node wasm/examples/tokens.mjs
```

## [`builder.mjs`](builder.mjs)

Build an object with a string and a bignum, serialize it and read its members back.

```sh
node wasm/examples/builder.mjs
```

## [`encoding.mjs`](encoding.mjs)

Tag bytes as Shift_JIS and read the tag back.

```sh
node wasm/examples/encoding.mjs
```

## [`convert.mjs`](convert.mjs)

Rewrite a Ruby 1.8 file into what Ruby 4.0 writes.

```sh
node wasm/examples/convert.mjs old.rxdata new.rxdata Shift_JIS
```

## [`to_json.mjs`](to_json.mjs)

Write a Marshal file as JSON, the counterpart of `to_json.rs`.

```sh
node wasm/examples/to_json.mjs Map001.rvdata2 Map001.json
```

## [`fixture_check.mjs`](fixture_check.mjs)

Round-trip every data file under a directory. Shared values come back as copies.

```sh
node wasm/examples/fixture_check.mjs Game/Data
```

## [`index.html`](index.html)

Change an integer in a Ruby array in the browser and reload the serialized bytes. Open <http://127.0.0.1:8000/examples/> after:

```sh
wasm-pack build wasm --release --target web
python -m http.server --bind 127.0.0.1 --directory wasm
```
