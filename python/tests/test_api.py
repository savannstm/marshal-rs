import ast
from importlib.metadata import version
from importlib.resources import files
import unittest

import marshal_rs as m


class PublicApiTests(unittest.TestCase):
    def test_installed_signatures_cover_native_api(self):
        self.assertEqual(m.__version__, version("marshal-rs"))
        stub = files(m).joinpath("_native.pyi").read_text(encoding="utf-8")
        for node in ast.parse(stub).body:
            if isinstance(node, ast.FunctionDef):
                self.assertTrue(callable(getattr(m, node.name)))
            if isinstance(node, ast.ClassDef) and node.name in {"Arena", "Value", "Reader", "Writer"}:
                cls = getattr(m, node.name)
                names = {item.name for item in node.body if isinstance(item, ast.FunctionDef)}
                names.update(item.target.id for item in node.body if isinstance(item, ast.AnnAssign))
                self.assertEqual({n for n in names if not n.startswith("_")},
                                 {n for n in dir(cls) if not n.startswith("_")})
                for dunder in (n for n in names if n.startswith("__") and n.endswith("__")):
                    self.assertTrue(hasattr(cls, dunder), f"{node.name}.{dunder} missing at runtime")

    def test_enums_match_the_core(self):
        self.assertEqual([int(kind) for kind in m.Kind], list(range(m.KIND_COUNT)))
        self.assertEqual(sorted(int(tag) for tag in m.Tag), list(m.TAG_BYTES))
        self.assertEqual([version.value for version in m.RubyVersion], m.RUBY_VERSIONS)

    def test_representations(self):
        a = m.Arena()
        examples = [
            a.push_nil(), a.push_bool(True), a.push_bool(False), a.push_int(1),
            a.push_int(1 << 30), a.push_f64(1.5), a.push_bytes(b"a"), a.push_string("a"),
            a.push_symbol(b"x"), a.push_regexp(b"x", 0), a.push_array([]), a.push_hash([]),
            a.push_struct(b"S", []), a.push_object(b"O", []), a.push_class(b"C"), a.push_module(b"M"),
        ]
        self.assertEqual([v.kind for v in examples], list(m.Kind))
        self.assertTrue(examples[1].as_bool())
        self.assertTrue(examples[10].is_empty())
        self.assertEqual(len(examples[10]), 0)
        self.assertEqual(m.Tag(ord("[")), m.Tag.ARRAY)
        self.assertEqual(m.load_many(b""), [])
        self.assertEqual(m.dump_many([]), b"")
        self.assertFalse(examples[0] == None)
        self.assertTrue(examples[0] != 1)
        self.assertTrue(bool(examples[0]))
        self.assertTrue(bool(a))
        self.assertIs(a.__bool__(), True)
        self.assertNotIn(-1, a)
        self.assertNotIn(1 << 32, a)
