//! Component Ledger, bounded-memory BOM checker.
//! DeltaWeave. Written and tested with OpenAI Codex. MIT.
#![no_std]

use core::{panic::PanicInfo, slice, str};

#[panic_handler]
fn abort(_: &PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}


// Bits 0-2 select comma, tab or semicolon. Bit 3 ends an unquoted
// record, bit 4 starts/ends a quoted run and bit 5 separates references.
const KIND: [u8; 256] = {
    let mut t = [0u8; 256];
    t[b',' as usize] = 1 | 32;
    t[b'\t' as usize] = 2 | 32;
    t[b';' as usize] = 4 | 32;
    t[b'\n' as usize] = 8 | 32;
    t[b'\r' as usize] = 8 | 32;
    t[b'"' as usize] = 16;
    t[11] = 32;
    t[12] = 32;
    t[32] = 32;
    t[b'|' as usize] = 32;
    t
};

type Span = (usize, usize);
const NONE: usize = usize::MAX;
const STAGE: usize = 2 * 65536;

// Remove only CSV syntax. Writes never overtake the read cursor and never
// invalidate spans belonging to earlier fields, even for multiline records.
fn field(src: &mut [u8], pos: &mut usize, sep: u8) -> (Span, bool) {
    let mask = (KIND[sep as usize] & 7) | 24;
    let mut start = *pos;
    let mut read = start;
    let mut write;
    let mut quoted = false;
    let mut more = false;
    // For ordinary single-piece quoted fields keep an exact view of
    // their interior. Only escaped or mixed fields need byte compaction.
    if src.get(read) == Some(&b'"') {
        start += 1;
        read = start;
        while read < src.len() && src[read] != b'"' { read += 1; }
        write = read;
        if read < src.len() {
            read += 1;
            if src.get(read) == Some(&b'"') {
                // Revisit the first escaped pair in the compaction loop.
                read -= 1;
                quoted = true;
            }
        }
    } else {
        while read < src.len() {
            let ch = src[read];
            if KIND[ch as usize] & mask != 0 { break; }
            read += 1;
        }
        write = read;
    }
    // Most fields stop at the first delimiter. Skip the compaction
    // state machine when the syntactic boundary is already known.
    if !quoted && read < src.len() && (src[read] == sep || src[read] == 10 || src[read] == 13) {
        let delimiter = src[read];
        read += 1;
        more = delimiter == sep;
        if delimiter == 13 && src.get(read) == Some(&10) { read += 1; }
    } else {
        while read < src.len() {
            let ch = src[read];
            read += 1;
            if ch == b'"' {
                if quoted && src.get(read) == Some(&b'"') { read += 1; }
                else { quoted = !quoted; continue; }
            } else if !quoted && (ch == sep || ch == 10 || ch == 13) {
                more = ch == sep;
                if ch == 13 && src.get(read) == Some(&10) { read += 1; }
                break;
            }
            src[write] = ch;
            write += 1;
        }
    }
    *pos = read;
    // A delimiter is always ASCII, and the entire input was validated first.
    while start < write {
        let ch = src[start];
        if ch < 128 {
            if !matches!(ch, 9..=13 | 32) { break; }
            start += 1;
            continue;
        }
        let n = space(&src[start..write]);
        if n == 0 { break; }
        start += n;
    }
    while start < write {
        let ch = src[write - 1];
        if ch < 128 {
            if !matches!(ch, 9..=13 | 32) { break; }
            write -= 1;
            continue;
        }
        let mut at = write - 1;
        while at > start && src[at] & 192 == 128 { at -= 1; }
        if space(&src[at..write]) == 0 { break; }
        write = at;
    }
    ((start, write - start), more)
}

// Non-ASCII members of the Unicode White_Space property. The caller
// already validated UTF-8 for the entire input. All other bytes return 0.
fn space(b: &[u8]) -> usize {
    match b {
        [0xc2, 0x85 | 0xa0, ..] => 2,
        [0xe1, 0x9a, 0x80, ..] |
        [0xe2, 0x80, 0x80..=0x8a | 0xa8 | 0xa9 | 0xaf, ..] |
        [0xe2, 0x81, 0x9f, ..] |
        [0xe3, 0x80, 0x80, ..] => 3,
        _ => 0,
    }
}

// Non-ASCII bytes are preserved exactly, including UTF-8 continuation bytes.
const LOWER: [u8; 256] = {
    let mut x = [0; 256];
    let mut at = 0;
    while at < 256 {
        x[at] = (at as u8).to_ascii_lowercase();
        at += 1;
    }
    x
};

