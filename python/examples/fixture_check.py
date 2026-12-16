"""Load every RPG Maker XP, VX and VX Ace data file under a directory, dump it back and report
whether the bytes match. A second directory also receives every re-dumped file."""

import sys
from pathlib import Path

import marshal_rs as mrs


if not 2 <= len(sys.argv) <= 3:
    sys.exit("usage: fixture_check.py <dir> [out_dir]")
root = Path(sys.argv[1])
out_dir = Path(sys.argv[2]) if len(sys.argv) == 3 else None

files = sorted(path for path in root.rglob("*") if path.suffix in (".rxdata", ".rvdata", ".rvdata2"))
exact = differs = failed = 0
for path in files:
    data = path.read_bytes()
    try:
        dumped = mrs.dump(mrs.load(data))
    except mrs.MarshalError as error:
        failed += 1
        print(f"ERROR   {path}: {error}")
        continue
    if dumped == data:
        exact += 1
        print(f"EXACT   {path} ({len(data)} bytes)")
    else:
        differs += 1
        print(f"DIFFERS {path} (orig={len(data)} redump={len(dumped)})")
    if out_dir is not None:
        destination = out_dir / path.relative_to(root)
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(dumped)

print(f"\n{exact} exact, {differs} differ, {failed} failed (of {len(files)})")
if failed:
    sys.exit("some fixtures failed to load")
