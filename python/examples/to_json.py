"""Write a Marshal file out as JSON, over the same envelope as the Rust `serde` support."""

import json
import sys
from pathlib import Path

import marshal_rs as mrs


if len(sys.argv) != 3:
    sys.exit("usage: to_json.py <input> <output.json>")
source, output = sys.argv[1:]

document = mrs.load(Path(source).read_bytes()).to_envelope()
with open(output, "x", encoding="utf-8") as file:
    # Binary payloads are `bytes`, written here as arrays of numbers.
    json.dump(document, file, ensure_ascii=False, indent=2, default=list)
