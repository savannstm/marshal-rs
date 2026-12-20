import assert from "node:assert/strict";
import wasm from "../pkg-node/marshal_rs_wasm.js";

const { dump, load, loadMany, TokenReader, TokenWriter } = wasm;

const nil = Uint8Array.of(4, 8, 0x30);
assert.equal(load(nil), null);
assert.deepEqual(dump(null), nil);
assert.deepEqual(loadMany(Uint8Array.of(...nil, ...nil)), [null, null]);
assert.throws(() => load(Uint8Array.of(4, 8)));

const writer = new TokenWriter();
writer.writeHeader();
writer.writeArrayHeader(1);
writer.writeFixnum(7);
assert.throws(() => writer.writeArrayHeader(0x80000000));
const bytes = writer.finish();
const reader = new TokenReader(bytes);
assert.equal(reader.next().type, "array");
assert.equal(reader.next().value, 7);
assert.throws(() => reader.next(), (err) => err.code === "unexpected_eof");
assert.throws(() => reader.next(), (err) => err.code === "unexpected_eof");
