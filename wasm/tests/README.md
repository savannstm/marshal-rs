# WebAssembly tests

Run from the repository root.

| Test | What it checks | Run |
| --- | --- | --- |
| [`node.rs`](node.rs) | The [shared suite](common/mod.rs) under Node.js. | `wasm-pack test --node wasm --all-features` |
| [`browser.rs`](browser.rs) | The [shared suite](common/mod.rs) in a browser. | `wasm-pack test --headless --chrome wasm --all-features` |
| [`node.mjs`](node.mjs) | The generated package from JavaScript. | See below |

```sh
wasm-pack build wasm --release --target nodejs --out-dir pkg-node
node wasm/tests/node.mjs
```
