"""Exercise the documented guest bounds and report consumption with Wasmtime."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path

import wasmtime as wt

from build import sections

ROOT = Path(__file__).resolve().parent
PAGE = 65536
BUDGET = 20_000_000


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--runner', type=Path, default=ROOT / 'test_wasm.py')
    parser.add_argument('--module', type=Path, default=ROOT / 'submission.wasm')
    args = parser.parse_args()
    spec = importlib.util.spec_from_file_location('synthetic', args.runner)
    test = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(test)
    data = args.module.read_bytes()
    parts = sections(data)
    assert 2 not in parts and 4 not in parts and parts[5] == b'\x01\x01\x04\x04'
    print(f'bytes={len(data)} sha256={hashlib.sha256(data).hexdigest()}')
    cfg = wt.Config()
    cfg.consume_fuel = True
    engine = wt.Engine(cfg)
    store = wt.Store(engine)
    mod = wt.Module(engine, data)
    assert not mod.imports
    store.set_limits(memory_size=4*PAGE, tables=1, table_elements=32)
    store.set_fuel(BUDGET)
    exports = wt.Instance(store, mod, []).exports(store)
    memory, solve = exports['memory'], exports['solve']
    assert set(exports) == {'memory', 'solve'}
    assert memory.size(store) == 4
    calls, high, max_out = 0, 0, 0

    def run(src, offset=0, dest=PAGE, cap=8192, *, expect=True):
        nonlocal high, calls, max_out
        available = min(cap, 2 * PAGE - dest)
        assert len(src) <= PAGE
        memory.write(store, b'\x9d' * (available + (dest + available < 2 * PAGE)), dest)
        memory.write(store, src, offset)
        edge = memory.read(store, dest + available, dest + available + 1)
        store.set_fuel(BUDGET)
        n = solve(store, offset, len(src), dest, cap)
        fuel = BUDGET - store.get_fuel()
        high, calls, max_out = max(high, fuel), calls + 1, max(max_out, n)
        assert 0 <= n <= available and (n != 0) == expect, (len(src), offset, dest, cap, n)
        if dest + available < 2 * PAGE:
            assert memory.read(store, dest + available, dest + available + 1) == edge
        if offset + len(src) <= dest or offset >= dest + available:
            assert memory.read(store, offset, offset + len(src)) == src
        return bytes(memory.read(store, dest, dest + n)), fuel

    for name, text, count, expected in [*test.examples(), *test.generated(test.SEED, 1250)]:
        src = text.encode()
        actual, _ = run(src)
        result = test.validate(actual, (count, expected))
        assert {(issue['row'], issue['code']) for issue in result['issues']} == expected, name
        assert all(i['severity'] == ('warning' if i['code'] == 'REPEATED_MPN' else 'error')
                   for i in result['issues']), name
        assert actual == run(src, 1024)[0] == run(src, cap=65536)[0]
    print(f'corpus={calls} calls, peak={high} fuel, longest={max_out} bytes')

    head = b'MPN,Manufacturer,Quantity,Reference Designators,Notes\r\n'
    sample = head + b'A,X,1,R1,\nA,X,1,R1,\n'
    baseline, _ = run(sample)
    for dest in [0, 1, 97, 4096, 65535, 65536, 125000]:
        for cap in [len(baseline), 8192, 65536, 1048576, 0xffffffff]:
            assert baseline == run(sample, dest=dest, cap=cap)[0]
        run(sample, dest=dest, cap=len(baseline) - 1, expect=False)
    run(sample, cap=0, expect=False)
    run(b'\x80', expect=False)
    assert run(b'')[0] and json.loads(run(b'')[0])['row_count'] == 0
    for bad in [(0, PAGE+1, PAGE, 8192), (-1, 2, PAGE, 8192), (2*PAGE, 1, PAGE, 8192),
                (0, 1, -1, 8192), (0, 1, 2*PAGE, 8192), (0, -1, PAGE, 8192)]:
        store.set_fuel(BUDGET)
        assert solve(store, *bad) == 0
    for label, payload, expected_rows in [
        ('long-field', (head+b'A,X,1,U1,').ljust(PAGE,b'p'), 1),
        ('many-rows', (head + b''.join(f'P{i},M,1,R{i},\n'.encode() for i in range(3000))).ljust(PAGE, b' '), 3000),
        ('blank-lines', head.ljust(PAGE, b'\n'), 0),
        ('escaped-quotes', (head + b'A,X,1,U1,"' + b'""'*32000 + b'"').ljust(PAGE,b' '), 1),
    ]:
        assert len(payload) == PAGE
        actual, fuel = run(payload)
        test.validate(actual, (expected_rows, set()))
        print(f'{label}: {len(payload)} input bytes, {fuel} fuel')
    assert memory.size(store) == 4
    print(f'PASS budget={BUDGET} fuel, peak={high}, calls={calls} plus 6 invalid windows')


if __name__ == '__main__':
    main()
