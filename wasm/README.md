# marshal-rs-wasm

WebAssembly bindings for [`marshal-rs`](..).

## Installation

For browsers, extract `marshal-rs-web-wasm32-unknown-unknown.tar.gz` from [Releases](https://github.com/savannstm/marshal-rs/releases/latest) into `wasm/pkg/`. To build either target from the repository root, use [wasm-pack](https://github.com/wasm-bindgen/wasm-pack).

```sh
wasm-pack build wasm --release --target web
wasm-pack build wasm --release --target nodejs --out-dir pkg-node
```

Serve the web build over HTTP and await its default initializer once before calling the API. The Node.js build initializes on import.

## Usage

- [Browser](examples/index.html) - Change an integer in a Ruby array and reload the serialized bytes. Run `python -m http.server --bind 127.0.0.1 --directory wasm` and open [the example](http://127.0.0.1:8000/examples/).
- [Node.js](examples/basic.mjs) - Edit a Ruby array and verify the reloaded values. Run `node wasm/examples/basic.mjs`.

See the [examples](examples/README.md) and [tests](tests/README.md) for commands and required inputs.

### Edit a Ruby value

`load` returns a tagged object for a Ruby array. Edit its `__value` and pass the object to `dump` for a new byte array. Failures throw a `MarshalError` with a machine-readable `code` and an `offset` when available. `load` throws `unserializable` for a valid stream that has no JS form: an object that refers back to itself, nesting over 256 levels, or a document that shared values expand far beyond the stream. Read such files with `TokenReader`.

### Build and convert objects

Build the same tagged objects that `load` returns. Use `loadMany` and `dumpMany` for multiple roots. See [building an object](examples/builder.mjs) and [tagging strings](examples/encoding.mjs).

For [version conversion](examples/convert.mjs), pass the source version to `load` and the target version and encoding to `dump`. The encoding label describes the existing bytes. It does not transcode them.

### Read a token stream

Read with `TokenReader.next()` and collect the output with `TokenWriter.finish()`. The [token example](examples/tokens.mjs) rewrites an array without building the object graph.

The API is documented on its declarations in the generated `marshal_rs_wasm.d.ts`.

## License

Licensed under [WTFPL](https://www.wtfpl.net/).
