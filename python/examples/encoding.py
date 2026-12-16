"""Tag bytes as Shift_JIS and read the tag back."""

import marshal_rs as mrs


arena = mrs.Arena()
# "テスト" in Shift_JIS.
text = arena.push_bytes("テスト".encode("shift_jis"))
# Tagging never touches the bytes.
text.set_encoding_name(b"Shift_JIS")
arena.root = text

root = mrs.load(mrs.dump(arena)).root
data = root.as_bytes()
assert data is not None
print(root.encoding_name(), len(data), "bytes")
