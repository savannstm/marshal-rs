import assert from "node:assert/strict";
import api from "../pkg-node/marshal_rs_wasm.js";

// Ruby Marshal.dump([1, 2, 3])
const bytes = Uint8Array.of(4, 8, 91, 8, 105, 6, 105, 7, 105, 8);
const array = api.load(bytes);
assert.equal(array.__type, "array");
console.log("Before", array.__value);
array.__value[0] = 42;
const saved = api.dump(array);
const copy = api.load(saved);
assert.deepEqual(copy.__value, [42, 2, 3]);
console.log("After", copy.__value);
