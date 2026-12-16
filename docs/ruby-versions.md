# Ruby version differences in the Marshal format

How Ruby 1.8.1, 1.8.7, 1.9.2, 1.9.3, 2.7.8, 3.3.14, 3.4.13 and 4.0.10 differ in what `Marshal.load` does with a stream and
what `Marshal.dump` writes. Measured on Windows builds (1.8 and 1.9 are 32-bit MinGW, the rest 64-bit).

## Reproducing

```sh
ruby tests/ruby_versions/run.rb <ruby> <ruby> ...   # name every interpreter to compare
```

The reproducers are in [`tests/ruby_versions/`](../tests/ruby_versions/). `run.rb` writes [`results.txt`](../tests/ruby_versions/results.txt), which groups the versions that answer alike. The ids in the tables below
(`L01`, `D33`, ...) are the ids there.

| File | What it reproduces |
|---|---|
| [`probe.rb`](../tests/ruby_versions/probe.rb) | `L` loads of crafted bytes, `D` dumps, `S` behaviour shared by all versions, `X` further loads |
| [`classes.rb`](../tests/ruby_versions/classes.rb) | Which core and stdlib objects can be dumped at all (`D78`) |
| [`isolated.rb`](../tests/ruby_versions/isolated.rb) | Huge lengths, nesting depth, instance variable order: one process each |
| [`float_tails.rb`](../tests/ruby_versions/float_tails.rb) | Whether the text of an old float is its value without the mantissa tail |
| [`cross_dump.rb`](../tests/ruby_versions/cross_dump.rb), [`cross_load.rb`](../tests/ruby_versions/cross_load.rb), [`cross_defs.rb`](../tests/ruby_versions/cross_defs.rb) | What each version makes of what each version dumped |
| [`run.rb`](../tests/ruby_versions/run.rb) | Runs all of the above |

In the tables "all" means all eight versions, and `3.3+` means 3.3.14, 3.4.13 and 4.0.10.

## Load: crafted input

| Id | Input | 1.8.1 | 1.8.7 | 1.9.2, 1.9.3 | 2.7.8 | 3.3.14 | 3.4.13, 4.0.10 |
|---|---|---|---|---|---|---|---|
| L01 | Bignum sign byte other than `+`/`-` | negative | negative | negative | positive | positive | `invalid Bignum sign` |
| L02 | Bignum of length 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| L03 | Negative bignum length | `negative string size` | same | same | same | `negative length` | `negative length` |
| L04 | Bignum with leading zero shorts, or fitting a Fixnum | normalised | same | same | same | same | same |
| L05 | Negative array length | `negative array size` | same | same | same | `negative length` | `negative length` |
| L05 | Negative hash length | `marshal data too short` | same | same | `RuntimeError: st_table too big` | `negative length` | `negative length` |
| L05 | Negative string length | `negative string size` | same | same | same | same | same |
| L05 | Negative instance variable count | loads, no ivars | same | same | same | same | same |
| L06 | Array claiming 2^31-1 elements | `NoMemoryError` | `array size too big` | `array size too big` | `array size too big` | `marshaled data too big` | `marshaled data too big` |
| L06 | Hash claiming 2^31-1 entries | `marshal data too short` | same | same | no answer in 60 s | `marshaled data too big` | `marshaled data too big` |
| L06 | String claiming 2^31-1 bytes | `marshal data too short` | same | same | same | same | same |
| L10 | Format 4.0 and 4.7 | accepted | same | same | same | same | same |
| L10 | Format 4.9, 3.8, 5.8 | `TypeError` | same | same | same | same | same |
| L11 | Bytes after the value | ignored | same | same | same | same | same |
| L13 | 5-byte int of magnitude 2^30 or more | wraps (2^30 -> -2^30) | wraps | wraps | read correctly | wraps | wraps |

