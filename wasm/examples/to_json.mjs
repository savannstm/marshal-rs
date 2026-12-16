// Write a Marshal file out as JSON, over the same envelope as the Rust `serde` support.
import { readFile, writeFile } from "node:fs/promises";
import api from "../pkg-node/marshal_rs_wasm.js";

const [source, output] = process.argv.slice(2);
if (!output) throw new Error("Usage: node to_json.mjs <input> <output.json>");

const value = api.load(await readFile(source));
// Binary payloads are `Uint8Array`s, written here as arrays of numbers.
const json = JSON.stringify(value, (_, field) => (field instanceof Uint8Array ? Array.from(field) : field));
await writeFile(output, json, { flag: "wx" });