fn key(raw: &[u8]) -> usize {
    // Every allowed alias is alphabetic. A digit rules out every match.
    let mut name = [0; 24];
    let mut n = 0;
    for ch in raw {
        if ch.is_ascii_alphabetic() {
            if n == name.len() { return NONE; }
            name[n] = LOWER[*ch as usize];
            n += 1;
        } else if ch.is_ascii_digit() { return NONE; }
    }
    // Comparisons are exact after normalization. Bucket aliases by byte
    // length to keep one comparison loop and no dynamic allocations.
    // The last byte of each record is the destination slot.
    let mut aliases: &[u8] = match n {
        2 => b"pn0",
        3 => b"mpn0mfr1mfg1qty2ref3",
        4 => b"refs3",
        5 => b"mfrpn0mfgpn0maker1brand1count2",
        6 => b"partno0vendor1amount2refdes3",
        7 => b"mfrname1",
        8 => b"quantity2",
        9 => b"mfrpartno0reference3",
        10 => b"partnumber0references3designator3",
        11 => b"qtyperboard2designators3",
        12 => b"manufacturer1referencedes3",
        13 => b"mfrpartnumber0mfgpartnumber0refdesignator3",
        14 => b"manufacturerpn0refdesignators3",
        16 => b"manufacturerpart0manufacturername1quantityperboard2",
        18 => b"manufacturerpartno0",
        19 => b"referencedesignator3",
        20 => b"referencedesignators3",
        22 => b"manufacturerpartnumber0",
        _ => return NONE,
    };
    while !aliases.is_empty() {
        if aliases[..n].iter().zip(&name[..n]).all(|(a, b)| a == b) {
            return (aliases[n] - b'0') as usize;
        }
        aliases = &aliases[n + 1..];
    }
    NONE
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
    // With exactly one separator kind, all other candidates can
    // recognize at most one column. Fall back for ambiguous headers.
    let mut chosen = 0;
    let mut inside = false;
    for &ch in &src[start..] {
        if ch == b'"' { inside = !inside; }
        if inside { continue; }
        if matches!(ch, 10 | 13) { break; }
        if matches!(ch, b',' | b'\t' | b';') {
            if chosen != 0 && ch != chosen { chosen = 0; break; }
            chosen = ch;
        }
    }
    for sep in [chosen, b',', b'\t', b';'] {
        if sep == 0 { continue; }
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
        if sep == chosen && best.cols.iter().any(|&v| v != NONE) { break; }
    }
    best
}

// Each call starts with an empty live mask. It can only reach a bucket
// after writing that bucket and its first entry during the current call.
const BUCKETS: usize = 1024;
const MAX_KEYS: usize = 6144;
static mut INDEX: [[u16; 4]; MAX_KEYS] = [[0; 4]; MAX_KEYS];
static mut HEADS: [u16; BUCKETS * 2] = [0; BUCKETS * 2];
struct Index {
    live: [u32; BUCKETS * 2 / 32],
    len: usize,
}
impl Index {
    fn find_or_add(&mut self, src: &[u8], span: Span, row: usize, base: usize) -> Option<usize> {
        let (off, len) = span;
        let name = &src[off..off + len];
        let mut hash = 2166136261u32;
        for b in name {
            hash = (hash ^ LOWER[*b as usize] as u32).wrapping_mul(16777619);
        }
        let slot = base + ((hash ^ (hash >> 16)) as usize & (BUCKETS - 1));
        // Bits 0..12 hold a one-based link (max 6144, zero ends
        // a chain). The top three bits skip most unrelated entries.
        // Even a full hash match requires exact ASCII-folded equality.
        let stamp = ((hash >> 16) as u16) & 0xe000;
        let block = &mut self.live[slot / 32];
        let flag = 1u32 << (slot % 32);
        let head = if *block & flag == 0 { 0 } else { unsafe { HEADS[slot] } };
        let mut next = head;
        // Single-threaded Wasm, no imports or reentrant calls. Previously
        // published entries are read by value, without aliasing host buffers.
        while next != 0 {
            let [start, size, first, link] = unsafe { INDEX[(next & 0x1fff) as usize - 1] };
            let s = start as usize;
            if next & 0xe000 == stamp && size as usize == len
                && name.iter().zip(&src[s..s+len])
                    .all(|(&a, &b)| LOWER[a as usize] == LOWER[b as usize])
            {
                return Some(first as usize);
            }
            next = link;
        }
        if self.len == MAX_KEYS || row > 65535 || off > 65535 || len > 65535 { return None; }
        unsafe {
            INDEX[self.len] = [off as u16, len as u16, row as u16, head];
            HEADS[slot] = ((self.len + 1) as u16) | stamp;
        }
        self.len += 1;
        *block |= flag;
        Some(0)
    }
}

struct Out<'a> {
    buf: &'a mut [u8],
    pos: usize,
    any: bool,
}
impl Out<'_> {
    #[inline(always)]
    fn put(&mut self, bytes: &[u8]) -> Option<()> {
        let end = self.pos + bytes.len();
        self.buf.get_mut(self.pos..end)?.copy_from_slice(bytes);
        self.pos = end;
        Some(())
    }
    fn number(&mut self, mut n: usize) -> Option<()> {
        if n < 10 {
            *self.buf.get_mut(self.pos)? = b'0' + n as u8;
            self.pos += 1;
            return Some(());
        }
        let mut digits = [0; 10];
        let mut i = digits.len();
        loop {
            i -= 1;
            digits[i] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 { return self.put(&digits[i..]); }
        }
    }
    fn issue(&mut self, row: usize, detail: &[u8], first: usize) -> Option<()> {
        // Include the comma for all but the first report.
        self.put(&b",{\"row\":"[(!self.any) as usize..])?;
        self.any = true;
        self.number(row)?;
        self.put(detail)?;
        if first != 0 { self.number(first)?; }
        self.put(b".\"}")
    }
}

