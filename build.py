"""Build Component Ledger with Rust and wasmtime-py. No runtime dependencies."""
from pathlib import Path
import subprocess
import argparse
import tempfile
import wasmtime as wt

ROOT = Path(__file__).resolve().parent
MAGIC = b'\0asm\x01\0\0\0'


def u32(n):
    assert n >= 0
    return bytes([n]) if n < 128 else bytes([128 | (n & 127)]) + u32(n >> 7)


def read(data, pos=0):
    n = shift = 0
    while True:
        b = data[pos]
        pos += 1
        n |= (b & 127) << shift
        if b < 128:
            return n, pos
        shift += 7


def block(b):
    return u32(len(b)) + b


def sections(data):
    assert data.startswith(MAGIC)
    p, result = len(MAGIC), {}
    while p < len(data):
        tag = data[p]
        length, p = read(data, p + 1)
        if tag:
            assert tag not in result
            result[tag] = data[p:p + length]
        p += length
    assert p == len(data)
    return result


def link(data):
    """Append one normal Wasm function to handle valid address zero in Rust.

    The WAT module's imported function declarations serve only to align the
    index of the call with the Rust linker. Only the function body is copied.
    """
    s = sections(data)
    assert 2 not in s and 8 not in s
    assert s[5] == b'\x01\x01\x04\x04'  # exactly one four-page fixed memory
    nf, offset = read(s[3])
    ids = []
    for _ in range(nf):
        ty, offset = read(s[3], offset)
        ids.append(ty)
    nexports, offset = read(s[7])
    for _ in range(nexports):
        n, offset = read(s[7], offset)
        name, kind = s[7][offset:offset + n], s[7][offset + n]
        index, offset = read(s[7], offset + n + 1)
        if name == b'solve' and kind == 0:
            solve = index
    declarations = '(import "link" "preceding" (func))\n' * solve
    # Each burst is guarded by i + 32 <= n. The tail loop below still
    # handles all non-multiples, including inputs shorter than 32 bytes.
    burst = '\n              '.join(
        f'(i64.store offset={131072 + k} align=1 (local.get $i) '
        f'(i64.load offset={k} align=1 (i32.add (local.get $i) (local.get $src))))'
        for k in range(0, 32, 8)
    )
    adapter = wt.wat2wasm(f"""(module
        {declarations}
        (import "link" "core" (func $core (param i32 i32 i32 i32) (result i32)))
        (memory 4 4)
        (func (param $src i32) (param $n i32) (param $out i32) (param $cap i32)
              (result i32) (local $i i32) (local $result i32)
          (if (i32.gt_u (local.get $n) (i32.const 65536)) (then (return (i32.const 0))))
          (if (i32.gt_u (local.get $src) (i32.sub (i32.const 131072) (local.get $n)))
            (then (return (i32.const 0))))
          ;; The input lies in pages 1 and 2. Copy each complete eight-byte
          ;; word to disjoint page 3 before handling the final 0..7 bytes.
          ;; Explicit align=1 permits any valid caller offset in Wasm MVP.
          (block $tail_words
            (loop $burst
              (br_if $tail_words (i32.gt_u (i32.add (local.get $i) (i32.const 32)) (local.get $n)))
              {burst}
              (local.set $i (i32.add (local.get $i) (i32.const 32)))
              (br $burst)))
          (block $tail
            (loop $words
              (br_if $tail (i32.gt_u (i32.add (local.get $i) (i32.const 8)) (local.get $n)))
              (i64.store offset=131072 align=1 (local.get $i)
                 (i64.load align=1 (i32.add (local.get $i) (local.get $src))))
              (local.set $i (i32.add (local.get $i) (i32.const 8)))
              (br $words)))
          (block $done
            (loop $copy
              (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
              (i32.store8 offset=131072 (local.get $i)
                 (i32.load8_u (i32.add (local.get $i) (local.get $src))))
              (local.set $i (i32.add (local.get $i) (i32.const 1)))
              (br $copy)))
          (local.set $result (call $core (i32.const 131072)
             (local.get $n) (local.get $out) (local.get $cap)))
          ;; Only address zero needs its opening JSON brace written in Wasm.
          (if (i32.and (i32.eqz (local.get $out)) (i32.ne (local.get $result) (i32.const 0)))
            (then (i32.store8 (i32.const 0) (i32.const 123))))
          local.get $result))""")
    body = sections(adapter)[10]
    assert body[0] == 1
    s[7] = b'\x02' + block(b'memory') + b'\x02\x00' + block(b'solve') + b'\x00' + u32(nf)
    count, p = read(s[3])
    s[3] = u32(count + 1) + s[3][p:] + u32(ids[solve])
    bodies, p = read(s[10])
    assert bodies == nf
    s[10] = u32(nf + 1) + s[10][p:] + body[1:]
    binary = MAGIC + b''.join(bytes([tag]) + block(raw) for tag, raw in s.items())
    compiled = wt.Module(wt.Engine(), binary)
    assert not compiled.imports and [e.name for e in compiled.exports] == ['memory', 'solve']
    return binary


if __name__ == '__main__':
    options = argparse.ArgumentParser()
    options.add_argument('--opt', choices=('s','z','2','3'), default='s')
    flags = options.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'core.wasm'
        # With wasm-ld's stack-first layout the stack starts at 204800 and
        # descends, leaving 8 KiB above page 3 for the Rust call stack. All
        # linked data, including the fixed index, follows the stack pointer.
        subprocess.run(['rustc', '--edition=2024', '--target=wasm32-unknown-unknown',
                        '--crate-type=cdylib', '-Copt-level='+flags.opt, '-Cpanic=abort',
                        '-Cstrip=symbols', '-Clto=fat', '-Ccodegen-units=1',
                        '-Ctarget-cpu=mvp', '-Ctarget-feature=-bulk-memory,-bulk-memory-opt',
                        '-Clink-arg=-zstack-size=204800', '-Clink-arg=--stack-first',
                        '-Clink-arg=--compress-relocations', '-Clink-arg=--strip-debug',
                        '-Clink-arg=--initial-memory=262144', '-Clink-arg=--max-memory=262144',
                        '--remap-path-prefix', str(ROOT) + '=.', 'ledger.rs', '-o', str(path)],
                       check=True, cwd=ROOT)
        result = link(path.read_bytes())
        (ROOT / 'submission.wasm').write_bytes(result)
        print(f'Built {len(result)} bytes, four fixed pages')
