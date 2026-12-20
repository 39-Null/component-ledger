"""Compile Rust, then link a small WebAssembly host-memory adapter.

Wasm permits offset zero. Rust slice pointers must be non-null. This wrapper
copies the caller's bytes with memory.copy before the Rust function runs.
It adds one function of the same type, and redirects only the solve export.
"""
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parent
HOST = 256 * 1024

def uleb(n):
    assert n >= 0
    return bytes([n]) if n < 128 else bytes([128 | n & 127]) + uleb(n >> 7)

def read(b, p=0):
    value = shift = 0
    while True:
        v = b[p]
        p += 1
        value |= (v & 127) << shift
        if v < 128:
            return value, p
        shift += 7

def block(b):
    return uleb(len(b)) + b

def const(n):
    # Signed i32.const. The two addresses both have a low final group.
    enc = uleb(n)
    assert enc[-1] < 64
    return b'\x41' + enc

def adapter(callee):
    # Args are (in, size, out, capacity). Local 4 holds the actual byte count.
    op = bytearray.fromhex("01 01 7f")
    for pos, size in [(0, 1), (2, 3)]:
        # Require pos <= HOST and size <= HOST - pos, using unsigned comparisons.
        op += bytes([0x20, pos]) + const(HOST) + b'\x4b'
        op += bytes([0x20, size]) + const(HOST) + bytes([0x20, pos, 0x6b, 0x4b])
        op += bytes.fromhex("72 04 40 41 00 0f 0b")  # or, if, return 0, end
    copy = bytes.fromhex("fc 0a 00 00")
    op += const(HOST) + bytes.fromhex("20 00 20 01") + copy
    op += const(HOST) + b'\x20\x01' + const(2 * HOST) + b'\x20\x03'
    op += b'\x10' + uleb(callee) + bytes.fromhex("21 04")
    op += bytes.fromhex("20 02") + const(2 * HOST) + b'\x20\x04' + copy
    return bytes(op) + bytes.fromhex("20 04 0b")

def link(wasm):
    assert wasm[:8] == b'\0asm\1\0\0\0'
    sections = {}
    pos = 8
    while pos < len(wasm):
        kind = wasm[pos]
        size, pos = read(wasm, pos + 1)
        if kind:
            assert kind not in sections
            sections[kind] = wasm[pos:pos+size]
        pos += size
    assert 2 not in sections, "unexpected imports"
    f = sections[3]
    count, start = read(f)
    p = start
    types = []
    for _ in range(count):
        kind, p = read(f, p)
        types.append(kind)
    exports = sections[7]
    num, p = read(exports)
    new = bytearray(uleb(num))
    target = None
    for _ in range(num):
        length, p = read(exports, p)
        name = exports[p:p+length]
        k = exports[p+length]
        idx, p = read(exports, p + length + 1)
        if name == b'solve':
            assert k == 0
            target, idx = idx, count
        new.extend(block(name) + bytes([k]) + uleb(idx))
    assert target is not None
    sections[7] = bytes(new)
    sections[3] = uleb(count+1) + f[start:] + uleb(types[target])
    code = sections[10]
    body_count, p = read(code)
    assert body_count == count
    sections[10] = uleb(count+1) + code[p:] + block(adapter(target))
    result = wasm[:8] + b''.join(bytes([k]) + block(v) for k, v in sections.items())
    assert len(result) <= 262144
    return result

if __name__ == '__main__':
    with TemporaryDirectory() as tmp:
        core = Path(tmp) / 'core.wasm'
        run(['rustc', '--edition=2024', '--target=wasm32-unknown-unknown',
             '--crate-type=cdylib', '-Copt-level=s', '-Cpanic=abort', '-Cstrip=symbols',
             '-Clto=fat', '-Ccodegen-units=1', '-Clink-arg=-zstack-size=1048576',
             '--remap-path-prefix', str(ROOT)+'=.', 'ledger.rs', '-o', str(core)],
            cwd=ROOT, check=True)
        artifact = link(core.read_bytes())
        (ROOT / 'submission.wasm').write_bytes(artifact)
        print('submission.wasm', len(artifact), 'bytes')
