// Rewrite a Ruby 1.8 file into what Ruby 4.0 writes.
import { readFile, writeFile } from "node:fs/promises";
import api from "../pkg-node/marshal_rs_wasm.js";

const [source, output, encoding] = process.argv.slice(2);
if (!encoding) throw new Error("Usage: node convert.mjs <ruby-1.8-file> <output> <text encoding>");

const value = api.load(await readFile(source), "1.8.7");
// Nothing is transcoded: `encoding` names what the old strings already are, e.g. Shift_JIS.
await writeFile(output, api.dump(value, "4.0", encoding), { flag: "wx" });
