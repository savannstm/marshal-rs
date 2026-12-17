// Build an object with a string and a bignum, serialize it and read its members back.
import assert from "node:assert/strict";
import api from "../pkg-node/marshal_rs_wasm.js";

const actor = {
    __type: "object",
    __class: "Actor",
    __members: [
        ["@name", { __type: "str", __encoding: "UTF-8", __value: "Alice" }],
        ["@gold", { __type: "bignum", __value: "18446744073709551616" }],
    ],
};
const loaded = api.load(api.dump(actor));
assert.deepEqual(
    loaded.__members.map(([, value]) => value.__type),
    ["str", "bignum"],
);
for (const [name, value] of loaded.__members) console.log(name, value.__value);
