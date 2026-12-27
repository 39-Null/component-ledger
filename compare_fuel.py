"""Reproduce the parser comparison with two local Wasm files. No downloads."""
import argparse
from hashlib import sha256
from importlib.metadata import version
from pathlib import Path

from test_wasm import PAGE, Runner, SEED, examples, generated, validate, require

COST_LIMIT = 20_000_000
FRESH = (130043969, 212859450, 2632941582)
SCORED = "77dd5fedc29d3378205f044a18eeaec54f7bec595597481d2de31cc1aad52faf"


def call(vm, data, offset, dest, cap):
    vm.memory.write(vm.store, data, offset)
    vm.store.set_fuel(COST_LIMIT)
    n = vm.solve(vm.store, offset, len(data), dest, cap)
    require(0 <= n <= min(cap, 2 * PAGE - dest), "output outside host buffer")
    cost = COST_LIMIT - vm.store.get_fuel()
    return bytes(vm.memory.read(vm.store, dest, dest + n)), cost


def check_group(vms, name, cases, overlap=False):
    before = after = lower = higher = count = 0
    for i, (raw, expected) in enumerate(cases):
        count += 1
        args = (raw, 31, 8, PAGE) if overlap else (raw, i % 16, PAGE, 8192)
        (a, old), (b, new) = [call(vm, *args) for vm in vms]
        where = f"{name} case {i}"
        require(a == b, where + " changed output")
        if expected is None:
            require(not b, where + " should exceed the index limit")
        else:
            report = validate(b, expected)
            found = [(x["row"], x["code"]) for x in report["issues"]]
            require(len(found) == len(expected[1]) and set(found) == expected[1],
                    where + " unexpected or repeated diagnostics")
            for x in report["issues"]:
                level = "warning" if x["code"] == "REPEATED_MPN" else "error"
                require(x["severity"] == level, where + " incorrect severity")
        before += old
        after += new
        lower += new < old
        higher += new > old
    print(f"{name} [{count}] {before:,} -> {after:,} fuel, lower {lower}, higher {higher}")


def end_of_page():
    # The final unquoted field can start at offset 65536 only when empty.
    # Move every required field to this position and overlap the two buffers.
    cells = {"pn": "P", "maker": "M", "qty": "1", "ref": "U"}
    missing = {"pn": "MISSING_MPN", "maker": "MISSING_MANUFACTURER",
               "qty": "INVALID_QUANTITY"}
    for sep in (",", ";", "\t"):
        for last in cells:
            order = [c for c in cells if c != last]
            prefix = (sep.join(["note", *order, last]) + "\n").encode()
            for value in ("", cells[last], '"' + cells[last] + '"'):
                suffix = (sep + sep.join([*(cells[k] for k in order), value])).encode()
                body = prefix.ljust(PAGE - len(suffix), b"z") + suffix
                issues = {(2, missing[last])} if not value and last in missing else set()
                yield body, (1, issues)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scored", type=Path, help="the WU-BOM-001 scored module")
    args = parser.parse_args()
    base = args.scored.read_bytes()
    current = Path(__file__).with_name("submission.wasm").read_bytes()
    require(sha256(base).hexdigest() == SCORED, "expected the scored baseline")
    print(f"Wasmtime {version('wasmtime')}, module bytes {len(base)} -> {len(current)}")
    vms = [Runner(data) for data in (base, current)]
    original = [*examples(), *generated(SEED, 1250)]
    check_group(vms, "Original", ((s.encode(), (n, codes)) for _, s, n, codes in original))
    check_group(vms, "Additional", ((s.encode(), (n, codes)) for seed in FRESH
                                     for _, s, n, codes in generated(seed, 600)))
    start = b"PN,Maker,Qty,Ref\nA,X,1,"
    full = start + b" ".join(f"R{i}".encode() for i in range(6143))
    check_group(vms, "Full index", [(full, (1, set()))])
    check_group(vms, "Overflow and reuse",
                [(full + b" R6143", None), (start + b"R0", (1, set()))])
    check_group(vms, "Last field with overlapping buffers", end_of_page(), overlap=True)


if __name__ == "__main__":
    main()
