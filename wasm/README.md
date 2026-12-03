# marshal-rs-wasm

WebAssembly bindings for [`marshal-rs`](../README.md).

## Installation

> **I won't be continuing to publish this package on NPM.** NPM has made their 2FA completely unbearable, and I don't want to participate in this logging-in shitshow anymore.

Each [release](https://github.com/savannstm/marshal-rs/releases/latest) attaches the package as `marshal-rs-wasm.tar.gz`: the `--target web` build, with the JavaScript glue, types and `.wasm`. Extract it, and point the `marshal-rs-wasm` import at the extracted directory.

To build it yourself, from the `wasm/` directory:

```bash
wasm-pack build --release --target web   # output in pkg/
```

## Usage

```ts
import init, { load, dump } from "marshal-rs-wasm";

await init();

const bytes = new Uint8Array(
  await (await fetch("./data.rvdata2")).arrayBuffer(),
);
const value = load(bytes);
console.log(value); // e.g. { __type: "array", __value: [1, { __type: "str", __value: "two" }] }

const out = dump(value); // Uint8Array of Marshal bytes
```

`load` returns an envelope (see [Envelope](#envelope)); `dump` turns it back into Marshal bytes. Every function is synchronous once `init` has resolved.

## Examples

### Editing a value and writing it back

```ts
value.__value.push({ __type: "str", __value: "three" });
const out = dump(value);
```

### Under Node or Bun

Pass the `.wasm` bytes to `init()` explicitly:

```ts
import { readFile } from "node:fs/promises";
import init, { load, dump } from "marshal-rs-wasm";

await init(
  await readFile(
    new URL(
      "./marshal_rs_wasm_bg.wasm",
      import.meta.resolve("marshal-rs-wasm"),
    ),
  ),
);
```

### Loading an RPG Maker save

A save file is several concatenated streams; `loadMany` returns one envelope per stream, and `dumpMany` writes them back as one file.

```ts
import { loadMany, dumpMany } from "marshal-rs-wasm";

const streams = loadMany(bytes);
const out = dumpMany(streams);
```

### Converting between Ruby versions

`load` with a `version` reads the data as that Ruby does; `dump` with a `version` writes what that Ruby writes, and `encoding` names the encoding for untagged strings and non-ASCII names.

```ts
const value = load(oldBytes, "1.8.7");
const bytes = dump(value, "4.0", "UTF-8");
```

### Handling errors

```ts
import { load, type MarshalError } from "marshal-rs-wasm";

try {
  load(bytes);
} catch (error) {
  const { code, offset } = error as MarshalError;
  console.error(code, offset);
}
```

## API

### Functions

```ts
export default function init(
  module_or_path?: InitInput | Promise<InitInput>,
): Promise<InitOutput>;
export function initSync(module: SyncInitInput): InitOutput;

export function load(
  bytes: Uint8Array | number[],
  version?: string | null,
): MarshalValue;
export function loadMany(
  bytes: Uint8Array | number[],
  version?: string | null,
): MarshalValue[];
export function dump(
  value: MarshalValue,
  version?: string | null,
  encoding?: string | null,
): Uint8Array;
export function dumpMany(
  values: MarshalValue[],
  version?: string | null,
  encoding?: string | null,
): Uint8Array;
```

- `init` loads the `.wasm` module and must resolve before anything else is called. `initSync` does the same synchronously, for bytes you already have.
- `load` parses one Marshal 4.8 stream. `loadMany` parses every stream concatenated in the input.
- `dump` serializes one envelope; `dumpMany` serializes an array of them, concatenated, and is the inverse of `loadMany`.
- `version` is a `RubyVersion` string, or omitted or `null` for none. With `load`, it makes the stream read as that Ruby does and refuses what that Ruby refuses. With `dump`, it rewrites the envelope into what that Ruby writes; the envelope is read as Ruby 4.0 data, and see [Ruby versions](../README.md#ruby-versions) for the rules.
- `encoding` is used only with a `version` of 1.9 or later, to give untagged strings and non-ASCII names that encoding. An empty string or `null` gives them none.

### Types

```ts
type MarshalValue = null | boolean | number | MarshalEnvelope;
type MarshalName =
  | string
  | Uint8Array
  | { __name: string | Uint8Array; __encoding: string | Uint8Array };
type RubyVersion =
  | "1.8.1"
  | "1.8.7"
  | "1.9.2"
  | "1.9.3"
  | "2.7"
  | "3.3"
  | "3.4"
  | "4.0";

interface MarshalError extends Error {
  code: string;
  offset?: number;
}
```

`MarshalEnvelope` is described in [Envelope](#envelope). `MarshalName` is a class, module, member or ivar name: a string, or its bytes when they are not valid UTF-8.

### Errors

Every function throws a `MarshalError`: an `Error` with a `code` and, where there is one, the byte `offset`.

| `code`                | Meaning                                                           | `offset` |
| --------------------- | ----------------------------------------------------------------- | -------- |
| `unexpected_eof`      | The input ends inside a value.                                    | yes      |
| `invalid_header`      | Not a Marshal 4.8 stream (bad 2-byte header).                     | -        |
| `invalid_tag`         | An unknown type tag.                                              | yes      |
| `symbol_table_full`   | The symbol table capacity is exceeded.                            | -        |
| `unknown_symbol_link` | A symbol link with no matching symbol.                            | -        |
| `unknown_object_link` | An object link with no matching object.                           | -        |
| `length_overflow`     | A declared length exceeds the remaining input.                    | -        |
| `negative_length`     | A negative length.                                                | yes      |
| `trailing_data`       | Bytes after the value, for `load` without a `version`.            | yes      |
| `empty_name`          | An empty class or module name.                                    | yes      |
| `unsupported`         | A construct the reader refuses, including what `version` refuses. | -        |
| `unknown_version`     | A `version` that is not in the `RubyVersion` list.                | -        |
| `invalid_envelope`    | The value given to `dump` is not an envelope.                     | -        |
| `unconvertible`       | The `version` given to `dump` cannot load the value.              | -        |

### Envelope

The envelope's keys, rules and errors are described in the root README's [`serde`](../README.md#serde) section. In JavaScript:

- `nil`, `true`, `false` and fixnums are `null`, `true`, `false` and a number.
- There is no base64: text and names that are not valid UTF-8 are a `Uint8Array`, as are `bytes` values and `regexp` sources. `dump` also accepts a base64 string or a number array.
- `dump` always emits fresh objects.

## License

Licensed under [WTFPL](https://www.wtfpl.net/).
