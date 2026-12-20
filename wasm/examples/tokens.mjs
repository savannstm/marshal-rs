// Read a stream token by token and write an edited copy.
import assert from "node:assert/strict";
import api from "../pkg-node/marshal_rs_wasm.js";

// Ruby Marshal.dump([1, 2, true])
const reader = new api.TokenReader(Uint8Array.of(0x04, 0x08, 0x5b, 0x08, 0x69, 0x06, 0x69, 0x07, 0x54));
const writer = new api.TokenWriter();
writer.writeHeader();

const array = reader.next();
assert.equal(array.type, "array");
writer.writeArrayHeader(array.length);
// Copy the array, adding one to every integer.
for (let left = array.length; left > 0; left--) {
    const token = reader.next();
    if (token.type === "fixnum") writer.writeFixnum(token.value + 1);
    else if (token.type === "true" || token.type === "false") writer.writeBool(token.type === "true");
    else if (token.type === "nil") writer.writeNil();
    else throw new Error(`unexpected ${token.type}`);
}
reader.free();

const bytes = writer.finish();
console.log(Buffer.from(bytes).toString("hex"));
assert.deepEqual(api.load(bytes).__value, [2, 3, true]);
