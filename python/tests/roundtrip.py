"""Run Ruby's fixture verifier against bytes produced by the installed wheel."""

import subprocess
import tempfile
from pathlib import Path

import marshal_rs as m


fixtures = Path(__file__).resolve().parents[2] / "tests" / "fixtures"
with tempfile.TemporaryDirectory() as tmp:
    source = Path(tmp) / "source"
    output = Path(tmp) / "output"
    output.mkdir()
    subprocess.run(["ruby", fixtures / "generate.rb", source], check=True)
    files = list(source.glob("*.bin"))
    assert files
    for path in files:
        data = m.dump_many(m.load_many(path.read_bytes()))
        m.load_many(data)
        (output / path.name).write_bytes(data)
    subprocess.run(["ruby", fixtures / "verify.rb", fixtures / "classes.rb", source, output], check=True)
