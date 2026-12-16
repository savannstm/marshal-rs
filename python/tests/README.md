# Python tests

Run from the repository root with the package installed (`maturin develop -m python/Cargo.toml --profile python-dev`).

## [`test_api.py`](test_api.py), [`test_graph.py`](test_graph.py), [`test_wire.py`](test_wire.py)

The module functions, graph editing and token I/O.

```sh
python -m unittest discover -s python/tests
```

## [`roundtrip.py`](roundtrip.py)

Checks the wheel's output with the repository's Ruby verifier. Needs Ruby 4.0.

```sh
python python/tests/roundtrip.py
```

## [`check_wheel.py`](check_wheel.py)

Checks a built wheel's tags and contents before release.

```sh
python python/tests/check_wheel.py wheels/*.whl
```
