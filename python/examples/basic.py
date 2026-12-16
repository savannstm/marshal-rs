import marshal_rs as mrs

# Ruby Marshal.dump([1, 2, 3])
arena = mrs.load(bytes.fromhex("04 08 5b 08 69 06 69 07 69 08"))
arena.root.set_array_fixnum(0, 42)
copy = mrs.load(mrs.dump(arena))
values = [value.as_int() for value in copy.root.array()]
assert values == [42, 2, 3]
print(values)
