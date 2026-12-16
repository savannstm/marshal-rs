// Tag bytes as Shift_JIS and read the tag back.
import assert from "node:assert/strict";
import api from "../pkg-node/marshal_rs_wasm.js";

// Three katakana in Shift_JIS. Tagging never touches the bytes.
const text = Uint8Array.of(0x83, 0x65, 0x83, 0x58, 0x83, 0x67);
const loaded = api.load(api.dump({ __type: "str", __encoding: "Shift_JIS", __value: text }));
assert.equal(loaded.__encoding, "Shift_JIS");
console.log(loaded.__encoding, loaded.__value);
