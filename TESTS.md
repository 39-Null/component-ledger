# Local test record

The pinned module is 14,197 bytes. Its SHA-256 is
`77dd5fedc29d3378205f044a18eeaec54f7bec595597481d2de31cc1aad52faf`.

## Record-level checks

`python test_wasm.py --cases 1250` passed 2,522 calls. Eleven handwritten
fixtures and 1,250 synthetic files generated with seed 20261220 ran in forward
and reverse order on the same instance. The input offsets alternated between
0 and 1,024. Repeated results matched byte for byte. The runner checks all six
issue codes and uses a Python CSV reader as its independent parsing oracle.

## Guest limits

`python check_limits.py` passed 3,834 calls and six additional invalid-window
checks under Wasmtime 51.0.0 with 20,000,000 fuel per invocation. The corpus
was checked with input offset and output capacity pairs of (0, 8192),
(1024, 8192) and (0, 65536). Output started at 65536 for these runs.
The check compared the exact set of row and code pairs, verified severity and
tested repeated output. Additional cases covered overlapping buffers, output
at zero, exact or insufficient capacity, oversized capacities and invalid UTF-8.

| Input | Highest fuel observed |
| --- | ---: |
| 1,261-file corpus | 1,746,866 |
| 64 KiB, one long field | 3,714,834 |
| 64 KiB, 3,000 records with distinct keys | 11,682,653 |
| 64 KiB, blank lines after header | 13,011,535 |
| 64 KiB, doubled quotes | 2,963,326 |

The longest report in the synthetic corpus was 2,873 bytes. The figures
describe these local inputs and this engine. They do not predict private
scores or establish a worst-case fuel bound.
