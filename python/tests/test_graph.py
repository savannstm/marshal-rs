import gc
import json
import math
import subprocess
import sys
import unittest
from concurrent.futures import ThreadPoolExecutor

import marshal_rs as m


class GraphTests(unittest.TestCase):
    def test_shared_and_cyclic(self):
        a = m.Arena()
        self.assertEqual(m.dump(a), b"\x04\x080")
        v = a.push_string("one")
        a.root = a.push_array([v, v, a.root])
        self.assertTrue(a.root.set_array_value(2, a.root).is_nil())
        root = m.load(m.dump(a)).root
        gc.collect()
        self.assertEqual(root.at(2), root)
        self.assertIs(root.at(0).arena, root.arena)
        self.assertEqual(root.arena[root.id], root)
        self.assertIn(root.id, root.arena)
        self.assertEqual(len(set(root.array())), 2)
        old = root.at(0).set_string_text("two")
        self.assertEqual(root.arena.blob(old), b"one")
        self.assertEqual(root.at(1).as_str(), "two")
        self.assertEqual(root.set_array_string(0, "other"), root.at(1))
        self.assertEqual(root.at(1).as_str(), "two")
        self.assertIsNone(root.at(3))
        with self.assertRaises(ValueError):
            root.set_array_value(0, v)
        with self.assertRaises(ValueError):
            a.root = root
        with self.assertRaises(ValueError):
            a.push_array([root])
        for access, size in [(a.__getitem__, len(a)), (a.blob, a.blob_count), (a.symbol_bytes, a.symbol_count)]:
            with self.assertRaises(IndexError):
                access(size)

    def test_members(self):
        a = m.Arena()
        obj = a.push_object(b"Player", [(b"@hp", a.push_fixnum(2))])
        self.assertEqual(obj.class_name(), b"Player")
        self.assertEqual(a.symbol_str(obj.class_id), "Player")
        self.assertEqual(a.symbol_encoding(obj.class_id), m.ENCODING_ASCII_8BIT)
        self.assertEqual(a.symbol_effective_encoding(obj.class_id), m.ENCODING_US_ASCII)
        self.assertIsNone(a.symbol_unusual_tag(obj.class_id))
        self.assertIsNone(a.symbol_custom_encoding(obj.class_id))
        self.assertEqual(obj.get("hp"), obj.get(b"@hp"))
        self.assertEqual(obj.get("hp").set_fixnum(7), 2)
        self.assertEqual(list(obj.members()), [(b"@hp", obj.get("hp"))])
        arr = a.push_array([obj.get("hp")])
        for suffix, data in [("bool", False), ("symbol", b"abc"), ("string", "a"),
                             ("bytes", b"\xff"), ("fixnum", 42), ("value", a.root)]:
            prev = obj.get("hp")
            self.assertEqual(getattr(obj, "set_member_" + suffix)(b"hp", data), prev)
            prev = arr.at(0)
            self.assertEqual(getattr(arr, "set_array_" + suffix)(0, data), prev)
            self.assertEqual(obj.get("hp").to_envelope(), arr.at(0).to_envelope())
        self.assertIsNone(obj.get("missing"))
        with self.assertRaises(ValueError):
            obj.set_member_string(b"missing", "x")
        self.assertEqual(a.push_struct(b"Pos", [(b"x", obj)]).get("x"), obj)

    def test_hash(self):
        a = m.Arena()
        key = a.push_symbol(b"hp")
        val = a.push_int(3)
        h = a.push_hash([(key, val), (key, a.root)], default=a.root)
        self.assertEqual(h.lookup(m.Arena().push_symbol(b"hp")), val)
        self.assertEqual(h.lookup_symbol("hp"), val)
        self.assertIn(b"hp", h.symbol_index())
        self.assertEqual(list(h.entries()), [(key, val), (key, a.root)])
        self.assertEqual(h.set_hash_default(val), a.root)
        self.assertEqual(h.default_value(), val)
        self.assertEqual(h.set_hash_key(1, val), key)
        self.assertEqual(h.set_hash_value(0, key), val)
        h.set_user_class(b"MyHash")
        h.set_compare_by_identity()
        self.assertTrue(h.compare_by_identity())
        self.assertTrue(h.is_user_class())
        h.clear_user_class()
        self.assertFalse(h.is_user_class())
        num = a.push_fixnum(1)
        with self.assertRaises(ValueError):
            num.set_user_class(b"Bad")
        with self.assertRaises(ValueError):
            num.set_compare_by_identity()
        with self.assertRaises(ValueError):
            h.set_fixnum(5)
        with self.assertRaises(ValueError):
            num.set_hash_default(val)
        with self.assertRaises(ValueError):
            a.push_string("a").push_extra_ivar(b"E", a.push_bool(True))

    def test_wrappers(self):
        a = m.Arena()
        data = a.push_bytes(b"\xff")
        data.set_user_defined(b"Example")
        self.assertTrue(data.is_user_defined())
        for make, check in [(a.push_user_marshal, "is_user_marshal"), (a.push_data, "is_data")]:
            wrapper = make(b"Wrapper", data)
            wrapper.push_extension(b"Mod")
            wrapper.push_extra_ivar(b"@a", a.root)
            self.assertTrue(getattr(wrapper, check)())
            self.assertEqual(wrapper.body(), data)
            self.assertEqual(wrapper.as_bytes(), b"\xff")
            self.assertEqual(wrapper.extensions(), [b"Mod"])
            self.assertEqual(a.symbol_bytes(wrapper.extension_ids()[0]), b"Mod")
            self.assertEqual(wrapper.extra_ivars(), [(b"@a", a.root)])
            a.root = wrapper
            self.assertEqual(m.load(m.dump(a)).root.body().as_bytes(), b"\xff")

    def test_numbers(self):
        a = m.Arena()
        for n in [0, 2**30-1, -(2**30), 2**30, -(2**64), 2**40000]:
            a.root = a.push_int(n)
            self.assertEqual(m.load(m.dump(a)).root.as_int(), n)
        self.assertIsNone(a.root.as_bigint_decimal())
        big = a.push_bignum(True, b"\x01\x02")
        self.assertEqual(big.as_bignum_bytes(), (True, b"\x01\x02"))
        self.assertEqual(big.as_bigint_decimal(), "-513")
        self.assertEqual(m.le_bytes_to_decimal(*m.decimal_to_le_bytes("-513")), "-513")
        self.assertIsNone(m.le_bytes_to_decimal(False, b"\x01" * (m.MAX_CONVERTIBLE_BYTES + 1)))
        self.assertEqual(big.take_bignum_magnitude(), b"\x01\x02")
        self.assertEqual(big.as_i64(), 0)
        self.assertTrue(math.isnan(a.push_f64(math.nan).as_f64()))
        self.assertEqual(a.push_float(b"inf").as_float_text(), b"inf")
        self.assertEqual(math.copysign(1, a.push_f64(-0.0).as_f64()), -1)
        for mode in [True, False, None]:
            a.mantissa_bytes = mode
            self.assertIs(a.mantissa_bytes, mode)

    def test_encodings_and_take(self):
        a = m.Arena()
        s = a.push_str_with_encoding_name(b"\xff", b"custom")
        self.assertIsNone(s.as_str())
        self.assertEqual(s.custom_encoding(), b"custom")
        self.assertEqual(s.encoding_name(), b"custom")
        s.set_encoding_name(b"UTF-8")
        s.set_str_content(b"abc")
        self.assertEqual(s.as_str(), "abc")
        s.set_encoding(m.ENCODING_ASCII_8BIT)
        s.set_bytes_content(b"xyz")
        s.set_str_with_encoding(b"text", m.ENCODING_UTF_8)
        self.assertEqual(s.take_bytes_content(), b"text")
        self.assertEqual(s.as_bytes(), b"")
        self.assertEqual(a.push_str_with_encoding(b"X", 74).encoding_id(), 74)
        sym_custom = a.push_symbol_with_encoding_name(b"\xff", b"X")
        self.assertEqual(sym_custom.as_symbol_bytes(), b"\xff")
        self.assertEqual(sym_custom.custom_encoding(), b"X")
        self.assertIsNone(a.push_symbol_with_encoding(b"abc", 74).custom_encoding())
        self.assertIsNone(a.push_fixnum(1).custom_encoding())
        self.assertEqual(a.push_symbol_with_encoding(b"abc", 74).symbol_tag(), 74)
        self.assertEqual(m.encoding_name(m.encoding_id(b"UTF-8")), b"UTF-8")
        self.assertEqual(m.default_symbol_encoding(b"abc"), m.ENCODING_ASCII_8BIT)
        self.assertEqual(m.ENCODING_NAMES[74], b"UTF-8")
        self.assertEqual(a.push_regexp(b".", 1).as_regexp(), (b".", 1))
        regex = a.push_regexp_with_encoding_name(b"a", 0, b"UTF-8")
        self.assertIsNone(regex.custom_encoding())
        self.assertEqual(a.push_regexp_with_encoding_name(b"a", 0, b"MyRegexEnc").custom_encoding(), b"MyRegexEnc")
        self.assertEqual(regex.take_regexp_source(), b"a")
        module = a.push_module(b"Mod", old=True)
        self.assertTrue(module.is_old_module())
        self.assertEqual(module.take_module_path(), b"Mod")
        self.assertTrue(module.is_nil())
        cls = a.push_class(b"Cls")
        self.assertEqual(cls.as_path(), cls.take_class_path())
        self.assertTrue(cls.is_nil())

    def test_versions(self):
        data = b'\x04\x08"\x07\xc3\xa9'
        for version in m.RubyVersion:
            a = m.load(data + b"x", version=version)
            self.assertEqual(a.version, version)
            self.assertEqual(m.Arena(version).version, version)
            self.assertEqual(m.dump_many(m.load_many(data * 2, version=version)), data * 2)
        with self.assertRaises(m.ReadError) as exc:
            m.load(data + b"x")
        self.assertEqual(exc.exception.code, "trailing_data")
        self.assertEqual(exc.exception.offset, len(data))
        a = m.load(data, version="1.8.7")
        a.convert_to("4.0", untagged=b"UTF-8")
        self.assertEqual(a.root.as_str(), "é")
        with self.assertRaises(ValueError):
            m.Arena("3.2")
        a.root = a.push_symbol(b"")
        before = m.dump(a)
        with self.assertRaises(m.ConvertError) as exc:
            a.convert_to("1.8.7")
        self.assertTrue(exc.exception.reason)
        self.assertEqual(exc.exception.value, a.root.id)
        self.assertEqual(m.dump(a), before)

    def test_envelopes(self):
        a = m.Arena()
        raw = a.push_bytes(b"\xff")
        a.root = a.push_array([raw, raw])
        for binary in m.BinaryMode:
            doc = a.to_envelope(binary=binary)
            if binary == "base64":
                doc = json.loads(json.dumps(doc))
                self.assertEqual(doc, a.root.to_envelope())
            else:
                self.assertEqual(doc["__value"][0]["__value"], b"\xff")
            root = m.Arena.from_envelope(doc).root
            self.assertNotEqual(root.at(0), root.at(1))
            self.assertEqual(root.at(0).as_bytes(), b"\xff")
        with self.assertRaises(m.EnvelopeError):
            m.Arena.from_envelope({"__type": "invalid"})

    def test_depth_and_malformed_inputs(self):
        subprocess.run([sys.executable, "-c", """
import marshal_rs as m
doc = {"__type": "array"}
doc["__value"] = [doc]
for fn in [m.load(b'\\x04\\x08[\\x06@\\x00').to_envelope,
           lambda: m.Arena.from_envelope(doc)]:
    try:
        fn()
    except m.EnvelopeError:
        continue
    raise AssertionError("cycle accepted")
data = b'\\x04\\x08' + b'[\\x06' * 10000 + b'0'
assert m.dump(m.load(data)) == data
for end in range(100):
    try:
        m.load(data[:end])
    except m.ReadError:
        continue
    raise AssertionError("truncation accepted")
"""], check=True, timeout=30)

    def test_threads(self):
        a = m.load(b"\x04\x08[\x06T")
        with ThreadPoolExecutor(4) as executor:
            self.assertEqual(list(executor.map(m.dump, [a] * 50)), [b"\x04\x08[\x06T"] * 50)

    def test_builders_take_any_iterable(self):
        a = m.Arena()
        x, y = a.push_fixnum(1), a.push_fixnum(2)
        array = a.push_array(iter([x, y]))
        self.assertEqual(a.push_array(array.array()).at(1), y)
        table = a.push_hash({x: y}.items())
        self.assertEqual(a.push_hash(table.entries()).entry_at(0), (x, y))
        record = a.push_object(b"O", ((name, value) for name, value in [(b"@a", x)]))
        self.assertEqual(a.push_struct(b"S", record.members()).member_at(0), (b"@a", x))
        with self.assertRaises(TypeError):
            a.push_array(iter([1]))

    def test_lookup_edges(self):
        a = m.Arena()
        hit = a.push_string("hit")

        def table(key):
            return a.push_hash([(key, hit)])

        self.assertEqual(table(a.push_f64(0.0)).lookup(a.push_f64(-0.0)), hit)
        self.assertEqual(table(a.push_f64(float("nan"))).lookup(a.push_f64(float("nan"))), hit)
        for edge in (2**63 - 1, -(2**63), 2**63, -(2**63) - 1):
            self.assertEqual(table(a.push_int(edge)).lookup(a.push_int(edge)), hit)
            self.assertIsNone(table(a.push_int(edge)).lookup(a.push_int(edge + 1)))

        def nested(depth):
            value = a.push_nil()
            for _ in range(depth):
                value = a.push_array([value])
            return value

        self.assertEqual(table(nested(m.MAX_EQ_DEPTH)).lookup(nested(m.MAX_EQ_DEPTH)), hit)
        self.assertIsNone(table(nested(m.MAX_EQ_DEPTH + 1)).lookup(nested(m.MAX_EQ_DEPTH + 1)))

        def cycle():
            value = a.push_array([a.push_nil()])
            value.set_array_value(0, value)
            return value

        self.assertIsNone(table(cycle()).lookup(cycle()))
