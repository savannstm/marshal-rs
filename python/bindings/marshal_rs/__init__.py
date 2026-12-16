"""Read, construct and edit Ruby Marshal 4.8 data."""

from enum import IntEnum as _IntEnum, Enum as _Enum
from typing import NamedTuple as _NamedTuple, Protocol as _Protocol

from ._native import (
    __version__ as __version__,
    Arena as Arena,
    Value as Value,
    Reader as Reader,
    Writer as Writer,
    MarshalError as MarshalError,
    ReadError as ReadError,
    ConvertError as ConvertError,
    WriteError as WriteError,
    EnvelopeError as EnvelopeError,
    load as load,
    load_many as load_many,
    dump as dump,
    dump_many as dump_many,
    encoding_id as encoding_id,
    encoding_name as encoding_name,
    default_symbol_encoding as default_symbol_encoding,
    encode_int as encode_int,
    decode_int as decode_int,
    packed_int_tail_len as packed_int_tail_len,
    decimal_to_le_bytes as decimal_to_le_bytes,
    le_bytes_to_decimal as le_bytes_to_decimal,
    ENCODING_ASCII_8BIT as ENCODING_ASCII_8BIT,
    ENCODING_CUSTOM as ENCODING_CUSTOM,
    ENCODING_US_ASCII as ENCODING_US_ASCII,
    ENCODING_UTF_8 as ENCODING_UTF_8,
    MAJOR_VERSION as MAJOR_VERSION,
    MINOR_VERSION as MINOR_VERSION,
    SIGN_POSITIVE as SIGN_POSITIVE,
    SIGN_NEGATIVE as SIGN_NEGATIVE,
    REGEXP_IGNORE_CASE as REGEXP_IGNORE_CASE,
    REGEXP_EXTENDED as REGEXP_EXTENDED,
    REGEXP_MULTILINE as REGEXP_MULTILINE,
    MAX_CONVERTIBLE_DIGITS as MAX_CONVERTIBLE_DIGITS,
    MAX_CONVERTIBLE_BYTES as MAX_CONVERTIBLE_BYTES,
    MAX_NESTING as MAX_NESTING,
    MAX_EQ_DEPTH as MAX_EQ_DEPTH,
    NO_SYM as NO_SYM,
    ENCODING_NAMES as ENCODING_NAMES,
)


class RubyVersion(str, _Enum):
    V1_8_1 = "1.8.1"
    V1_8_7 = "1.8.7"
    V1_9_2 = "1.9.2"
    V1_9_3 = "1.9.3"
    V2_7 = "2.7"
    V3_3 = "3.3"
    V3_4 = "3.4"
    V4_0 = "4.0"


class BinaryMode(str, _Enum):
    BASE64 = "base64"
    BYTES = "bytes"


class Kind(_IntEnum):
    NIL = 0
    TRUE = 1
    FALSE = 2
    FIXNUM = 3
    BIGNUM = 4
    FLOAT = 5
    BYTES = 6
    STR = 7
    SYMBOL = 8
    REGEXP = 9
    ARRAY = 10
    HASH = 11
    STRUCT = 12
    OBJECT = 13
    CLASS = 14
    MODULE = 15


class Tag(_IntEnum):
    NIL = ord('0')
    TRUE = ord('T')
    FALSE = ord('F')
    FIXNUM = ord('i')
    EXTENDED = ord('e')
    U_CLASS = ord('C')
    OBJECT = ord('o')
    DATA = ord('d')
    USER_DEF = ord('u')
    USER_MARSHAL = ord('U')
    FLOAT = ord('f')
    BIGNUM = ord('l')
    STRING = ord('"')
    REGEXP = ord('/')
    ARRAY = ord('[')
    HASH = ord('{')
    HASH_DEFAULT = ord('}')
    STRUCT = ord('S')
    MODULE_OLD = ord('M')
    CLASS = ord('c')
    MODULE = ord('m')
    SYMBOL = ord(':')
    SYM_LINK = ord(';')
    IVAR = ord('I')
    LINK = ord('@')


class Span(_NamedTuple):
    offset: int
    len: int


class SymbolTable(_Protocol):
    def push(self, span: Span) -> int: ...
    def get(self, index: int) -> Span | None: ...


class SymbolEncoding(_NamedTuple):
    kind: str
    value: bytes | int | None = None


class Token(_NamedTuple):
    kind: str
    value: bytes | int | tuple[bool, bytes] | tuple[int, bool] | tuple[bytes, int] | tuple[bytes, bytes] | None = None


def _items(at):
    index = 0
    while (item := at(index)) is not None:
        yield item
        index += 1
