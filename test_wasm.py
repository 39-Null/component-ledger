"""Offline WU-BOM-001 runner. Python 3.11+ with wasmtime==51.0.0.

    python test_wasm.py                          # sibling submission.wasm
    python test_wasm.py build/submission.wasm --cases 250
    python test_wasm.py --input sample.tsv       # use - for standard input

All fixtures here are synthetic. The assessment checks the public contract,
not the organizer's private scoring rules or the exact wording of diagnostics.
https://wireunwired.com/arena-bounty/wu-bom-001-resilient-bom-parser/
"""
from __future__ import annotations

import argparse
import csv
import io
import json
from pathlib import Path
import random
import re
import sys

import wasmtime as wt

PAGE = 65536
OUT = CAPACITY = PAGE
OFFSETS = (0, 1024)
SEED = 20261220
ALIASES = {
    "part": ("MPN", "Part Number", "Manufacturer Part Number"),
    "maker": ("Manufacturer", "Mfr", "Maker"),
    "qty": ("Quantity", "Qty"),
    "refs": ("Reference Designators", "RefDes", "References"),
    "note": ("Description",),
}
CODES = {
    "MISSING_MPN", "MISSING_MANUFACTURER", "INVALID_QUANTITY",
    "REPEATED_MPN", "DUPLICATE_REFERENCE", "FIELD_COUNT_MISMATCH",
}


def require(condition, message):
    if not condition:
        raise AssertionError(message)


class Runner:
    """Keep the same instance alive across calls to expose stale parser state."""

    def __init__(self, data: bytes):
        require(len(data) <= 256 * 1024, f"module is {len(data)} bytes, limit 256 KiB")
        require(data.startswith(b"\0asm"), "expected a WebAssembly binary")
        config = wt.Config()
        config.consume_fuel = True
        engine = wt.Engine(config)
        module = wt.Module(engine, data)
        require(not module.imports, f"unexpected imports: {[(i.module, i.name) for i in module.imports]}")
        self.store = wt.Store(engine)
        self.store.set_fuel(200_000_000)  # Local guard, not an official grading threshold.
        exports = wt.Instance(self.store, module, []).exports(self.store)
        self.memory = exports.get("memory")
        self.solve = exports.get("solve")
        require(isinstance(self.memory, wt.Memory), "missing exported memory")
        require(self.memory.data_len(self.store) >= 2 * PAGE, "need at least two 64 KiB pages")
        require(isinstance(self.solve, wt.Func), "missing exported solve")
        sig = self.solve.type(self.store)
        i32 = wt.ValType.i32()
        require(sig.params == [i32] * 4 and sig.results == [i32],
                "expected solve(i32, i32, i32, i32) -> i32")
        self.calls = 0

    def run(self, payload: bytes, offset: int) -> bytes:
        require(offset in OFFSETS and len(payload) <= OUT - offset,
                f"input at {offset} must fit in {OUT - offset} bytes")
        self.store.set_fuel(200_000_000)
        self.memory.write(self.store, payload, offset)
        # Prevent accidentally accepting the previous result or a partial write.
        self.memory.write(self.store, b"\xff" * CAPACITY, OUT)
        length = self.solve(self.store, offset, len(payload), OUT, CAPACITY)
        self.calls += 1
        require(0 < length <= CAPACITY, f"invalid result length {length}")
        return bytes(self.memory.read(self.store, OUT, OUT + length))


def reject_constant(value):
    raise ValueError(f"invalid JSON constant {value}")


def validate(raw: bytes, expected=None):
    result = json.loads(raw.decode("utf-8"), parse_constant=reject_constant)
    require(isinstance(result, dict), "JSON root should be an object")
    count, issues = result.get("row_count"), result.get("issues")
    require(type(count) is int and count >= 0, f"invalid row_count {count!r}")
    require(isinstance(issues, list), "issues should be an array")
    found = set()
    for issue in issues:
        require(isinstance(issue, dict), "non-object issue")
        row, code = issue.get("row"), issue.get("code")
        require(type(row) is int and row > 0, f"invalid issue row {row!r}")
        require(isinstance(code, str) and code.strip(), "missing issue code")
        severity, message = issue.get("severity"), issue.get("message")
        require(severity in ("error", "warning"), f"{row}/{code}: invalid severity {severity!r}")
        require(isinstance(message, str) and message.strip(), f"{row}/{code}: empty message")
        if code == "REPEATED_MPN":
            require(severity == "warning", f"{row}: REPEATED_MPN must be a warning")
        found.add((row, code))
    if expected is not None:
        rows, required = expected
        require(count == rows, f"row_count {count}, expected {rows}")
        missing = required - found
        require(not missing, f"missing {sorted(missing)}, found {sorted(found)}")
        # Extra findings are allowed. A known-good fixture must nevertheless
        # avoid false positives for any of the six required conditions.
        if not required:
            false_alarms = {(r, c) for r, c in found if c in CODES}
            require(not false_alarms, f"unexpected findings {sorted(false_alarms)}")
    return result


