//! Component Ledger — import-free BOM audit core.
use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt::Write;

/// Records are split only outside quoted fields, including embedded CRLFs.
struct Rows<'a> {
    rest: &'a str,
    sep: u8,
}
impl Iterator for Rows<'_> {
    type Item = Vec<String>;
    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.rest.as_bytes();
        if bytes.is_empty() { return None; }
        let mut result = Vec::new();
        let (mut i, mut start, mut quoted) = (0, 0, false);
        let mut field = String::new();
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' {
                field.push_str(&self.rest[start..i]);
                if quoted && bytes.get(i + 1) == Some(&b'"') {
                    field.push('"');
                    i += 1;
                } else {
                    quoted = !quoted;
                }
                start = i + 1;
            } else if !quoted && (b == self.sep || matches!(b, b'\n' | b'\r')) {
                field.push_str(&self.rest[start..i]);
                result.push(field.trim().to_owned());
                field.clear();
                if b != self.sep {
                    i += 1 + usize::from(b == b'\r' && bytes.get(i + 1) == Some(&b'\n'));
                    self.rest = &self.rest[i..];
                    return Some(result);
                }
                start = i + 1;
            }
            i += 1;
        }
        field.push_str(&self.rest[start..]);
        result.push(field.trim().to_owned());
        self.rest = "";
        Some(result)
    }
}

fn columns(names: &[String]) -> [Option<usize>; 4] {
    let mut result = [None; 4];
    for (i, name) in names.iter().enumerate() {
        let normalized: String = name.chars().filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase()).collect();
        let key = match normalized.as_str() {
            "mpn" | "pn" | "partnumber" | "partno" | "manufacturerpartnumber"
            | "manufacturerpartno" | "manufacturerpn" | "manufacturerpart"
            | "mfrpartnumber" | "mfrpartno" | "mfrpn" | "mfgpn" | "mfgpartnumber" => 0,
            "manufacturer" | "mfr" | "mfg" | "maker" | "brand" | "manufacturername"
            | "mfrname" | "vendor" => 1,
            "quantity" | "qty" | "quantityperboard" | "qtyperboard" | "count" | "amount" => 2,
            "referencedesignators" | "referencedesignator" | "refdes" | "reference"
            | "references" | "refs" | "ref" | "designators" | "designator" | "refdesignators"
            | "referencedes" | "refdesignator" => 3,
            _ => continue,
        };
        result[key].get_or_insert(i);
    }
    result
}

#[derive(Default)]
struct Report {
    count: usize,
    issues: String,
}
impl Report {
    fn add(&mut self, row: usize, code: &str, message: &str) {
        let sev = if matches!(code, "REPEATED_MPN" | "MISSING_MANUFACTURER") {
            "warning"
        } else {
            "error"
        };
        // Messages are internal templates with row numbers only, never input text.
        if !self.issues.is_empty() { self.issues.push(','); }
        write!(self.issues, r#"{{"row":{row},"severity":"{sev}","code":"{code}","message":"{message}"}}"#).unwrap();
    }
}

fn audit(source: &str) -> String {
    let source = source.trim_start_matches('\u{feff}').trim_start_matches(['\r', '\n']);
    // Try complete header records, so a quoted delimiter cannot win a vote.
    let mut best = (0, 0);
    let mut sep = b',';
    for candidate in [b',', b'\t', b';'] {
        let header = Rows { rest: source, sep: candidate }.next().unwrap_or_default();
        let rank = (columns(&header).iter().flatten().count(), header.len());
        if rank > best {
            best = rank;
            sep = candidate;
        }
    }
    let mut rows = Rows { rest: source, sep };
    let header = rows.next().unwrap_or_default();
    let positions = columns(&header);
    let mut parts = BTreeMap::new();
    let mut placements = BTreeMap::new();
    let mut out = Report::default();
    for (index, fields) in rows.enumerate() {
        let row = index + 2;
        if fields.len() == 1 && fields[0].is_empty() { continue; }
        out.count += 1;
        if fields.len() != header.len() {
            out.add(row, "FIELD_COUNT_MISMATCH", &format!(
                "Expected {} columns, found {}. Check delimiters and quoting.", header.len(), fields.len()));
            continue;
        }
        let [part, maker, qty, refs] = positions.map(|i| i.map_or("", |k| fields[k].as_str()));
        if part.is_empty() {
            out.add(row, "MISSING_MPN", "Supply the manufacturer part number.");
        } else {
            let first = parts.entry(part.to_ascii_uppercase()).or_insert(row);
            if *first != row {
                out.add(row, "REPEATED_MPN", &format!(
                    "Part also listed on row {first}. Check whether placements are separate."));
            }
        }
        if maker.is_empty() {
            out.add(row, "MISSING_MANUFACTURER", "Provide the manufacturer for procurement.");
        }
        if !qty.bytes().all(|v| v.is_ascii_digit()) || !qty.bytes().any(|v| v != b'0') {
            out.add(row, "INVALID_QUANTITY", "Use a positive integer quantity in decimal digits.");
        }
        let mut duplicate = None;
        for token in refs.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '|')) {
            if token.is_empty() { continue; }
            match placements.entry(token.to_ascii_uppercase()) {
                Entry::Vacant(v) => { v.insert(row); }
                Entry::Occupied(o) => { duplicate.get_or_insert(*o.get()); }
            }
        }
        if let Some(first) = duplicate {
            out.add(row, "DUPLICATE_REFERENCE", &format!(
                "Reference already assigned on row {first}. Each placement needs a unique designator."));
        }
    }
    format!(r#"{{"row_count":{},"issues":[{}]}}"#, out.count, out.issues)
}

// The Wasm adapter copies host input to a nonzero staging region below the
// stack, then copies the result back. Both lengths are checked before access.
#[unsafe(no_mangle)]
pub extern "C" fn solve(src: usize, n: usize, dst: usize, cap: usize) -> usize {
    if src != 262144 || dst != 524288 || n > 262144 || cap > 262144 { return 0; }
    let bytes = unsafe { std::slice::from_raw_parts(src as *const u8, n) };
    let Ok(text) = std::str::from_utf8(bytes) else { return 0; };
    let result = audit(text);
    if result.len() > cap { return 0; }
    unsafe { std::ptr::copy_nonoverlapping(result.as_ptr(), dst as *mut u8, result.len()); }
    result.len()
}
