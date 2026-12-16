"""Rewrite a Ruby 1.8 file into what Ruby 4.0 writes."""

import sys
from pathlib import Path

import marshal_rs as mrs


if len(sys.argv) != 4:
    sys.exit("usage: convert.py <ruby-1.8-file> <output> <text encoding>")
source, output, encoding = sys.argv[1:]

arena = mrs.load(Path(source).read_bytes(), version="1.8.7")
# Nothing is transcoded: `encoding` names what the old strings already are, e.g. Shift_JIS.
arena.convert_to("4.0", untagged=encoding.encode("ascii"))
with open(output, "xb") as file:
    file.write(mrs.dump(arena))
