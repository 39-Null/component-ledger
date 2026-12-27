# Component Ledger

Component Ledger checks an electronics bill of materials before it reaches
procurement. It identifies misplaced columns, missing order details, repeated
part numbers and conflicting reference designators. Each diagnostic names
the affected record. Duplicate messages also point back to the first record.

This is DeltaWeave's single-participant entry for
[WireUnWired WU-BOM-001](https://wireunwired.com/arena-bounty/wu-bom-001-resilient-bom-parser/).
The grader command is `wasm:submission.wasm`. OpenAI Codex designed, implemented,
compiled and tested this submission, including the test tooling and documentation.
The account holder authorized the entry. The project uses the [MIT license](LICENSE).

The [scored release](https://github.com/39-Null/component-ledger/commit/9edd5a2a87f0d3993baf2849b763a6766cff0401) earned 90/90 in automatic grading.
The current branch includes a smaller parser and a reproducible comparison.
Only the linked release has that score.

In 1,800 additional generated files, the new parser returned identical JSON
and used 43.32% less total Wasmtime fuel than the scored release. The compiled
module shrank from 14,197 to 10,095 bytes without changing the four-page
memory limit. Fuel measures engine work on these inputs. See [TESTS.md](TESTS.md)
for inputs, limits and a replay command.

## Try it

Use Python 3.11 or later in a virtual environment. The included module is ready
to run. The only local Python dependency is Wasmtime.

```sh
python -m pip install wasmtime==51.0.0
python test_wasm.py --input example.csv
python test_wasm.py --cases 1250
python check_limits.py
```

See the [sample input](example.csv), [sample output](example.json) and
[local test record](TESTS.md). The fixtures are synthetic. The module never
contacts external services or interpolates file contents into diagnostic messages.

## Audit rules

The first record supplies column names. Delimiter selection tries comma, tab
and semicolon on the complete header, including quoted names. The winner has
the most recognized fields, then the most columns. The first matching column
wins. Case, punctuation and spacing are ignored when matching ASCII headings.

| Field | Examples of accepted aliases |
| --- | --- |
| MPN | Manufacturer Part Number, Part Number, Part No, Mfr P/N |
| Manufacturer | Manufacturer Name, Mfr, Mfg, Maker, Vendor |
| Quantity | Qty, Qty Per Board, Quantity Per Board, Count |
| Reference Designators | RefDes, Designator, References, Ref |

The parser accepts UTF-8, a leading byte-order mark, CRLF, LF, CR, doubled
quotes, quoted delimiters and quoted multiline cells. Outer whitespace is
trimmed. Record numbering starts with the header at 1. A blank line advances
the record number but is excluded from `row_count`. A quoted line break stays
inside the record. Missing columns supply empty cells.

| Code | Severity | Condition |
| --- | --- | --- |
| `FIELD_COUNT_MISMATCH` | error | Record width differs from the header. The record is counted and excluded from other checks. |
| `MISSING_MPN` | error | The part number is empty. |
| `MISSING_MANUFACTURER` | error | The manufacturer is empty. |
| `INVALID_QUANTITY` | error | Quantity contains anything except decimal digits or has no nonzero digit. |
| `DUPLICATE_REFERENCE` | error | A reference appears more than once. Report the first conflict per record. |
| `REPEATED_MPN` | warning | Another row uses the same part number. Separate placements can be intentional. |

Part and reference comparisons fold ASCII case. Whitespace, commas, semicolons
and pipes separate placement tokens. Exact byte comparisons resolve hash
collisions. The audit assumes well-formed CSV quoting and does not infer
reference ranges, repair broken quotes or compare placement counts with purchase
quantities.

## Parsing strategy

A byte classification table identifies delimiters, line endings, quotes and
reference separators. Simple fields stop at the first boundary. A separate
loop handles doubled quotes and mixed quoted spans. Offsets into the 64 KiB
input describe the selected fields. An empty trailing field at offset 65,536
is represented by a zero-length slice at zero.

The part and reference indexes use separate sets of 1,024 buckets. Chains
share a fixed pool of entries. A bucket match always triggers a check of the
actual field bytes after ASCII case folding.

## WebAssembly interface and limits

The module exports `memory` and `solve(input, length, output, capacity) -> i32`.
All four arguments are byte counts or byte offsets in the same linear memory.
The result is the number of UTF-8 JSON bytes written. A zero result indicates
failure. Ignore the contents of the output buffer in that case.

* Memory is fixed at four 64 KiB pages. The first two pages are host buffers.
  Input must fit there and may be at most 65,536 bytes. The output is bounded
  by the smaller of the supplied capacity and the remaining host space.
* A small WebAssembly adapter stages the input in page three before decoding
  begins. This supports offset zero and overlapping input and output. In-place
  CSV unquoting keeps prior spans valid and avoids per-cell allocations.
* Page four holds the call stack, static text and a fixed pool for 6,144
  distinct part and reference keys combined. The two lookup namespaces share
  the pool. A fresh per-call bitset marks active buckets. The module has no imports,
  function table, allocator or memory growth.
* Invalid UTF-8, invalid windows, index exhaustion and insufficient space for a
  complete report return zero. Large numbers of errors can exceed an 8 KiB host
  buffer. Fuel is host-controlled and depends on the data and engine.

## Rebuild

The tested toolchain is Rust 1.100.1 with `wasm32-unknown-unknown`, Python
3.13 and Wasmtime 51.0.0. Put that toolchain's `rustc` on PATH and run
`python build.py`. The build script compiles [ledger.rs](ledger.rs) without
the Rust standard library and links a small Wasm adapter assembled from the
inline WAT in [build.py](build.py). Rust 1.100.1 warns that the LLVM feature
switch `-bulk-memory-opt` is unstable. The build uses it to avoid bulk memory
instructions. New compiler releases may require adjusting that switch.
