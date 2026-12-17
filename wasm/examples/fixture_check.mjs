// Load every RPG Maker XP, VX and VX Ace data file under a directory, dump it back and compare.
// JavaScript values hold no object links, so a file that shares values comes back with copies.
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import api from "../pkg-node/marshal_rs_wasm.js";

const [root] = process.argv.slice(2);
if (!root) throw new Error("Usage: node fixture_check.mjs <dir>");

let exact = 0;
let differs = 0;
let failed = 0;
for (const name of (await readdir(root, { recursive: true })).sort()) {
    if (!/\.(rxdata|rvdata2?)$/.test(name)) continue;
    const bytes = await readFile(join(root, name));
    try {
        if (bytes.equals(api.dump(api.load(bytes)))) {
            exact++;
        } else {
            differs++;
            console.log("DIFFERS", name);
        }
    } catch (error) {
        failed++;
        console.log("ERROR  ", name, error.message);
    }
}
console.log(`${exact} exact, ${differs} differ, ${failed} failed`);
if (failed) process.exitCode = 1;
