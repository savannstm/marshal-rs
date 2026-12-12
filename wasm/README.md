# marshal-rs-wasm

WebAssembly bindings for [`marshal-rs`](..).

## Installation

For browsers, extract `marshal-rs-wasm.tar.gz` from [Releases](https://github.com/savannstm/marshal-rs/releases/latest) into `wasm/pkg/`. To build either target from the repository root, use [wasm-pack](https://github.com/wasm-bindgen/wasm-pack).

```sh
wasm-pack build wasm --release --target web
wasm-pack build wasm --release --target nodejs --out-dir pkg-node
```

Serve the web build over HTTP and await its default initializer once before calling the API. The Node.js build initializes on import.

## Getting started

- [Browser](examples/index.html) - Change an integer in a Ruby array and reload the serialized bytes. Run `python -m http.server --bind 127.0.0.1 --directory wasm` and open [the example](http://127.0.0.1:8000/examples/).
- [Node.js](examples/node.mjs) - Edit a Ruby array and verify the reloaded values. Run `node wasm/examples/node.mjs`.

## API

`load(bytes, version?)` returns one `MarshalValue`. `loadMany(bytes, version?)` reads concatenated streams into an array. `dump(value, version?, encoding?)` and `dumpMany(values, version?, encoding?)` return a `Uint8Array`. Use a `RubyVersion` string to select compatibility with a specific Ruby release.

Ruby nil, booleans and fixnums map directly to `null`, booleans and numbers. Other values use a `MarshalEnvelope` with a `__type` tag. Arrays store values in `__value`, hashes store ordered key/value pairs there, and objects and structs use `__members`. Preserve class, encoding, flag and default-value fields when editing. A `MarshalName` may be text, raw bytes or a tagged `{ __name, __encoding }` pair.

Failures throw a `MarshalError` with a `code` and, where available, a byte `offset`.

## License

Licensed under [WTFPL](https://www.wtfpl.net/).