fn audit(src: &mut [u8], buf: &mut [u8], omit_open: bool) -> Option<usize> {
    str::from_utf8(src).ok()?;
    let h = header(src);
    let mut pos = h.end;
    // Column indices >= 16 use the same four slots via a direct search.
    // Slot 4 collects an unneeded first cell for blank-row detection.
    let mut lookup = [4u8; 16];
    for k in 0..4 {
        if let Some(target) = lookup.get_mut(h.cols[k]) { *target = k as u8; }
    }
    let (mut row, mut count) = (1, 0);
    let mut index = Index { live: [0; BUCKETS * 2 / 32], len: 0 };
    let mut out = Out { buf, pos: 0, any: false };
    if !omit_open { out.put(b"{")?; }
    out.put(b"\"issues\":[")?;
    while pos < src.len() {
        row += 1;
        // At a record boundary only. Embedded newlines still belong to field().
        if matches!(src[pos], 10 | 13) {
            let cr = src[pos] == 13;
            pos += 1;
            if cr && src.get(pos) == Some(&10) { pos += 1; }
            continue;
        }
        // A data field follows the header terminator. Every nonempty
        // span therefore has start and length <= 65535. The sole
        // unrepresentable start (65536 at the end of a full page)
        // belongs to an empty final field, equivalent to (0, 0).
        let mut fields = [(0u16, 0u16); 5];
        let mut width = 0;
        let last = 'fields: loop {
            let target = if width < lookup.len() {
                lookup[width] as usize
            } else {
                h.cols.iter().position(|&col| col == width).unwrap_or(4)
            };
            if width != 0 && target == 4 {
                // Unused metadata need no trimming or in-place decoding. Quote
                // pairs toggle twice and cannot terminate the field.
                let mut quoted = false;
                width += 1;
                while pos < src.len() {
                    let c = src[pos];
                    pos += 1;
                    if c == b'"' { quoted = !quoted; }
                    if !quoted && (c == h.sep || c == 10 || c == 13) {
                        if c == h.sep { continue 'fields; }
                        if c == 13 && src.get(pos) == Some(&10) { pos += 1; }
                        break;
                    }
                }
                break (0, 0);
            }
            let (span, more) = field(src, &mut pos, h.sep);
            fields[target] = (span.0 as u16, span.1 as u16);
            width += 1;
            if !more { break span; }
        };
        if width == 1 && last.1 == 0 { continue; }
        count += 1;
        if width != h.width {
            out.issue(row, b",\"severity\":\"error\",\"code\":\"FIELD_COUNT_MISMATCH\",\"message\":\"Column count differs from header", 0)?;
            continue;
        }
        let [part, maker, (q, qlen), (r, rlen), _] = fields;
        let (q, qlen, r, rlen) = (q as usize, qlen as usize, r as usize, rlen as usize);
        if part.1 == 0 {
            out.issue(row, b",\"severity\":\"error\",\"code\":\"MISSING_MPN\",\"message\":\"Part number required", 0)?;
        } else {
            let first = index.find_or_add(src, (part.0 as usize, part.1 as usize), row, 0)?;
            if first != 0 { out.issue(row, b",\"severity\":\"warning\",\"code\":\"REPEATED_MPN\",\"message\":\"Part also on row ", first)?; }
        }
        if maker.1 == 0 {
            out.issue(row, b",\"severity\":\"error\",\"code\":\"MISSING_MANUFACTURER\",\"message\":\"Manufacturer is blank", 0)?;
        }
        let qty = &src[q..q+qlen];
        if !(qty.len() == 1 && matches!(qty[0], b'1'..=b'9')) &&
           (!qty.iter().all(u8::is_ascii_digit) || qty.iter().all(|b| *b == b'0')) {
            out.issue(row, b",\"severity\":\"error\",\"code\":\"INVALID_QUANTITY\",\"message\":\"Use a positive integer", 0)?;
        }
        let mut first = 0;
        let mut start = r;
        let mut i = r;
        while i <= r + rlen {
            let mut step = 1;
            let separator = if i == r + rlen {
                true
            } else {
                let ch = src[i];
                if ch < 128 {
                    KIND[ch as usize] & 32 != 0
                } else {
                    let n = space(&src[i..r + rlen]);
                    // Non-whitespace continues the current token. A UTF-8
                    // continuation can never match a separator start byte.
                    if n > 0 { step = n; }
                    n > 0
                }
            };
            if separator {
                if start < i {
                    let found = index.find_or_add(src, (start, i-start), row, BUCKETS)?;
                    if first == 0 { first = found; }
                }
                start = i + step;
            }
            i += step;
        }
        if first != 0 { out.issue(row, b",\"severity\":\"error\",\"code\":\"DUPLICATE_REFERENCE\",\"message\":\"Reference reused from row ", first)?; }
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
