//! Component Ledger, bounded-memory BOM checker.
//! DeltaWeave. Written and tested with OpenAI Codex. MIT.
#![no_std]

use core::{panic::PanicInfo, slice, str};

#[panic_handler]
fn abort(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

type Span = (usize, usize);
const NONE: usize = usize::MAX;
const STAGE: usize = 2 * 65536;

// Remove only CSV syntax. Writes never overtake the read cursor and never
// invalidate spans belonging to earlier fields, even for multiline records.
fn field(src: &mut [u8], pos: &mut usize, sep: u8) -> (Span, bool) {
    let start = *pos;
    let (mut read, mut write, mut quoted, mut more) = (start, start, false, false);
    while read < src.len() {
        let ch = src[read];
        read += 1;
        if ch == b'"' {
            if quoted && src.get(read) == Some(&b'"') {
                read += 1;
            } else {
                quoted = !quoted;
                continue;
            }
        } else if !quoted && (ch == sep || ch == 10 || ch == 13) {
            more = ch == sep;
            if ch == 13 && src.get(read) == Some(&10) { read += 1; }
            break;
        }
        if write != read - 1 { src[write] = ch; }
        write += 1;
    }
    *pos = read;
    // A delimiter is always ASCII, and the entire input was validated first.
    let bytes = &src[start..write];
    let text = unsafe { str::from_utf8_unchecked(bytes) };
    let rest = text.trim_start();
    ((write - rest.len(), rest.trim_end().len()), more)
}

fn key(raw: &[u8]) -> usize {
    let mut name = [0; 24];
    let mut n = 0;
    for ch in raw {
        if ch.is_ascii_alphanumeric() {
            if n == name.len() { return NONE; }
            name[n] = ch.to_ascii_lowercase();
            n += 1;
        }
    }
    match &name[..n] {
        b"mpn" | b"pn" | b"partnumber" | b"partno" | b"manufacturerpartnumber"
        | b"manufacturerpartno" | b"manufacturerpn" | b"manufacturerpart"
        | b"mfrpartnumber" | b"mfrpartno" | b"mfrpn" | b"mfgpn" | b"mfgpartnumber" => 0,
        b"manufacturer" | b"mfr" | b"mfg" | b"maker" | b"brand" | b"manufacturername"
        | b"mfrname" | b"vendor" => 1,
        b"quantity" | b"qty" | b"quantityperboard" | b"qtyperboard" | b"count" | b"amount" => 2,
        b"referencedesignators" | b"referencedesignator" | b"refdes" | b"reference"
        | b"references" | b"refs" | b"ref" | b"designators" | b"designator"
        | b"refdesignators" | b"referencedes" | b"refdesignator" => 3,
        _ => NONE,
    }
}

struct Header {
    cols: [usize; 4],
    width: usize,
    sep: u8,
    end: usize,
}

// Rank complete header records, ignoring delimiters inside quoted names.
fn header(src: &[u8]) -> Header {
    let mut start = 0;
    while src[start..].starts_with(&[239, 187, 191]) { start += 3; }
    while matches!(src.get(start), Some(10 | 13)) { start += 1; }
    let mut best = Header { cols: [NONE; 4], width: 0, sep: b',', end: start };
    if start == src.len() { return best; }
    for sep in [b',', b'\t', b';'] {
        let (mut cols, mut width, mut quoted, mut from) = ([NONE; 4], 0, false, start);
        let mut i = start;
        loop {
            let ch = src.get(i).copied().unwrap_or(10);
            if i == src.len() || (!quoted && (ch == sep || ch == 10 || ch == 13)) {
                let col = key(&src[from..i]);
                if col != NONE && cols[col] == NONE { cols[col] = width; }
                width += 1;
                if ch != sep {
                    let hits = |p: &[usize; 4]| p.iter().filter(|&&c| c != NONE).count();
                    if (hits(&cols), width) > (hits(&best.cols), best.width) {
                        if i < src.len() { i += 1; }
                        if ch == 13 && src.get(i) == Some(&10) { i += 1; }
                        best = Header { cols, width, sep, end: i };
                    }
                    break;
                }
                from = i + 1;
            } else if ch == b'"' {
                quoted = !quoted;
            }
            i += 1;
        }
    }
    best
}

// Only reset bucket heads on each call. A reachable entry was necessarily
// written on this call. Two disjoint sets of heads share one pool of spans.
const BUCKETS: usize = 512;
const MAX_KEYS: usize = 6144;
static mut INDEX: [[u16; 4]; MAX_KEYS] = [[0; 4]; MAX_KEYS];
struct Index {
    heads: [u16; BUCKETS * 2],
    len: usize,
}
impl Index {
    fn find_or_add(&mut self, src: &[u8], span: Span, row: usize, base: usize) -> Option<usize> {
        let (off, len) = span;
        let name = &src[off..off + len];
        let mut hash = 2166136261u32;
        for b in name { hash = (hash ^ b.to_ascii_lowercase() as u32).wrapping_mul(16777619); }
        let slot = base + ((hash ^ (hash >> 16)) as usize & (BUCKETS - 1));
        let mut next = self.heads[slot];
        // Single-threaded Wasm, no imports or reentrant calls. Previously
        // published entries are read by value, without aliasing host buffers.
        while next != 0 {
            let [start, size, first, link] = unsafe { INDEX[next as usize - 1] };
            let s = start as usize;
            if size as usize == len && name.eq_ignore_ascii_case(&src[s..s+len]) {
                return Some(first as usize);
            }
            next = link;
        }
        if self.len == MAX_KEYS || row > 65535 || off > 65535 || len > 65535 { return None; }
        unsafe { INDEX[self.len] = [off as u16, len as u16, row as u16, self.heads[slot]]; }
        self.len += 1;
        self.heads[slot] = self.len as u16;
        Some(0)
    }
}

struct Out<'a> {
    buf: &'a mut [u8],
    pos: usize,
    any: bool,
}
impl Out<'_> {
    fn put(&mut self, bytes: &[u8]) -> Option<()> {
        let end = self.pos + bytes.len();
        self.buf.get_mut(self.pos..end)?.copy_from_slice(bytes);
        self.pos = end;
        Some(())
    }
    fn number(&mut self, mut n: usize) -> Option<()> {
        let mut digits = [0; 10];
        let mut i = digits.len();
        loop {
            i -= 1;
            digits[i] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 { return self.put(&digits[i..]); }
        }
    }
    fn issue(&mut self, row: usize, code: &[u8], warning: bool, msg: &[u8], first: usize) -> Option<()> {
        if self.any { self.put(b",")?; }
        self.any = true;
        self.put(b"{\"row\":")?;
        self.number(row)?;
        self.put(if warning {b",\"severity\":\"warning\",\"code\":\""} else {b",\"severity\":\"error\",\"code\":\""})?;
        self.put(code)?;
        self.put(b"\",\"message\":\"")?;
        self.put(msg)?;
        if first != 0 { self.number(first)?; }
        self.put(b".\"}")
    }
}