L13 depends on the platform as well: see [Platform](#platform).

### Float text

| Id | Text | Result |
|---|---|---|
| L07 | `nan`, `inf`, `-inf` | those values, on all |
| L07 | `NaN`, `Infinity`, `+inf`, `INF`, `abc`, empty | 0.0 on all |
| L07 | `-Infinity`, `-nan` | -0.0 on 1.8.1, 0.0 on the others |
| L07 | A numeric start: `1.5abc`, `1_000`, ` 1.5`, `1.`, `.5` | the number it starts with (1.5, 1, 1.5, 1, 0.5), on all |
| L07 | `0x10` | 0.0 on 1.8, 16.0 on 1.9.2 and later |
| L07 | `0x1.8` (a fraction without a `p` exponent) | 0.0 on 1.8; 1.5 on 1.9.2, 3.4 and later; 0.0 from 1.9.3 to 3.3 |
| L08 | Bytes after a NUL (the mantissa tail) | **added to the value, identically on all**: `1.5\0\xff\xfe` is 1.5000000000145515 |
| L14 | Large and tiny values, 1.8.1 only | `1e300`, `1e308` load as NaN; the largest double as Inf; `5e-324` and `2.2250738585072014e-308` as 0; `1.0000000000000001e+300` one bit high |

### Regexp option bits (L09)

| Option byte | 1.8 | 1.9.2 and later |
|---|---|---|
| `0xff` | `/mix` (options 7) | `/mixn` (options 55) |
| `0x10` | `/n` | no flag shown, options 16 (fixed encoding) |
| `0x20` | `/e` | `/n` |
| `0x40` | `/u` | dropped |
| `0x80`, `0x08` | dropped | dropped |

## Load: instance variables, `extend`, names

| Id | Input | 1.8 | 1.9.2, 1.9.3 | 2.7.8 | 3.3+ |
|---|---|---|---|---|---|
| X01 | Ivar on `nil`, `true`, a fixnum, a float, a bignum | loads | loads | `FrozenError` | `FrozenError` |
| X01 | Ivar on a symbol | loads | loads | loads | loads |
| X02 | `extend` on a float | loads | loads | `TypeError` | `TypeError` |
| X02 | `extend` on `nil` | loads | loads | loads | loads |
| X02 | `extend` on a fixnum | `TypeError` | `TypeError` | `TypeError` | `TypeError` |
| X03 | Non-ASCII class or module reference, bare `c` / `m` | loads | fails | fails | fails |
| X03 | Non-ASCII class or module reference, `Ic…E` / `Im…E` | loads | fails | fails | loads |
| X03 | ASCII class reference with an `E` ivar | loads | loads | `TypeError` | loads |
| X04 | Object whose non-ASCII class name is bare | loads | `EncodingError` | fails | fails |
| X04 | Object whose non-ASCII class name is tagged | `marshal data too short` | loads | loads | loads |
| X04 | Non-ASCII ivar name, bare | loads | `EncodingError` | loads | loads |
| X04 | Non-ASCII ivar name, tagged | `marshal data too short` | loads | loads | loads |
| X05 | Non-ASCII symbol value, bare (UTF-8 or binary bytes) | loads | `EncodingError` | loads | loads |
| X05 | Non-ASCII symbol value tagged UTF-8 | loads | loads | loads | loads |
| X05 | Binary symbol in an `I` wrapper with no ivars | loads | `EncodingError` | loads | loads |
| X06 | `C:Hash{` | a plain hash | a plain hash | a plain hash | compares by identity |
| X07 | String with an unknown encoding name | loads | ASCII-8BIT | ASCII-8BIT | ASCII-8BIT |

Ruby 1.9.2 to 2.7.8 cannot load a non-ASCII class or module reference in any form, including their own dumps (`D53`).
Ruby 1.9 cannot load a non-ASCII binary symbol in any form, including its own dumps.

`TYPE_IVAR` (`I`) on class and module references, and the encoding and `ruby2_keywords` ivars on other values:

| Id | Input | 1.8 | 1.9.2, 1.9.3 | 2.7.8 | 3.3+ |
|---|---|---|---|---|---|
| X08 | `Ic…` or `Im…` with no ivars | loads | loads | `TypeError` | loads |
| X08 | `Ic…` or `Im…` with an ivar (`E` first, then another, too) | sets it | sets it | `TypeError` | `TypeError` |
| X03 | `Ic…` or `Im…` with only `E` | loads | loads | `TypeError` | loads |
| X08 | `IM…`, even with no ivars | loads | loads | `TypeError` | `TypeError` |
| X09 | `E` or `encoding` on an array, hash, object or struct | loads | loads | `ArgumentError` | `ArgumentError` |
| X10 | `K` on an array or object | loads | loads | `ArgumentError` | `ArgumentError` |
| X10 | `K false` on a hash | loads | loads | sets the flag | sets the flag |
| X11 | `E` with an integer or nil on a string | ivar | ASCII-8BIT | ASCII-8BIT | ASCII-8BIT |
| X11 | `encoding` naming `utf-8` or `BINARY` | ivar | found | found | found |
| X11 | `encoding` with an integer | ivar | `TypeError` | `TypeError` | `TypeError` |
| X11 | `E true` then `E false` | ivars | US-ASCII | US-ASCII | US-ASCII |
| X12 | UTF-8 symbol with invalid bytes | loads | `EncodingError` | `EncodingError` | `ArgumentError` |
| X12 | US-ASCII symbol with non-ASCII bytes | loads | `EncodingError` | loads | `ArgumentError` |
| X14 | `E` on a symbol link | loads | `ArgumentError` | `FrozenError` | `FrozenError` |
| X14 | Another ivar on a symbol link | loads | loads | `FrozenError` | `FrozenError` |
| X02 | `extend` on a bignum | loads | loads | `TypeError` | `TypeError` |

Further loads:

| Id | Input | Result |
|---|---|---|
| X01, X02 | An empty `I` on `nil`; `extend` on `true`, `false` | loads on all |
| X02 | `extend` on a symbol | `TypeError` on all |
| X13 | Empty symbol; ivar name without `@` or empty | loads on all |
| X13 | NUL inside a symbol | 1.8 cuts the name there |
| X15 | `I` around `I`; `I` around an object link | loads on all; the ivars are added to the one value |
| X16 | Struct stream with fewer members than the class | 1.8 loads, 1.9.2+ `TypeError` |
| X16 | Struct stream with more members, or reordered ones | error on all |
| X17 | `e` naming a class | 2.7.8+: loads if it is the object's own class (a prepend). 1.8, 1.9: `ArgumentError` |
| X18 | Regexp escapes such as `\q` | 1.9.2+ removes them when there is no encoding ivar, and from a `C` subclass even with one. 1.8 keeps them |
| X19 | Ivar on a regexp | kept on 1.8 and 3.3+, lost on 1.9.2 to 2.7.8 (kept on a subclass everywhere) |
| X20, X21 | Ivars of a `_dump` value; links to it | all: the ivars go to the string given to `_load`; the value is numbered after them; a link to itself fails |
| X22 | `marshal_load` data that has ivars | 2.7.8+ copies them onto the object |
| X22 | `extend` and `I` around `U` | the module is there during `marshal_load`; the ivars are set; on all |
| X23 to X27 | `d`; `C` on the wrong kind; self references; duplicate keys; tags naming the wrong kind of class | the same on all, wording aside |
| X28 | Non-ASCII struct member name, bare | 1.8 loads, 1.9 `EncodingError`, 2.7.8+ `TypeError` |
| X28 | Non-ASCII struct member name, tagged | 1.9.2+ loads, 1.8 `marshal data too short` |
| X29 | `C:H2 C:Hash{` | an `H2` on all; compares by identity on 3.3+ |

## Dump: bytes each version writes

| Id | Value | 1.8.1 | 1.8.7 | 1.9.2 | 1.9.3 | 2.7.8 | 3.3+ |
|---|---|---|---|---|---|---|---|
| D32 | Fixnum range | `i` for -2^30 .. 2^30-1, bignum `l` beyond | same | same | same | same | same |
| D33 | Float text | `%.17g`, NUL, mantissa tail | same | same | shortest round-trip (`1e16`, `1.5e-9`) | same as 1.9.3 | same |
| D33 | 100.0 | `100` | `100` | `100` | `1e2` | `1e2` | `1e2` |
| D33 | 5e-324 | `0` (the value is lost) | `4.9406564584124654e-324` | same | `5e-324` | `5e-324` | `5e-324` |
| D33 | NaN, Inf, -Inf, -0.0 | `nan`, `inf`, `-inf`, `-0` | same | same | same | same | same |
| D37 | String literal | no ivars | no ivars | `E false` (US-ASCII source) | `E false` | `E true` (UTF-8 source) | `E true` |
| D37 | Other encodings | none | none | `E` for UTF-8 / US-ASCII, nothing for ASCII-8BIT, `encoding` otherwise | same | same | same |
| D38 | Non-ASCII UTF-8 symbol | bare `:` | bare | `I:` with `E true` | same | same | same |
| D38 | Binary symbol | bare | bare | `I:` with 0 ivars | same | bare | bare |
| D39 | Regexp | bare `/` | bare | `I/` with `E false` | same | same | same |
| D39 | `/n` option byte | `0x10` | `0x10` | `0x20` | `0x20` | `0x20` | `0x20` |
| D40 | `_dump` data, String subclass | bare | bare | `I` with the encoding ivar | same | same | same |
| D41 | String ivars | hash order | hash order | encoding first, then creation order | same | same | same |
| D43 | `Time`, UTC | `u`, **UTC flag not set** | `u` | `u` | `u` | `Iu` with `zone` | same as 2.7.8 |
| D43 | `Time`, local | `u` | `u` | `Iu` with `offset` | same | `zone`, `offset` | `offset`, `zone` |
| D43 | `Time`, fixed offset | n/a | n/a | `offset` | `offset` | `zone` (nil), `offset` | `offset`, `zone` (nil) |
| D43 | `Time` with a fraction of a microsecond | n/a | n/a | `nano_num`, `nano_den`, `submicro` | same | `zone` first | `zone` last |
| D44 | `Range` ivar order | `excl,end,begin` | `end,begin,excl` | `excl,begin,end` | same | same | same |
| D45 | Object ivar order | hash order | hash order | creation order | same | same | same |
| D46 | Exception ivar order | `bt,mesg` | `mesg,bt` | `mesg,bt` | same | same | same |
| D46 | Raised exception | `bt`, `mesg` | same | same | same | adds `bt_locations`, and `cause` if any | same as 2.7.8 |
| D47 | `compare_by_identity` hash | n/a | n/a | plain `{` | plain `{` | plain `{` | `C:Hash{` |
| D48 | `Set` | `o:Set`, `@hash` as `{` | same | same | same | `@hash` as `}`, default `false` | same as 2.7.8 |
| D50 | `Data` | n/a | n/a | n/a | n/a | n/a | `S`, like `Struct` |
| D51 | `Rational`, `Complex` | stdlib only: `o:` | stdlib only: `o:` | core: `U` with an array | same | same | same |
| D52 | `Proc`, `Method` error | `no marshal_dump is defined` | same | same | `no _dump_data is defined` | same as 1.9.3 | same |
| D53 | Non-ASCII class / module reference | `c` / `m` | same | same | same | same | `Ic…E` / `Im…E` |
| D53 | Non-ASCII object class and ivar names | bare | bare | `I:` with `E true` | same | same | same |
| D54 | Hash entry order | hash order | hash order | insertion order | same | same | same |
| D55 | `ruby2_keywords` hash | n/a | n/a | n/a | n/a | `K true` ivar | same |
| D56 | `Encoding` object | n/a | n/a | `Iu:Encoding` | same | same | same |
| D57 | Float with an ivar | written | written | written | written | cannot be made | cannot be made |

1.8's "hash order" is not stable across programs: it changes with which symbols were created earlier (`D45.order_*`).

More values:

| Id | Value | 1.8.1 | 1.8.7 | 1.9.2, 1.9.3 | 2.7.8 | 3.3+ |
|---|---|---|---|---|---|---|
| D58, D59 | Ivar on `nil`, `true`, a fixnum, a symbol or a class | not written | not written | not written | cannot be made (a class: not written) | same as 2.7.8 |
| D59 | Ivar on a bignum | written | written | written | cannot be made | cannot be made |
| D60 | `_dump` data with ivars | **numbered before its ivars** | same | numbered after them | same | same |
| D61 | `_dump` object and string both with ivars | the object's | the object's | the string's | the string's | the string's |
| D63 | `marshal_dump` on an Array subclass with an ivar | `IU…` with **no** ivars | same | `IU…` with the ivar | `U` | `U` |
| D63 | `marshal_dump` on a String subclass | `U` | `U` | `IU…E` | `U` | `U` |
| D64 | `extend`ed object with `marshal_dump` or `_dump` | `e` written | `e` lost | lost | lost | lost |
| D65 | Prepended singleton | n/a | n/a | n/a | `e:Ext e:Plain o:Plain` | same |
| D68 | Identity hash of a Hash subclass | n/a | n/a | `C:H2 {` | `C:H2 {` | `C:H2 C:Hash {` |
| D69 | `/a/e`, `/a/s`, `/a/u` option byte | `0x20`, `0x30`, `0x40` | same | `0x10`, with `encoding` EUC-JP, Windows-31J or `E true` | same | same |
| D69 | Binary `/\xff/n` option byte | `0x10` | `0x10` | `0x30`, no ivar | same | same |
| D70 | `marshal_dump` returning its own class | `SystemStackError` | same | same | `RuntimeError` | `RuntimeError` |
| D70 | `_dump` ivars that hold the object | unloadable stream | same | `SystemStackError` | `SystemStackError` | `RuntimeError` |
| D73 | Empty symbol, symbol with a NUL | cannot be made | cannot be made | written | written | written |
| D74 | Non-ASCII names of structs, subclasses, modules, `marshal_dump` classes, members | bare | bare | `I:` with `E true` | same | same |
| D77 | Non-ASCII Shift_JIS class reference | `c` | n/a | `c` | `c` | `Ic…encoding` |

On every version: a recursive array, hash, object or struct is written with a link (`D71`); `d` is the class name and
the `_dump_data` value (`D72`); an empty singleton class is dumpable, one with an ivar is not (`D66`); an encoding name
is written once and linked after that (`D67`, 1.9.2+); a removed ivar leaves no trace (`D76`).

Two of these are faults in Ruby itself:

- `D60`: 1.8 gives a `_dump` value its link number before its ivars, but every loader, 1.8's too, numbers it after them.
  When an ivar holds a linkable value, 1.8 cannot reload its own dump: `[u, y, u]` comes back as `[u, u, y]`.
- `D77`: 3.3+ numbers a class before its encoding name when writing and after it when reading, so `[K, K]` or `K`
  followed by another Shift_JIS string cannot be reloaded. Only non-UTF-8, non-ASCII class names are hit.

### Float text written

All versions write `nan`, `inf`, `-inf`, `0` and `-0` (1.8.1 writes some tiny values as `0`, see `D33`). Otherwise:

- up to 1.9.2: `%.17g`; then, if the low 16 bits of the 53-bit mantissa are not zero, a NUL and those bits, big-endian,
  without trailing zero bytes (`save_mantissa` in `marshal.c`).
- 1.9.3 and later: the shortest digits that give the same double. With `decpt` the position of the decimal point and
  `n` the number of digits, the exponent form `d[.ddd]e<decpt-1>` is used if `decpt < -3 || decpt > n`, plain
  notation otherwise (`w_float`).

marshal-rs stores a float as its number. `dump` writes its text by the arena's version: the first form up to 1.9.2, the
second after, and an arena with no version (from `load`, or `Arena::builder()`) the second. The tail is written by
`Arena::set_mantissa_bytes`: a float loaded or built with one keeps it, `Some(false)` writes none, and `Some(true)` writes
one for every float that needs one, whatever the version. A float whose 17-digit text would not read back to its value with
its tail keeps its own text (for example `0.0` followed by a tail, which some synthetic streams carry).

Float tails (`D33.tails`): for 100000 doubles dumped by each of 1.8.1, 1.8.7 and 1.9.2, the text before the NUL alone
gave the same double that Ruby 4.0.10 loaded from the whole thing.

## Which objects can be dumped (`D78`)

| Object | Outcome |
|---|---|
| Exceptions, `Process::Status`, `Matrix`, `Vector`, `URI`, `Logger`, `SimpleDelegator`, singletons | dumped by every version that has the class |
| `Process.times` | a struct: `Struct::Tms` up to 1.9.3, `Process::Tms` from 2.7.8 |
| Endless and beginless ranges, `BasicObject` instances | 2.7.8+ (1.9 raises `NoMethodError` for `BasicObject`) |
| `Random` | 1.9.2+, `U` |
| `Date`, `DateTime` | `u` on 1.8, `U` on 1.9.2 and 3.3+, with different contents in each |
| `OpenStruct` | `o` on 1.8.1, `U` from 1.8.7 |
| `Monitor` | 1.8 only |
| `SortedSet` | up to 2.7.8 (gone from `set` later) |
| `Enumerator` (lazy and arithmetic too), `Proc`, `UnboundMethod`, `Binding`, `File::Stat`, `Thread`, `ThreadGroup`, `Mutex`, queues, `MatchData`, `Fiber`, `WeakMap`, `Ractor`, `ENV`, `ARGF`, `main`, `Encoding::Converter`, `TracePoint`, backtrace locations, instruction sequences, `StringIO`, `StringScanner`, digests | refused everywhere |

## Loading across versions

Data one version dumped that another cannot load, or loads differently.

| Data | Written by | Read by | Outcome |
|---|---|---|---|
| UTC `Time` | 1.8.1 | all | loads as local time |
| UTC `Time` | 1.8.7 and later | 1.8.1 | `time out of range` |
| `Time` with sub-microseconds | 1.9.2 and later | 1.8.1 | `time out of range` |
| `Time` with sub-microseconds | 1.9.2 and later | 1.8.7 | truncated to microseconds |
| `Time` with a fixed offset | 1.9.2 and later | 1.8 | offset lost |
| Large or tiny floats | see L14 | 1.8.1 | wrong value (NaN, Inf or 0) |
| Non-ASCII symbol | 1.8 | 1.9 | `EncodingError` |
| Binary symbol | all | 1.9 | `EncodingError` |
| Object of a non-ASCII class | 1.8 | 1.9.2 and later | fails |
| Object of a non-ASCII class, or with a non-ASCII ivar name | 1.9.2 and later | 1.8 | `marshal data too short` |
| Object with a non-ASCII ivar name | 1.8 | 1.9 | `EncodingError` |
| Non-ASCII class or module reference | all | 1.9.2 to 2.7.8 | `undefined class/module` |
| Non-ASCII class or module reference | 1.8 to 2.7.8 | 3.3+ | `undefined class/module` |
| Stdlib `Rational` | 1.8 | 1.9 | `dump format error` |
| `Rational`, `Complex` | 1.9.2 and later | 1.8 | `TypeError` |
| `Encoding` object | 1.9.2 and later | 1.8 | `undefined class/module` |
| Float with an ivar | 1.8, 1.9 | 2.7.8 and later | `FrozenError` |
| `Data` | 3.3+ | all older | `undefined class/module` |
| `compare_by_identity` hash | 1.9.2 to 2.7.8 | all | flag lost (never written) |
| `compare_by_identity` hash | 3.3+ | 2.7.8 and older | flag lost |
| `ruby2_keywords` flag | 2.7.8 and later | 1.9 and older | flag lost |
| Links after a `_dump` value with ivars | 1.8 | all | point at the wrong objects (`D60`) |
| Non-ASCII struct member name | 1.8 | 1.9 and later | `EncodingError`, or `struct not compatible` |
| Non-ASCII struct member name | 1.9.2 and later | 1.8 | `marshal data too short` |
| Prepended object | 2.7.8 and later | 1.8, 1.9 | `does not refer to module` |
| Symbol with a NUL | 1.9.2 and later | 1.8 | cut at the NUL |
| Regexp with an ivar | all | 1.9.2 to 2.7.8 | ivar lost |
| Regexp subclass with an unknown escape | all | 1.9.2 and later | backslash removed |
| Newer exception classes (`KeyError`, `FiberError`, `FrozenError`, ...) | newer | older | `undefined class/module` |
| `Process::Tms` / `Struct::Tms` | one side of 2.7.8 | the other | `undefined class/module` (2.7.8 reads both) |
| `Random` | 1.9.2 and later | 1.8 | `undefined class/module` |
| `Date`, `DateTime` | 1.8, 1.9.2, 3.3+ | one another | error, or an object with other contents |
| `OpenStruct` | 1.8.7 and later | 1.8.1 | `TypeError` |
| `Monitor` | 1.8 | 2.7.8 and later | `dump format error` |
| `SortedSet` | up to 2.7.8 | 3.3+ | error |
| `URI` | 2.7.8, 3.3.14 | 1.8, 1.9 | `undefined class/module URI::RFC3986_Parser` |

Everything else tried loaded unchanged everywhere: strings (UTF-8, binary, Shift_JIS, with ivars, subclasses), ASCII
and empty symbols, plain and `extend`ed objects, structs, ranges, regexps, sets, matrices, exceptions, integers,
ordinary floats, hashes with defaults, local times and `_dump` data.

## Nesting depth

Arrays nested inside each other, approximately. These depend on the build's stack size.

| | 1.8.1 | 1.8.7 | 1.9.2, 1.9.3 | 2.7.8 | 3.3.14 | 3.4.13 | 4.0.10 |
|---|---|---|---|---|---|---|---|
| Arrays, hashes | 484000 | 515000 | 36000 | 7400 | 8600 | 5700 | 6700 |
| Objects | 38000 | 500000 | 29000 | 5200 | 5200 | 4100 | 4400 |
| Beyond, arrays and hashes | crash | crash | crash | `SystemStackError` | crash | crash | crash |
| Beyond, objects | `SystemStackError` | `SystemStackError` | `SystemStackError` | `SystemStackError` | crash | crash | crash |

## Same on every version

Symbol links (`;`); object links (`@`) when one string, array, float or bignum object appears twice; fixnums are never
linked; `l+` / `l-` on dump; the layout of `U`, `u`, `e` and `C`; unknown encoding names being ignored; the errors for a
class used as a module and the reverse (1.8 words it slightly differently), unknown classes, bad links and symbol links,
empty or truncated input and oversized string or ivar counts; anonymous classes, modules, structs, singletons, `IO` and
hashes with a default proc refusing to dump.

Equal floats are not the same object everywhere: from 2.7.8 (64-bit) two equal floats computed apart are one object and
get a link, before that they are written twice.

## Platform

`probe.rb` run with the same Ruby, 3.3.13, on x86-64 Linux (where C `long` is 64 bits) and on Windows differs only here.
On Linux:

- A 5-byte int of magnitude 2^30 or more is read correctly (`L13`), as a bignum.
- An integer from 2^30 up to 2^62 is written as `l` each time it appears and never linked, though the `l` still takes a
  number in the link table (`S01.link_bignum_*`).

`results.txt` holds the Windows run only.

## Not covered

`Marshal.load`'s `proc` and `freeze:`, `Marshal.dump`'s depth limit, and `_dump_data` types of C extensions were not
compared: none of them changes the format. The 1.9.3 and 2.7.8 builds lack some of the standard library (`date` and
`pathname`, and `bigdecimal` on all before 3.3), so those rows say nothing about them.

Only the builds listed above were run. Older patches can differ: 3.3.13 returns 0 for a negative bignum length and, for
negative array and hash lengths, behaves like 2.7.8; 3.3.14 raises `negative length`. The 1.8.1 float faults may belong to that MinGW build's C library rather than to
Ruby 1.8.1, and RPG Maker XP's own interpreter was not tested.

## In marshal-rs

Versions are opt-in: `load`, `load_many`, `Arena::builder` and `dump` follow none, and `dump` reads an arena's version
only to choose float text formatting (17 digits up to 1.9.2, shortest round-trip after). See [the README](../README.md#ruby-versions) for the API.

### `load_as`

It refuses what that Ruby refuses, as far as the bytes alone tell, and accepts what every Ruby accepts and `load` does
not: negative instance variable counts, `extend` on `nil`, `true` and `false`, and bytes after the value.
Refusals are `ReadError::Unsupported`.

| Rule | Versions |
|---|---|
| Bignum sign other than `+`/`-`: negative, positive, refused (`L01`) | up to 1.9.3, 2.7 and 3.3, 3.4+ |
| `I`-wrapped symbol as a class, module, instance variable or member name (`X04`) | 1.8 |
| Bare non-ASCII symbol (`X05`) | 1.9 |
| Instance variable on `nil`, a boolean, a fixnum, a float or a bignum; `extend` on a float or bignum (`X01`, `X02`) | 2.7+ |
| Instance variable on a symbol link; on 1.9 only `E` and `encoding` (`X14`) | 1.9+ |
| `I` around `c` or `m`: any (2.7), anything past a first encoding (3.3+). Around `M`: any (2.7+) (`X08`) | 2.7+ |
| `E` or `encoding` on an array, hash, object or struct (`X09`) | 2.7+ |
| `K` on anything but a hash; `marshal_dump` and `_dump_data` objects are exempt, their class being unknown (`X10`) | 2.7+ |
| `encoding` of a string or regexp that is not a string (`X11`) | 1.9+ |
| An encoding name with a NUL byte, or an `encoding` value that cannot be a string (objects and values of your classes are let through) | 1.9+ |
| Symbol whose bytes are not valid in its encoding (`X12`); `locale`, `external` and `filesystem` count as UTF-8 | 1.9+ |
| Instance variable on a symbol outside its own wrapper | 2.7+ |

Not enforced, since it needs the classes or a look at the text: constant lookup (non-ASCII class names), struct layout,
`e` naming a class, the NUL that 1.8 cuts a symbol at.

Two choices differ from Ruby on purpose:

- 5-byte integers of magnitude 2^30 or more keep their value in every version (`L13`; Windows builds wrap them). One
  past 32 bits, whether a value, a length or a link, is refused by every load, as it depends on the platform.
- 1.9 refuses its own binary symbols (`I:…` with no ivars). `load_as` accepts them, or 1.9 files could not be read.

### Builder

| Behaviour | Versions |
|---|---|
| Names and symbols are bare | 1.8 |
| `push_string` and the `*_string` setters make untagged bytes, so `ValueRef::as_str` returns nothing for them | 1.8 |
| New binary non-ASCII symbols get the empty `I` wrapper (`D38`) | 1.9 |
| Non-ASCII class and module paths are tagged (`D53`) | 3.3+ |
| Identity hashes can be marked (`D47`) | 3.3+ |
| The refusals above apply to new instance variables and extensions | as above |
| `push_f64` writes float text as the version does | all |

`default_symbol_encoding` does not follow the version: the serde envelope uses it to decide which tags to leave out, so
JSON means the same whatever arena reads it. Use `convert_to` after reading JSON.

### `convert_to`

Rewrites an arena to what the target Ruby writes: float text, string, symbol and regexp tags, regexp option bits,
class and module tags, and the markers the target never writes. Going from 1.8 to a later version, the caller names the
encoding of untagged text, if any. It fails, changing nothing, on what the target cannot load or never writes with
user data: instance variables or `extend`s on floats and bignums, instance variables on classes, modules and
`marshal_dump` values (2.7+), empty symbols and symbols with a NUL (1.8), encoding names with a NUL and symbols whose
bytes are not valid in the encoding they would get (1.9+).

It does not convert what depends on a class: instance variable and hash order, `Time`, `Range`, `Set`, exceptions,
`Rational`, `Complex`, `Date` and other payloads.

### Not copied from Ruby

- The 1.8 `_dump` link numbering (`D60`): a 1.8 arena built or converted here gets links every Ruby reads correctly.
- The 3.3+ class encoding numbering (`D77`).
- The 1.8.1 float faults (`L14`).
