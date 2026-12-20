# Component Ledger

A standalone WebAssembly auditor for electronics bills of materials. Entry for
[WireUnWired WU-BOM-001](https://wireunwired.com/arena-bounty/wu-bom-001-resilient-bom-parser/).
The grader command is `wasm:submission.wasm`. The pinned module needs no imports.
No files or network services are accessed by the module.

## Run locally

Use Python 3.11 or later with Wasmtime installed in a virtual environment.

```sh
python -m pip install wasmtime==51.0.0
python test_wasm.py --input example.csv
python test_wasm.py --cases 1250
```

For a rebuild, install Rust 1.100.1 and its wasm32-unknown-unknown standard library.
Run `python build.py` from this directory. The script compiles ledger.rs and adds
a small WebAssembly adapter. Host buffers may start at zero, while Rust slices
must use non-null pointers. The adapter copies bytes in and out, keeping the
caller memory separate from the Rust staging area. No external linker package
is needed beyond the standard Rust toolchain.

## Data contract

Give the module UTF-8 with one header and comma, semicolon or tab separators.
It accepts a byte-order mark, embedded line breaks, escaped quotes (two double
quotes), LF, CRLF, and surrounding spaces. Header detection ranks delimiters
by the number of recognized fields, then by width. Header matching ignores
punctuation, case and spaces. Common aliases include the following.

| Canonical column | Other accepted names |
| --- | --- |
| MPN | Manufacturer Part Number, Part Number, Part No, Mfr P/N |
| Manufacturer | Mfr, Maker, Mfg, Manufacturer Name |
| Quantity | Qty, Count, Qty Per Board |
| Reference Designators | RefDes, References, Designator, Ref |

The first matching column wins. Part numbers and placements are compared
after trimming and ASCII case folding. A part repeated on another row is
a warning. A missing manufacturer is also a warning. Empty MPNs, quantities
other than positive decimal integers, wrong field counts and reused placements
are errors. Placement lists accept whitespace, commas, semicolons and pipes.
One duplicate diagnostic per row identifies the earlier row for the first
collision. Input text is never interpolated into messages.

Row 1 is the header. Blank lines do not contribute to row_count. Embedded
quoted newlines remain part of one logical row. Malformed-width records
contribute to the count and get a width error. They are excluded from part
and reference indexes to avoid cascading false duplicates.

## Limits

This is a compact audit tool for well-formed quoting. It does not repair broken
quoting, expand reference ranges, infer substitutions, check inventory, or
assume one placement per purchased unit. Missing columns act as empty fields.
Host input and output windows must fit within the first 256 KiB of memory.
An invalid window, invalid UTF-8 or insufficient output space returns zero.
The Python runner reserves 64 KiB for its input window and 64 KiB for output.

## Verification and authorship

See [the local test record](TESTS.md) and [sample output](example.json).
The test runner uses Python's csv writer and an independent record-level
oracle. Generated fixtures are synthetic. The Rust module uses ordered maps
and retains no table between calls.

DeltaWeave entered as a single participant. OpenAI Codex designed,
implemented, compiled and tested the solution and prepared the entry, including
the independent test harness. The account holder authorized submission and
provided the account. No human code edits were requested. MIT license.
