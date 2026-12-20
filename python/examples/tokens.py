"""Read a stream token by token and write an edited copy into a bounded buffer."""

import marshal_rs as mrs


# Ruby Marshal.dump([1, 2, true])
reader = mrs.Reader(b"\x04\x08[\x08i\x06i\x07T")
writer = mrs.Writer(capacity=32)
writer.write_header()

array = reader.next_token()
assert array.kind == "begin_array" and isinstance(array.value, int)
writer.write_array_header(array.value)
# Copy the array, adding one to every integer.
for _ in range(array.value):
    token = reader.next_token()
    if token.kind == "fixnum" and isinstance(token.value, int):
        writer.write_fixnum(token.value + 1)
    elif token.kind in ("true", "false"):
        writer.write_bool(token.kind == "true")
    elif token.kind == "nil":
        writer.write_nil()
    else:
        raise ValueError(f"unexpected {token.kind}")

assert mrs.load(writer.written()).to_envelope()["__value"] == [2, 3, True]
print(writer.written().hex())
