"""Build an object with a string and a bignum, serialize it and read its members back."""

import marshal_rs as mrs


arena = mrs.Arena()
number = mrs.decimal_to_le_bytes("18446744073709551616")
assert number is not None
arena.root = arena.push_object(b"Actor", [
    (b"@name", arena.push_string("Alice")),
    (b"@gold", arena.push_bignum(*number)),
])

loaded = mrs.load(mrs.dump(arena))
for name, value in loaded.root.members():
    print(f"{name.decode()}: {value.kind.name}")