def examples():
    """Manually specified answers, independent of the randomized oracle."""
    header = "MPN,Manufacturer,Quantity,Reference Designators\n"
    yield "all-six", (
        header + "V-71,Arca,2,U1 U2\n"
        ",Arca,1,J5\n"
        'V-71,Arca,2,"U2,U3"\n'
        "L-9, ,0,L4\n"
        "P-0,Apogee,1\n"
        "Z-8,Apogee,1,Z3,excess\n"
    ), 6, {(3, "MISSING_MPN"), (4, "REPEATED_MPN"), (4, "DUPLICATE_REFERENCE"),
           (5, "MISSING_MANUFACTURER"), (5, "INVALID_QUANTITY"),
           (6, "FIELD_COUNT_MISMATCH"), (7, "FIELD_COUNT_MISMATCH")}
    yield "header-only", header, 0, set()
    yield "blank-lines", header + "\n \nV-71,Arca,2,U1 U2\n\n\n", 1, set()
    yield "quoted-and-unicode", (
        '\ufeff"Description","References","Mfr","Qty","Part Number"\r\n'
        '"sink, 4""; 备用","A1;A2","北星, 株式会社",2,"AX,7"\r\n'
        '"Ω\tΔ; 3.3 μF",Z2,"Étoile ""S""",1,"M""2"\r\n'
        ',"N1 N2",हिरण,2,珠-3'
    ), 3, set()
    yield "embedded-newlines", (
        'Manufacturer Part Number\tQty\tMaker\tRefDes\tDescription\r\n'
        'BX2\t1\t"River\tBay"\tC1\t"first\r\nsecond; third, fourth"\r\n'
        'BX3\t1\tCiel\tC2\t"Line 1\nLine 2"\r\n'
    ), 2, set()
    yield "empty-cells", (
        'Maker;MPN;Qty;References\r\n'
        '"";R5;1;R1\r\nAcme;"  ";2;"R2; R3"\r\n'
        'Acme;R6;;R4\r\nAcme;R7;1;'
    ), 4, {(2, "MISSING_MANUFACTURER"), (3, "MISSING_MPN"), (4, "INVALID_QUANTITY")}
    yield "trailing-and-leading-empty", (
        'MPN\tRefDes\tQuantity\tManufacturer\n\tJ1\t1\tYuan\nA1\tJ2\t1\t\n'
    ), 2, {(2, "MISSING_MPN"), (3, "MISSING_MANUFACTURER")}
    invalid = ["0", "-3", "1.25", "twelve", "", "  ", "2x"]
    yield "quantities", header + "".join(
        f"X{i},Nova,{q},P{i}\n" for i, q in enumerate(invalid)
    ), len(invalid), {(i + 2, "INVALID_QUANTITY") for i in range(len(invalid))}
    yield "token-boundaries", (
        header + 'S1,Nova,3,"R1;R10 R11"\nS2,Nova,2,"R110,R100"\n'
        'S3,Nova,2,"R12, R10"\nS4,Nova,2,"R15; R100"\n'
    ), 4, {(4, "DUPLICATE_REFERENCE"), (5, "DUPLICATE_REFERENCE")}
    yield "escaped-repeat", (
        'Reference Designators;Qty;Manufacturer;MPN\n'
        'U8;1;"A;B";"Z""08"\nU9;1;"A;B";"Z""08"\n'
    ), 2, {(3, "REPEATED_MPN")}
    yield "many-clean-rows", header + "".join(
        f"NN-{i},Sol,1,Q{i}\n" for i in range(600)
    ), 600, set()


def oracle(text: str, sep: str):
    """Use Python's CSV reader as an independent record and quoting reference."""
    reader = csv.reader(io.StringIO(text.removeprefix("\ufeff"), newline=""), delimiter=sep)
    lookup = {alias: key for key, aliases in ALIASES.items() for alias in aliases}
    columns = [lookup[c] for c in next(reader)]
    findings, parts, refs = set(), set(), set()
    count = 0
    for row, cells in enumerate(reader, 2):
        if not cells:
            continue
        count += 1
        if len(cells) != len(columns):
            findings.add((row, "FIELD_COUNT_MISMATCH"))
            continue
        fields = dict(zip(columns, (s.strip() for s in cells)))
        part = fields["part"]
        if not part:
            findings.add((row, "MISSING_MPN"))
        elif part in parts:
            findings.add((row, "REPEATED_MPN"))
        parts.add(part)
        if not fields["maker"]:
            findings.add((row, "MISSING_MANUFACTURER"))
        qty = fields["qty"]
        if not re.fullmatch("[0-9]+", qty) or int(qty) <= 0:
            findings.add((row, "INVALID_QUANTITY"))
        for ref in re.findall(r"[^,;\s]+", fields["refs"]):
            if ref in refs:
                findings.add((row, "DUPLICATE_REFERENCE"))
            refs.add(ref)
    return count, findings


