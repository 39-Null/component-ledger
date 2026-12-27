# Local test record

The module in this revision is 10,095 bytes. Its SHA-256 is
`5e403d4463777d91afa7d3ca7d7d81621f4b0c781953101f622de2b8477aa519`.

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
| 1,261-file corpus | 994,896 |
| 64 KiB, one long field | 2,071,532 |
| 64 KiB, 3,000 records with distinct keys | 6,142,657 |
| 64 KiB, blank lines after header | 1,874,073 |
| 64 KiB, doubled quotes | 1,815,524 |

The longest report in the synthetic corpus was 2,873 bytes. The figures
describe these local inputs and this engine. They do not predict private
scores or establish a worst-case fuel bound.

## Compare with the scored release

Run the following commands at the root of a full Git checkout, with
Wasmtime 51.0.0 installed. The first command extracts the original binary
from local Git history. Use a fresh directory without a file named
`scored.wasm`. The script checks the original digest before testing.

~~~sh
python -c "import subprocess as s; b=s.check_output(['git','show','9edd5a2a87f0d3993baf2849b763a6766cff0401:submission.wasm']); open('scored.wasm','xb').write(b)"
python compare_fuel.py scored.wasm
~~~

| Data | Scored release fuel | Current fuel |
| --- | ---: | ---: |
| 1,261 original files | 116,703,553 | 66,070,055 |
| 1,800 additional files | 162,469,352 | 92,081,010 |
| Full index with 6,144 distinct keys | 10,120,204 | 3,993,689 |

The second group uses 600 files for each of seeds 130043969, 212859450
and 2632941582. They follow the same distribution as the original generator.
The comparison checks raw JSON equality as well as expected issue codes and
severities. It also fills the index, overflows it and reuses the same
instance. Another 36 cases put a required field at the end of a full page,
with overlapping input and output windows. All compared outputs agreed.
These results cover the stated fixtures. Input distribution, the host and
the engine can all change the cost of a call.
