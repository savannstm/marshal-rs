import io
import unittest

import marshal_rs as m


class WireTests(unittest.TestCase):
    def test_packed_int(self):
        for value in [-(2**31), -65536, -124, -1, 0, 122, 123, 256, 2**31 - 1]:
            data = m.encode_int(value)
            self.assertEqual(m.packed_int_tail_len(data[0]), len(data) - 1)
            self.assertEqual(m.decode_int(data[0], data[1:]), value)
        with self.assertRaises(ValueError):
            m.decode_int(2, b"\x00")
        with self.assertRaises(OverflowError):
            m.encode_int(2**31)

    def test_tokens(self):
        w = m.Writer()
        w.write_header()
        w.write_array_header(3)
        w.write_nil()
        w.write_bool(True)
        w.write_bool(False)
        w.write_fixnum(-4)
        w.write_bignum(True, b"xy")
        w.write_float(b"-0")
        w.write_string_bytes(b"x")
        w.write_regexp(b"abc", m.REGEXP_MULTILINE)
        w.write_class_name(b"A")
        w.write_module_name(b"B", False)
        w.write_module_name(b"C", True)
        w.write_hash_header(1, True)
        w.write_symbol_new(b"name")
        w.write_symbol_link(0)
        w.write_object_link(0)
        w.write_extended_tag()
        w.write_symbol_link(0)
        w.write_uclass_tag()
        w.write_symbol_link(0)
        for tag in (m.Tag.STRUCT, m.Tag.OBJECT):
            w.write_tag(tag)
            w.write_symbol_link(0)
            w.write_len(0)
        for tag in (m.Tag.USER_MARSHAL, m.Tag.DATA, m.Tag.USER_DEF):
            w.write_byte(tag)
            w.write_symbol_link(0)
        w.write_chunk(b"body")
        w.write_ivar_wrap_tag()
        w.write_bytes(b"T")
        w.write_int(0)
        r = m.Reader(w.written())
        r.set_version("4.0")
        self.assertEqual(r.position, 2)
        expected = [
            ("begin_array", 3), ("nil", None), ("true", None), ("false", None),
            ("fixnum", -4), ("bignum", (True, b"xy")), ("float", b"-0"),
            ("str", b"x"), ("regexp", (b"abc", 4)), ("class", b"A"),
            ("module", b"B"), ("old_module", b"C"), ("begin_hash", (1, True)),
            ("symbol", b"name"), ("symbol", b"name"), ("link", 0),
            ("begin_extended", b"name"), ("begin_uclass", b"name"),
            ("begin_struct", (b"name", 0)), ("begin_object", (b"name", 0)),
            ("begin_user_marshal", b"name"), ("begin_data", b"name"),
            ("user_defined", (b"name", b"body")), ("begin_ivar", None), ("true", None),
        ]
        for token in expected:
            self.assertEqual(next(r), token)
        self.assertEqual(r.next_ivar_count(), 0)
        self.assertEqual(r.remaining, 0)
        self.assertEqual(list(r), [])
        with self.assertRaises(m.ReadError) as exc:
            r.next_token()
        self.assertEqual(exc.exception.code, "unexpected_eof")

    def test_symbols(self):
        data = b'\x04\x08I:\x06x\x06:\x0dencoding"\x09SJIST;\x00'
        r = m.Reader(data)
        self.assertEqual(r.next_symbol(), b"x")
        self.assertEqual(r.last_symbol, 0)
        self.assertEqual(r.last_symbol_encoding, m.SymbolEncoding("named", b"SJIS"))
        self.assertFalse(r.last_symbol_wrapped)
        self.assertEqual(r.next_token(), m.Token("true"))
        self.assertEqual(r.last_symbol_encoding.value, b"SJIS")
        self.assertEqual(r.next_symbol(), b"x")
        self.assertEqual(r.last_symbol_encoding.kind, "bare")
        with self.assertRaises(m.ReadError) as exc:
            m.Reader(data, symbol_capacity=1).next_symbol()
        self.assertEqual(exc.exception.code, "symbol_table_full")

        class Table:
            def __init__(self):
                self.spans = []

            def push(self, span):
                self.spans.append(span)
                return len(self.spans) - 1

            def get(self, index):
                return self.spans[index]

        table = Table()
        self.assertEqual(len(list(m.Reader(data, symbols=table))), 3)
        self.assertEqual(table.spans[0], m.Span(5, 1))
        with self.assertRaises(IndexError):
            next(m.Reader(b"\x04\x08;\x06", symbols=Table()))
        with self.assertRaises(ValueError):
            m.Reader(data, symbol_capacity=1, symbols=table)

        class FailingPush:
            def push(self, span):
                raise RuntimeError("push boom")

            def get(self, index):
                return None

        with self.assertRaisesRegex(RuntimeError, "push boom"):
            next(m.Reader(b"\x04\x08:\x06a", symbols=FailingPush()))

    def test_output(self):
        w = m.Writer(capacity=2)
        w.write_header()
        with self.assertRaises(m.WriteError):
            w.write_nil()
        self.assertEqual(w.written(), b"\x04\x08")
        with self.assertRaises(OverflowError):
            w.write_len(2**31)
        with self.assertRaises(OverflowError):
            w.write_array_header(2**31)
        with self.assertRaises(OverflowError):
            w.write_hash_header(2**31, False)
        with self.assertRaises(OverflowError):
            w.write_symbol_link(2**31)
        with self.assertRaises(OverflowError):
            w.write_object_link(2**31)
        with self.assertRaises(ValueError):
            m.Writer(capacity=4, sink=io.BytesIO())

        class Partial(io.BytesIO):
            def write(self, data):
                return super().write(data[:1])

        out = Partial()
        w = m.Writer(sink=out)
        with self.assertRaises(ValueError):
            w.written()
        w.write_header()
        w.write_string_bytes(b"abc")
        self.assertEqual(m.load(out.getvalue()).root.as_bytes(), b"abc")
        out.close()
        with self.assertRaises(ValueError):
            w.write_nil()

        class BadSink:
            def __init__(self, result):
                self.result = result

            def write(self, data):
                return self.result

        for bad in (0, 99):
            with self.assertRaises(m.WriteError):
                m.Writer(sink=BadSink(bad)).write_header()
        with self.assertRaises(ValueError):
            m.Writer().write_tag(0)

    def test_errors(self):
        with self.assertRaises(m.ReadError) as exc:
            m.load_many(b"\x04\x080\x04\x08?")
        self.assertEqual(exc.exception.byte, ord("?"))
        self.assertEqual(exc.exception.offset, 2)
        with self.assertRaises(m.ReadError) as exc:
            m.load(b"\x04\x08@\x00")
        self.assertEqual(exc.exception.index, 0)
        with self.assertRaises(m.ReadError):
            m.Reader(b"")
        with self.assertRaises(m.ReadError) as exc:
            m.load(b"\x04\x08[\xfa")
        self.assertEqual(exc.exception.code, "negative_length")
        self.assertEqual(exc.exception.value, -1)
        self.assertEqual(exc.exception.offset, 3)
        with self.assertRaises(m.ReadError) as exc:
            m.load(b"\x04\x08I:\x06a\x06:\x0dencodingi\x06")
        self.assertEqual(exc.exception.code, "unsupported")
        self.assertTrue(exc.exception.reason)