def generated(seed: int, n: int):
    rng = random.Random(seed)
    for case in range(n):
        sep = (",", ";", "\t")[case % 3]
        ending = "\n" if (case // 3) % 2 else "\r\n"
        output = io.StringIO(newline="")
        writer = csv.writer(output, delimiter=sep, lineterminator=ending,
                            quoting=rng.choice([csv.QUOTE_MINIMAL, csv.QUOTE_ALL]))
        columns = list(ALIASES)
        rng.shuffle(columns)
        writer.writerow([rng.choice(ALIASES[k]) for k in columns])
        count = rng.randint(3, 24)
        clean = (case // 3) % 4 == 0
        for i in range(count):
            fields = {
                "part": f"P-{i}",
                "maker": rng.choice(['Arco "AB"', "星河;元件", "Café, SARL", "Sora\tK.K.", "솔"]),
                "qty": "2",
                "refs": rng.choice([" ", ",", ";", "; "]).join((f"Q{i}", f"D{i}")),
                "note": rng.choice(["", '4" wire, red; blue', "µΩ", "3\tpcs", '盒装 "甲"']),
            }
            if i and not clean:
                if rng.randrange(5) == 0:
                    fields["part"] = rng.choice(["", " ", "P-0"])
                if rng.randrange(6) == 0:
                    fields["maker"] = rng.choice(["", "   "])
                if rng.randrange(4) == 0:
                    fields["qty"] = rng.choice(["-1", "0", "3.7", "", "two"])
                if rng.randrange(5) == 0:
                    fields["refs"] = f"Q{i}" + rng.choice([" ", ", ", ";"]) + "D0"
            values = [fields[k] for k in columns]
            if i == count - 1 and not clean and rng.randrange(2) == 0:
                values = values[:-1] if rng.randrange(2) else values + ["extra"]
            writer.writerow(values)
        text = output.getvalue()
        if rng.randrange(2):
            text = text.removesuffix(ending)
        if rng.randrange(2):
            text = "\ufeff" + text
        yield f"random-{case:03d}", text, *oracle(text, sep)


def exercise(runner, seed, n):
    cases = [*examples(), *generated(seed, n)]
    covered = set()
    first = []
    # Second pass runs in reverse on the same instance and swaps input pointers.
    for pass_id in range(2):
        sequence = range(len(cases)) if not pass_id else reversed(range(len(cases)))
        for i in sequence:
            name, text, count, required = cases[i]
            offset = OFFSETS[(i + pass_id) % 2]
            covered.update(code for _, code in required)
            try:
                raw = runner.run(text.encode(), offset)
                validate(raw, (count, required))
                if pass_id:
                    require(raw == first[i], "JSON bytes changed on repeated call")
                else:
                    first.append(raw)
            except Exception as error:
                raise AssertionError(
                    f"{name}, offset={offset}, seed={seed}: {error}\n"
                    f"Input prefix: {ascii(text[:1300])}"
                ) from error
    require(covered == CODES, "fixture coverage regression")
    print(f"PASS: {len(cases) - n} hand-written + {n} generated BOMs, "
          f"{runner.calls} calls, 6 issue codes, offsets {OFFSETS}, seed {seed}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("module", nargs="?", type=Path, default=Path(__file__).with_name("submission.wasm"))
    parser.add_argument("--input", help="Run one local file, or - to read stdin, and print raw JSON")
    parser.add_argument("--offset", type=int, choices=OFFSETS, default=0, help="Input address for --input")
    parser.add_argument("--cases", type=int, default=120, help="Number of random cases in addition to fixed cases")
    parser.add_argument("--seed", type=int, default=SEED)
    options = parser.parse_args()
    if options.cases < 0:
        parser.error("--cases cannot be negative")
    runner = Runner(options.module.read_bytes())
    if options.input is not None:
        data = sys.stdin.buffer.read() if options.input == "-" else Path(options.input).read_bytes()
        raw = runner.run(data, options.offset)
        validate(raw)
        sys.stdout.buffer.write(raw + b"\n")
    else:
        exercise(runner, options.seed, options.cases)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, AssertionError, wt.WasmtimeError, wt.Trap) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        sys.exit(1)
