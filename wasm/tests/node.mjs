import assert from "node:assert/strict";
import wasm from "../pkg-node/marshal_rs_wasm.js";

const { dump, load, loadMany } = wasm;

const nil = Uint8Array.of(4, 8, 0x30);
assert.equal(load(nil), null);
assert.deepEqual(dump(null), nil);
assert.deepEqual(loadMany(Uint8Array.of(...nil, ...nil)), [null, null]);
assert.throws(() => load(Uint8Array.of(4, 8)));
