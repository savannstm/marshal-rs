# marshal-rs

Python bindings for [`marshal-rs`](..), imported as `marshal_rs`.

## Installation

Download the wheel for your platform (`marshal_rs-<version>-cp310-abi3-<platform>.whl`) from [Releases](https://github.com/savannstm/marshal-rs/releases/latest) and run `python -m pip install <wheel>`. Wheels support GIL-enabled CPython 3.10+ on x86-64 Windows and x86-64 Linux with glibc 2.28+ or musl 1.2+.

To install from source, you need maturin 1.16+. The Python profiles enable panic unwinding.

```sh
maturin develop -m python/Cargo.toml --profile python-dev
python -m unittest discover -s python/tests
```

## Usage

[`basic.py`](examples/basic.py) - Edit the first element of a Ruby array and verify the reloaded values.

From the repository root, run `python python/examples/basic.py`.

See the [examples](examples/README.md) and [tests](tests/README.md) for commands and required inputs.

### Edit a Ruby value

`load` returns an `Arena`. Edit values through `arena.root`, then call `dump(arena)` for bytes. Use `Reader` and `Writer` for individual tokens. Catch `MarshalError` for format errors or `ReadError` specifically for invalid input.

### Build and convert objects

Create an `Arena`, add its members and set its root before dumping. See [building an object](examples/builder.py) and [tagging strings](examples/encoding.py).

For [version conversion](examples/convert.py), pass the source version to `load` and call `arena.convert_to` before dumping. The encoding label describes the existing bytes. It does not transcode them.

### Read a token stream

Read with `Reader.next_token()` and retrieve the bytes with `Writer.written()`. The [token example](examples/tokens.py) rewrites an array without building the object graph.

The API is documented on its declarations in [`__init__.py`](bindings/marshal_rs/__init__.py) and [`_native.pyi`](bindings/marshal_rs/_native.pyi).

## License

Licensed under [WTFPL](https://www.wtfpl.net/).