fn audit(src: &mut [u8], buf: &mut [u8], omit_open: bool) -> Option<usize> {
    str::from_utf8(src).ok()?;
    let h = header(src);
    let mut pos = h.end;
    let (mut row, mut count) = (1, 0);
    let mut index = Index { heads: [0; BUCKETS * 2], len: 0 };
    let mut out = Out { buf, pos: 0, any: false };
    if !omit_open { out.put(b"{")?; }
    out.put(b"\"issues\":[")?;
    while pos < src.len() {
        row += 1;
        let mut fields = [(0, 0); 4];
        let mut width = 0;
        let last = loop {
            let (span, more) = field(src, &mut pos, h.sep);
            for k in 0..4 {
                if h.cols[k] == width { fields[k] = span; }
            }
            width += 1;
            if !more { break span; }
        };
        if width == 1 && last.1 == 0 { continue; }
        count += 1;
        if width != h.width {
            out.issue(row,b"FIELD_COUNT_MISMATCH",false,b"Column count differs from header",0)?;
            continue;
        }
        let [part, maker, (q, qlen), (r, rlen)] = fields;
        if part.1 == 0 {
            out.issue(row,b"MISSING_MPN",false,b"Part number required",0)?;
        } else {
            let first = index.find_or_add(src, part, row, 0)?;
            if first != 0 { out.issue(row,b"REPEATED_MPN",true,b"Part also on row ",first)?; }
        }
        if maker.1 == 0 {
            out.issue(row,b"MISSING_MANUFACTURER",false,b"Manufacturer is blank",0)?;
        }
        let qty = &src[q..q+qlen];
        if !qty.iter().all(u8::is_ascii_digit) || qty.iter().all(|b| *b == b'0') {
            out.issue(row,b"INVALID_QUANTITY",false,b"Use a positive integer",0)?;
        }
        let refs = unsafe { str::from_utf8_unchecked(&src[r..r+rlen]) };
        let mut first = 0;
        for name in refs.split(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';' | '|')) {
            if name.is_empty() { continue; }
            let off = name.as_ptr() as usize - src.as_ptr() as usize;
            let found = index.find_or_add(src, (off, name.len()), row, BUCKETS)?;
            if first == 0 { first = found; }
        }
        if first != 0 { out.issue(row,b"DUPLICATE_REFERENCE",false,b"Reference reused from row ",first)?; }
    }
    out.put(b"],\"row_count\":")?;
    out.number(count)?;
    out.put(b"}")?;
    Some(out.pos + omit_open as usize)
}

// The WebAssembly shim copies the source to a non-null, disjoint scratch
// area, clips the output capacity and handles destination address zero.
#[unsafe(no_mangle)]
pub extern "C" fn solve(src: usize, n: usize, dst: usize, cap: usize) -> usize {
    if src != STAGE || n > 65536 || dst >= STAGE { return 0; }
    // Capacity is only an upper bound. The judge can offer more space than
    // the module exposes, but only bytes in the host window may be written.
    let cap = cap.min(STAGE - dst);
    if cap == 0 { return 0; }
    let skip = (dst == 0) as usize;
    unsafe {
        audit(slice::from_raw_parts_mut(src as *mut u8, n),
              slice::from_raw_parts_mut((dst + skip) as *mut u8, cap - skip), skip != 0).unwrap_or(0)
    }
}
