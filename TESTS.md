# Local validation on 2026-12-20

Rust 1.100.1, wasm32-unknown-unknown, Wasmtime 51.0.0.
Two successive builds produced a 40,166-byte module with SHA-256
`6c9bd63b690ef96e7bd3b0dc77ab543e88494194dfd8297a59f2dfdb749f2c78`.

```text
python test_wasm.py --cases 1250
PASS: 11 hand-written + 1250 generated BOMs, 2522 calls, 6 issue codes, offsets (0, 1024), seed 20261220
```

The same instance processed fixtures in both directions. Each run checked
the ABI, import count, parsed JSON, issue codes, row numbers, severity,
messages and repeatability. These checks cover public requirements only.
Official hidden-test results are assigned by WireUnWired.
