//! Increment E Opt-In Multimodal Consent, Bounded Document QA, Document Generation,
//! and Deterministic CSV Analysis (`MM-01/02/03/05/06/08/09`).

use cognitive_contracts::ContractError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSection {
    pub page_or_section: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentAnswer {
    pub matched_sections: Vec<DocumentSection>,
    pub abstained: bool,
}

/// Parses bounded text/Markdown documents splitting on form-feed page breaks (`\x0c`) or
/// Markdown section boundaries (`# ` / `---`), preserving provenance labels (`MM-06`).
pub fn parse_bounded_text_document(
    raw: &str,
    max_bytes: usize,
) -> Result<Vec<DocumentSection>, ContractError> {
    if raw.len() > max_bytes || raw.trim().is_empty() {
        return Err(ContractError::InvalidState(format!(
            "document must be non-empty and <= {max_bytes} bytes"
        )));
    }

    if raw.contains('\x0c') {
        let mut pages = Vec::new();
        for (idx, chunk) in raw.split('\x0c').enumerate() {
            let trimmed = chunk.trim();
            if !trimmed.is_empty() {
                pages.push(DocumentSection {
                    page_or_section: format!("page {}", idx + 1),
                    text: trimmed.to_string(),
                });
            }
        }
        return Ok(pages);
    }

    let mut sections = Vec::new();
    let mut current_label = "section 1".to_string();
    let mut current_lines: Vec<&str> = Vec::new();
    let mut sec_num = 1usize;

    for line in raw.lines() {
        if let Some(heading) = line.strip_prefix("# ") {
            if !current_lines.is_empty() {
                let text = current_lines.join("\n").trim().to_string();
                if !text.is_empty() {
                    sections.push(DocumentSection {
                        page_or_section: current_label,
                        text,
                    });
                }
                current_lines.clear();
                sec_num += 1;
            }
            current_label = format!("section {}: {}", sec_num, heading.trim());
        } else if line.trim() == "---" {
            let text = current_lines.join("\n").trim().to_string();
            if !text.is_empty() {
                sections.push(DocumentSection {
                    page_or_section: current_label,
                    text,
                });
            }
            current_lines.clear();
            sec_num += 1;
            current_label = format!("section {sec_num}");
        } else {
            current_lines.push(line);
        }
    }

    let tail = current_lines.join("\n").trim().to_string();
    if !tail.is_empty() {
        sections.push(DocumentSection {
            page_or_section: current_label,
            text: tail,
        });
    }

    Ok(sections)
}

/// Answers strictly from matching parsed sections with provenance, setting `abstained = true`
/// when no supporting passage exists (`MM-06`).
pub fn answer_from_document_sections(sections: &[DocumentSection], query: &str) -> DocumentAnswer {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_ascii_lowercase())
        .filter(|t| t.len() >= 2)
        .collect();

    if terms.is_empty() {
        return DocumentAnswer {
            matched_sections: Vec::new(),
            abstained: true,
        };
    }

    let matched: Vec<DocumentSection> = sections
        .iter()
        .filter(|s| {
            let lower = s.text.to_ascii_lowercase();
            terms.iter().all(|t| lower.contains(t))
        })
        .cloned()
        .collect();

    DocumentAnswer {
        abstained: matched.is_empty(),
        matched_sections: matched,
    }
}

/// Generates a validated Markdown report (`MM-08`).
pub fn generate_validated_markdown_report(
    title: &str,
    sections: &[(&str, &str)],
) -> Result<String, ContractError> {
    if title.trim().is_empty() || sections.is_empty() {
        return Err(ContractError::InvalidState(
            "markdown report requires non-empty title and >= 1 section".into(),
        ));
    }
    let mut out = format!("# {}\n", title.trim());
    for (heading, body) in sections {
        if heading.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "markdown section heading cannot be empty".into(),
            ));
        }
        out.push_str(&format!("\n## {}\n\n{}\n", heading.trim(), body.trim()));
    }
    Ok(out)
}

fn csv_escape(cell: &str) -> String {
    if cell.contains(',') || cell.contains('"') || cell.contains('\n') {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

/// Generates RFC 4180 CSV enforcing uniform column counts (`MM-08`).
pub fn generate_validated_csv(
    headers: &[&str],
    rows: &[Vec<String>],
) -> Result<String, ContractError> {
    if headers.is_empty() {
        return Err(ContractError::InvalidState("CSV requires >= 1 header".into()));
    }
    let width = headers.len();
    let mut out = headers
        .iter()
        .map(|h| csv_escape(h))
        .collect::<Vec<_>>()
        .join(",");
    out.push('\n');

    for (idx, row) in rows.iter().enumerate() {
        if row.len() != width {
            return Err(ContractError::InvalidState(format!(
                "CSV row {idx} has {} column(s), expected {width}",
                row.len()
            )));
        }
        out.push_str(
            &row.iter()
                .map(|c| csv_escape(c))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push('\n');
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpreadsheetColumnStats {
    pub column: String,
    pub count: usize,
    pub invalid_cells: usize,
    pub sum_cents: i64,
    pub min_cents: i64,
    pub max_cents: i64,
}

fn parse_fixed_cents(raw: &str) -> Option<i64> {
    let trimmed = raw.trim().trim_start_matches('$');
    if trimmed.is_empty() {
        return None;
    }
    let (neg, unsigned) = if let Some(rest) = trimmed.strip_prefix('-') {
        (true, rest)
    } else {
        (false, trimmed)
    };
    let (whole_s, frac_s) = match unsigned.split_once('.') {
        Some((w, f)) => (w, f),
        None => (unsigned, ""),
    };
    let whole: i64 = whole_s.parse().ok()?;
    let mut frac_chars = frac_s.chars();
    let d1 = frac_chars.next().unwrap_or('0');
    let d2 = frac_chars.next().unwrap_or('0');
    if frac_chars.next().is_some() || !d1.is_ascii_digit() || !d2.is_ascii_digit() {
        return None;
    }
    let cents_part = (d1 as i64 - '0' as i64) * 10 + (d2 as i64 - '0' as i64);
    let total = whole.checked_mul(100)?.checked_add(cents_part)?;
    Some(if neg { -total } else { total })
}

/// Deterministic CSV fixed-point column analyzer (`MM-09`).
pub fn analyze_csv_numeric_column(
    csv_raw: &str,
    column_name: &str,
) -> Result<SpreadsheetColumnStats, ContractError> {
    let mut lines = csv_raw.lines().filter(|l| !l.trim().is_empty());
    let header_line = lines
        .next()
        .ok_or_else(|| ContractError::InvalidState("empty CSV".into()))?;
    let headers: Vec<&str> = header_line.split(',').map(str::trim).collect();
    let col_idx = headers
        .iter()
        .position(|&h| h == column_name)
        .ok_or_else(|| ContractError::NotFound(format!("CSV column '{column_name}'")))?;

    let mut count = 0usize;
    let mut invalid_cells = 0usize;
    let mut sum_cents = 0i64;
    let mut min_cents = i64::MAX;
    let mut max_cents = i64::MIN;

    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() != headers.len() {
            invalid_cells += 1;
            continue;
        }
        match parse_fixed_cents(cells[col_idx]) {
            Some(v) => {
                count += 1;
                sum_cents = sum_cents.saturating_add(v);
                min_cents = min_cents.min(v);
                max_cents = max_cents.max(v);
            }
            None => invalid_cells += 1,
        }
    }

    if count == 0 {
        return Err(ContractError::InvalidState(format!(
            "no valid numeric values found in column '{column_name}'"
        )));
    }

    Ok(SpreadsheetColumnStats {
        column: column_name.into(),
        count,
        invalid_cells,
        sum_cents,
        min_cents,
        max_cents,
    })
}

/// Privacy-preserving defaults (`MM-01..03`, `MM-05`): voice, wake-word, ambient audio retention,
/// and background screen surveillance are ALL disabled by default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct MediaConsentConfig {
    pub voice_enabled: bool,
    pub wake_word_enabled: bool,
    pub ambient_audio_retention: bool,
    pub background_screen_capture: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VoiceTurnController {
    pub consent: MediaConsentConfig,
    pub recording_indicator_visible: bool,
    pub active_turn_id: Option<String>,
}

impl VoiceTurnController {
    pub fn start_turn(&mut self, turn_id: &str) -> Result<(), ContractError> {
        if !self.consent.voice_enabled {
            return Err(ContractError::PolicyDenied {
                reason: "conversational voice is opt-in and currently disabled".into(),
            });
        }
        if self.consent.ambient_audio_retention || self.consent.background_screen_capture {
            return Err(ContractError::PolicyDenied {
                reason: "ambient audio retention and background screen surveillance are forbidden"
                    .into(),
            });
        }
        self.recording_indicator_visible = true;
        self.active_turn_id = Some(turn_id.to_string());
        Ok(())
    }

    /// Owner interruption cancels ONLY the active voice response turn (`MM-02`) without
    /// implicitly cancelling any durable controller tasks.
    pub fn interrupt_active_turn(&mut self) -> Option<String> {
        self.recording_indicator_visible = false;
        self.active_turn_id.take()
    }
}

// ============================================================================
// DEF-004: Bounded Pure-Rust PDF, DOCX & XLSX Document Ingestion (`MM-06`)
// ============================================================================

/// Reads and parses a bounded local document (`.pdf`, `.docx`, `.xlsx`, `.md`, `.txt`, `.csv`)
/// enforcing `max_bytes` BEFORE reading file contents into memory (`DEF-004`, `MM-06`).
pub fn parse_bounded_document_file(
    path: &std::path::Path,
    max_bytes: usize,
) -> Result<Vec<DocumentSection>, ContractError> {
    let meta = std::fs::metadata(path)
        .map_err(|e| ContractError::Storage(format!("stat document '{}': {e}", path.display())))?;
    if meta.len() == 0 || meta.len() > max_bytes as u64 {
        return Err(ContractError::InvalidState(format!(
            "document size {} exceeds bounded limit 1..={max_bytes} bytes",
            meta.len()
        )));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| ContractError::Storage(format!("read document '{}': {e}", path.display())))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "pdf" => parse_bounded_pdf_bytes(&bytes, max_bytes),
        "docx" => parse_bounded_docx_bytes(&bytes, max_bytes),
        "xlsx" => parse_bounded_xlsx_bytes(&bytes, max_bytes),
        _ => {
            let text = String::from_utf8(bytes)
                .map_err(|e| ContractError::InvalidState(format!("invalid UTF-8 text: {e}")))?;
            parse_bounded_text_document(&text, max_bytes)
        }
    }
}

/// Pure-Rust bounded PDF text-stream extractor (`DEF-004`, `MM-06`).
/// Page provenance follows the physical page tree (`/Catalog` -> `/Pages` -> `/Kids`,
/// in order, including nested page-tree nodes and `/Contents` arrays), so one
/// `page N` section is emitted per physical page even when a page holds several
/// `BT ... ET` text objects or several content streams (DOT-QA-007). Content
/// streams are decoded when uncompressed or `FlateDecode`-compressed (DOT-QA-008)
/// with a pure-Rust bounded inflate; other filters fail closed instead of silently
/// dropping text. PDFs without a resolvable page tree fall back to the legacy
/// `BT ... ET` scan so stream-only documents keep working.
pub fn parse_bounded_pdf_bytes(
    bytes: &[u8],
    max_bytes: usize,
) -> Result<Vec<DocumentSection>, ContractError> {
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err(ContractError::InvalidState(format!(
            "pdf size {} exceeds limit {max_bytes}",
            bytes.len()
        )));
    }
    if !bytes.starts_with(b"%PDF-") {
        return Err(ContractError::InvalidState(
            "invalid PDF magic header (expected %PDF-)".into(),
        ));
    }
    if find_subslice(bytes, b"/Encrypt").is_some() {
        return Err(ContractError::InvalidState(
            "encrypted PDF is unsupported (no extractable text without decryption)".into(),
        ));
    }

    let objects = parse_pdf_objects(bytes)?;
    if let Some(pages) = pdf_page_tree_order(bytes, &objects) {
        let mut sections = Vec::new();
        let mut total_decompressed = 0usize;
        for (idx, page) in pages.iter().enumerate() {
            let text = extract_pdf_page_text(page, &objects, max_bytes, &mut total_decompressed)?;
            if !text.trim().is_empty() {
                sections.push(DocumentSection {
                    page_or_section: format!("page {}", idx + 1),
                    text,
                });
            }
        }
        if sections.is_empty() {
            return Err(ContractError::InvalidState(
                "no extractable PDF text streams found (encrypted or image-only PDFs require OCR)"
                    .into(),
            ));
        }
        return Ok(sections);
    }

    // Legacy fallback: no resolvable page tree; scan BT ... ET blocks in file order.
    let raw = String::from_utf8_lossy(bytes);
    let mut sections = Vec::new();
    let mut page_num = 0usize;
    let mut cursor = 0usize;
    while let Some(bt_rel) = raw[cursor..].find("BT") {
        let bt_start = cursor + bt_rel + 2;
        let Some(et_rel) = raw[bt_start..].find("ET") else {
            break;
        };
        let block = &raw[bt_start..bt_start + et_rel];
        let extracted = extract_pdf_literal_strings(block);
        if !extracted.trim().is_empty() {
            page_num += 1;
            sections.push(DocumentSection {
                page_or_section: format!("page {page_num}"),
                text: extracted,
            });
        }
        cursor = bt_start + et_rel + 2;
    }

    if sections.is_empty() {
        return Err(ContractError::InvalidState(
            "no extractable uncompressed PDF text streams found (encrypted or image-only PDFs require OCR)"
                .into(),
        ));
    }
    Ok(sections)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

/// One indirect PDF object: dictionary bytes plus decoded-able raw stream bytes.
struct PdfObject {
    number: u32,
    dict: Vec<u8>,
    stream: Option<Vec<u8>>,
}

const MAX_PDF_OBJECTS: usize = 4096;
const MAX_PDF_PAGES: usize = 1024;

/// Scans `N G obj ... endobj` records. Stream bytes are sliced with `/Length` when
/// it parses and fits, otherwise up to `endstream`, so binary (Flate) streams are
/// never corrupted by lossy UTF-8 conversion.
fn parse_pdf_objects(bytes: &[u8]) -> Result<Vec<PdfObject>, ContractError> {
    let mut objects = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let Some(start) = find_object_header(bytes, pos) else {
            break;
        };
        let (number, header_end) = start;
        if objects.len() >= MAX_PDF_OBJECTS {
            return Err(ContractError::InvalidState(format!(
                "pdf object limit exceeded (> {MAX_PDF_OBJECTS} objects)"
            )));
        }
        let Some(end_rel) = find_subslice(&bytes[header_end..], b"endobj") else {
            break;
        };
        let body_end = header_end + end_rel;
        let body = &bytes[header_end..body_end];
        let dict_end = find_subslice(body, b"stream")
            .unwrap_or(body.len())
            .min(body.len());
        let dict = body[..dict_end].to_vec();
        let stream = match find_subslice(body, b"stream") {
            Some(s_off) => {
                let mut data_start = s_off + b"stream".len();
                if body[data_start..].starts_with(b"\r\n") {
                    data_start += 2;
                } else if body[data_start..].starts_with(b"\n") || body[data_start..].starts_with(b"\r") {
                    data_start += 1;
                }
                let data_end = match pdf_dict_length(&dict) {
                    Some(len) if data_start.saturating_add(len) <= body.len() => {
                        data_start + len
                    }
                    _ => find_subslice(&body[data_start..], b"endstream")
                        .map(|e| data_start + e)
                        .unwrap_or(body.len()),
                };
                // Trim a single trailing EOL before endstream when /Length was absent.
                let mut end = data_end;
                if end > data_start && body[end - 1] == b'\n' {
                    end -= 1;
                    if end > data_start && body[end - 1] == b'\r' {
                        end -= 1;
                    }
                }
                Some(body[data_start..end].to_vec())
            }
            None => None,
        };
        objects.push(PdfObject { number, dict, stream });
        pos = body_end + b"endobj".len();
    }
    Ok(objects)
}

fn find_object_header(bytes: &[u8], from: usize) -> Option<(u32, usize)> {
    let mut i = from;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let num_start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let num: u32 = std::str::from_utf8(&bytes[num_start..i]).ok()?.parse().ok()?;
            let mut j = i;
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            let gen_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if gen_start == j {
                continue;
            }
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            if bytes[j..].starts_with(b"obj")
                && (j + 3 >= bytes.len() || matches!(bytes[j + 3], b' ' | b'\t' | b'\r' | b'\n'))
            {
                return Some((num, j + 3));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    None
}

fn pdf_dict_length(dict: &[u8]) -> Option<usize> {
    let off = find_subslice(dict, b"/Length")?;
    let mut i = off + b"/Length".len();
    while i < dict.len() && (dict[i] == b' ' || dict[i] == b'\t') {
        i += 1;
    }
    // Indirect length (`/Length 12 0 R`) is not resolved here; caller falls back to endstream.
    if i < dict.len() && dict[i].is_ascii_digit() {
        let start = i;
        while i < dict.len() && dict[i].is_ascii_digit() {
            i += 1;
        }
        // Only accept a direct integer (next non-space byte must not start a reference).
        let mut j = i;
        while j < dict.len() && (dict[j] == b' ' || dict[j] == b'\t') {
            j += 1;
        }
        if j < dict.len() && dict[j].is_ascii_digit() {
            return None;
        }
        std::str::from_utf8(&dict[start..i]).ok()?.parse().ok()
    } else {
        None
    }
}

fn pdf_object_by_number<'a>(objects: &'a [PdfObject], number: u32) -> Option<&'a PdfObject> {
    objects.iter().find(|o| o.number == number)
}

/// True when a dictionary carries `/Type /<name>` (exact name: `/Page` must not
/// match `/Pages`).
fn dict_has_type(dict: &[u8], name: &str) -> bool {
    let needle = format!("/Type /{name}");
    let mut from = 0usize;
    while let Some(off) = find_subslice(&dict[from..], needle.as_bytes()) {
        let after = from + off + needle.len();
        if after >= dict.len() || !dict[after].is_ascii_alphanumeric() {
            return true;
        }
        from = after;
    }
    false
}

/// Parses an indirect reference `N G R` at `pos` (after optional whitespace).
fn parse_pdf_ref(bytes: &[u8], mut pos: usize) -> Option<(u32, usize)> {
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    if start == pos {
        return None;
    }
    let number: u32 = std::str::from_utf8(&bytes[start..pos]).ok()?.parse().ok()?;
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let gen_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    if gen_start == pos {
        return None;
    }
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if pos < bytes.len() && bytes[pos] == b'R' {
        Some((number, pos + 1))
    } else {
        None
    }
}

/// Resolves `/Catalog` -> `/Pages` and flattens `/Kids` in document order.
/// Returns `None` when no usable page tree exists (caller falls back to the legacy scan).
fn pdf_page_tree_order(doc: &[u8], objects: &[PdfObject]) -> Option<Vec<u32>> {
    let root = parse_pdf_ref(doc, find_subslice(doc, b"/Root")? + b"/Root".len())
        .map(|(n, _)| n)
        .or_else(|| {
            objects.iter().find(|o| dict_has_type(&o.dict, "Catalog")).map(|o| o.number)
        })?;
    let catalog = pdf_object_by_number(objects, root)?;
    let pages_num = parse_pdf_ref(&catalog.dict, find_subslice(&catalog.dict, b"/Pages")? + b"/Pages".len())
        .map(|(n, _)| n)?;
    let mut pages = Vec::new();
    let mut visited = std::collections::BTreeSet::new();
    flatten_pdf_page_node(objects, pages_num, &mut pages, &mut visited, 0)?;
    if pages.is_empty() {
        None
    } else {
        Some(pages)
    }
}

fn flatten_pdf_page_node(
    objects: &[PdfObject],
    node_num: u32,
    pages: &mut Vec<u32>,
    visited: &mut std::collections::BTreeSet<u32>,
    depth: usize,
) -> Option<()> {
    if depth > 32 || pages.len() >= MAX_PDF_PAGES || !visited.insert(node_num) {
        return None;
    }
    let node = pdf_object_by_number(objects, node_num)?;
    let dict = &node.dict;
    if dict_has_type(dict, "Page") {
        pages.push(node_num);
        return Some(());
    }
    let kids_off = find_subslice(dict, b"/Kids")? + b"/Kids".len();
    let mut i = kids_off;
    while i < dict.len() && dict[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= dict.len() || dict[i] != b'[' {
        return None;
    }
    i += 1;
    let mut any = false;
    while i < dict.len() && dict[i] != b']' {
        match parse_pdf_ref(dict, i) {
            Some((kid, next)) => {
                flatten_pdf_page_node(objects, kid, pages, visited, depth + 1)?;
                any = true;
                i = next;
            }
            None => {
                i += 1;
            }
        }
    }
    if any { Some(()) } else { None }
}

/// Extracts the text of one physical page: resolves `/Contents` (single ref or
/// array, in order), decodes each stream, and joins literal/hex strings.
fn extract_pdf_page_text(
    page_num: &u32,
    objects: &[PdfObject],
    max_bytes: usize,
    total_decompressed: &mut usize,
) -> Result<String, ContractError> {
    let page = pdf_object_by_number(objects, *page_num)
        .ok_or_else(|| ContractError::InvalidState(format!("pdf page object {page_num} missing")))?;
    let contents_off = match find_subslice(&page.dict, b"/Contents") {
        Some(off) => off + b"/Contents".len(),
        None => return Ok(String::new()),
    };
    let mut refs = Vec::new();
    let mut i = contents_off;
    while i < page.dict.len() && page.dict[i].is_ascii_whitespace() {
        i += 1;
    }
    if i < page.dict.len() && page.dict[i] == b'[' {
        i += 1;
        while i < page.dict.len() && page.dict[i] != b']' {
            match parse_pdf_ref(&page.dict, i) {
                Some((n, next)) => {
                    refs.push(n);
                    i = next;
                }
                None => i += 1,
            }
        }
    } else if let Some((n, _)) = parse_pdf_ref(&page.dict, i) {
        refs.push(n);
    }
    let mut parts = Vec::new();
    for r in refs {
        let obj = pdf_object_by_number(objects, r)
            .ok_or_else(|| ContractError::InvalidState(format!("pdf content stream {r} missing")))?;
        let Some(raw_stream) = &obj.stream else {
            continue;
        };
        let decoded = decode_pdf_stream(&obj.dict, raw_stream, max_bytes, total_decompressed)?;
        let text = String::from_utf8_lossy(&decoded);
        let extracted = extract_pdf_literal_strings(&text);
        if !extracted.trim().is_empty() {
            parts.push(extracted);
        }
    }
    Ok(parts.join(" "))
}

/// Decodes one content stream: raw bytes, or `FlateDecode` (single filter, no
/// `DecodeParms`). Any other filter fails closed instead of silently dropping text.
fn decode_pdf_stream(
    dict: &[u8],
    raw: &[u8],
    max_bytes: usize,
    total_decompressed: &mut usize,
) -> Result<Vec<u8>, ContractError> {
    let Some(filter_off) = find_subslice(dict, b"/Filter") else {
        return Ok(raw.to_vec());
    };
    let mut i = filter_off + b"/Filter".len();
    while i < dict.len() && dict[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut filters = Vec::new();
    if i < dict.len() && dict[i] == b'[' {
        i += 1;
        while i < dict.len() && dict[i] != b']' {
            if dict[i] == b'/' {
                let start = i + 1;
                let mut j = start;
                while j < dict.len()
                    && (dict[j].is_ascii_alphanumeric() || dict[j] == b'_')
                {
                    j += 1;
                }
                filters.push(dict[start..j].to_vec());
                i = j;
            } else {
                i += 1;
            }
        }
    } else if i < dict.len() && dict[i] == b'/' {
        let start = i + 1;
        let mut j = start;
        while j < dict.len() && (dict[j].is_ascii_alphanumeric() || dict[j] == b'_') {
            j += 1;
        }
        filters.push(dict[start..j].to_vec());
    }
    if find_subslice(dict, b"/DecodeParms").is_some() {
        return Err(ContractError::InvalidState(
            "unsupported PDF stream DecodeParms (predictor parameters not implemented)".into(),
        ));
    }
    match filters.as_slice() {
        [] => Ok(raw.to_vec()),
        [f] if f == b"FlateDecode" => {
            let out = inflate_zlib_bounded(raw, max_bytes)?;
            *total_decompressed = total_decompressed.saturating_add(out.len());
            if *total_decompressed > max_bytes.saturating_mul(4) {
                return Err(ContractError::PolicyDenied {
                    reason: format!(
                        "pdf decompressed total exceeds {} bytes",
                        max_bytes.saturating_mul(4)
                    ),
                });
            }
            Ok(out)
        }
        [f] => Err(ContractError::InvalidState(format!(
            "unsupported PDF stream filter '{}' (only FlateDecode is supported)",
            String::from_utf8_lossy(f)
        ))),
        _ => Err(ContractError::InvalidState(
            "unsupported PDF stream filter chain (only a single FlateDecode is supported)".into(),
        )),
    }
}

/// Bounded zlib (RFC 1950) inflate in pure Rust: 2-byte header, raw DEFLATE
/// (RFC 1951) body, Adler-32 trailer ignored. Output is capped at `4 * max_bytes`
/// so a zip-bomb-style stream cannot exhaust memory.
fn inflate_zlib_bounded(data: &[u8], max_bytes: usize) -> Result<Vec<u8>, ContractError> {
    let max_out = max_bytes.saturating_mul(4).max(1);
    let deflate = if data.len() >= 2 && data[0] & 0x0f == 8 {
        // zlib header: CMF/FLG; reject a bad header checksum instead of guessing.
        if (u16::from(data[0]) * 256 + u16::from(data[1])) % 31 != 0 {
            return Err(ContractError::InvalidState(
                "invalid zlib header checksum in Flate stream".into(),
            ));
        }
        if data[1] & 0x20 != 0 {
            return Err(ContractError::InvalidState(
                "preset-dictionary Flate stream is unsupported".into(),
            ));
        }
        &data[2..]
    } else {
        data
    };
    inflate_deflate_bounded(deflate, max_out)
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_cnt: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, bit_buf: 0, bit_cnt: 0 }
    }

    fn bits(&mut self, count: u32) -> Result<u32, ContractError> {
        let mut value = 0u32;
        for i in 0..count {
            if self.bit_cnt == 0 {
                let byte = *self.data.get(self.pos).ok_or_else(|| {
                    ContractError::InvalidState("truncated Flate stream".into())
                })?;
                self.pos += 1;
                self.bit_buf = u32::from(byte);
                self.bit_cnt = 8;
            }
            let bit = self.bit_buf & 1;
            self.bit_buf >>= 1;
            self.bit_cnt -= 1;
            value |= bit << i;
        }
        Ok(value)
    }

    fn align_byte(&mut self) {
        self.bit_buf = 0;
        self.bit_cnt = 0;
    }
}

/// Canonical Huffman decoder built from code lengths (RFC 1951 §3.2.2).
/// `symbols` holds all symbols ordered by (code length, symbol value); `counts`
/// counts codes per length.
struct Huffman {
    symbols: Vec<u16>,
    counts: [u32; 16],
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Self, ContractError> {
        let mut counts = [0u32; 16];
        for &len in lengths {
            if len > 15 {
                return Err(ContractError::InvalidState(
                    "invalid Huffman code length in Flate stream".into(),
                ));
            }
            counts[len as usize] += 1;
        }
        counts[0] = 0;
        let mut ordered: Vec<(u8, u16)> = lengths
            .iter()
            .enumerate()
            .filter(|(_, &l)| l > 0)
            .map(|(s, &l)| (l, s as u16))
            .collect();
        ordered.sort();
        let symbols: Vec<u16> = ordered.into_iter().map(|(_, s)| s).collect();
        Ok(Self { symbols, counts })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<usize, ContractError> {
        let mut code: i64 = 0;
        let mut first: i64 = 0;
        let mut index: i64 = 0;
        for len in 1..16 {
            let bit = reader.bits(1)? as i64;
            code |= bit;
            let count = self.counts[len] as i64;
            if code - first < count {
                let ordinal = (index + (code - first)) as usize;
                return self
                    .symbols
                    .get(ordinal)
                    .map(|s| *s as usize)
                    .ok_or_else(|| {
                        ContractError::InvalidState(
                            "invalid Huffman code in Flate stream".into(),
                        )
                    });
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(ContractError::InvalidState(
            "invalid Huffman code in Flate stream".into(),
        ))
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn inflate_deflate_bounded(data: &[u8], max_out: usize) -> Result<Vec<u8>, ContractError> {
    let mut reader = BitReader::new(data);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let bfinal = reader.bits(1)?;
        let btype = reader.bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                if reader.pos + 4 > data.len() {
                    return Err(ContractError::InvalidState(
                        "truncated stored Flate block".into(),
                    ));
                }
                let len = u16::from_le_bytes([data[reader.pos], data[reader.pos + 1]]) as usize;
                let nlen = u16::from_le_bytes([data[reader.pos + 2], data[reader.pos + 3]]) as usize;
                if len != (!nlen & 0xffff) {
                    return Err(ContractError::InvalidState(
                        "stored Flate block length check failed".into(),
                    ));
                }
                reader.pos += 4;
                if reader.pos + len > data.len() || out.len() + len > max_out {
                    return Err(ContractError::InvalidState(
                        "stored Flate block exceeds bounds".into(),
                    ));
                }
                out.extend_from_slice(&data[reader.pos..reader.pos + len]);
                reader.pos += len;
            }
            1 => {
                let mut lit_lengths = [0u8; 288];
                for (i, l) in lit_lengths.iter_mut().enumerate() {
                    *l = match i {
                        0..=143 => 8,
                        144..=255 => 9,
                        256..=279 => 7,
                        _ => 8,
                    };
                }
                let lit = Huffman::new(&lit_lengths)?;
                let dist_lengths = [5u8; 30];
                let dist = Huffman::new(&dist_lengths)?;
                inflate_block(&mut reader, &mut out, &lit, &dist, max_out)?;
            }
            2 => {
                let hlit = reader.bits(5)? as usize + 257;
                let hdist = reader.bits(5)? as usize + 1;
                let hclen = reader.bits(4)? as usize + 4;
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut cl_lengths = [0u8; 19];
                for k in 0..hclen {
                    cl_lengths[ORDER[k]] = reader.bits(3)? as u8;
                }
                let cl = Huffman::new(&cl_lengths)?;
                let total = hlit + hdist;
                let mut lengths = vec![0u8; total];
                let mut idx = 0usize;
                while idx < total {
                    let sym = cl.decode(&mut reader)?;
                    match sym {
                        0..=15 => {
                            lengths[idx] = sym as u8;
                            idx += 1;
                        }
                        16 => {
                            if idx == 0 {
                                return Err(ContractError::InvalidState(
                                    "Flate repeat with no previous length".into(),
                                ));
                            }
                            let prev = lengths[idx - 1];
                            let repeat = reader.bits(2)? as usize + 3;
                            if idx + repeat > total {
                                return Err(ContractError::InvalidState(
                                    "Flate length repeat overflows table".into(),
                                ));
                            }
                            for _ in 0..repeat {
                                lengths[idx] = prev;
                                idx += 1;
                            }
                        }
                        17 => {
                            let repeat = reader.bits(3)? as usize + 3;
                            if idx + repeat > total {
                                return Err(ContractError::InvalidState(
                                    "Flate zero repeat overflows table".into(),
                                ));
                            }
                            idx += repeat;
                        }
                        18 => {
                            let repeat = reader.bits(7)? as usize + 11;
                            if idx + repeat > total {
                                return Err(ContractError::InvalidState(
                                    "Flate zero repeat overflows table".into(),
                                ));
                            }
                            idx += repeat;
                        }
                        _ => {
                            return Err(ContractError::InvalidState(
                                "invalid Flate code-length symbol".into(),
                            ));
                        }
                    }
                }
                let lit = Huffman::new(&lengths[..hlit])?;
                let dist = Huffman::new(&lengths[hlit..])?;
                inflate_block(&mut reader, &mut out, &lit, &dist, max_out)?;
            }
            _ => {
                return Err(ContractError::InvalidState(
                    "invalid Flate block type".into(),
                ));
            }
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

fn inflate_block(
    reader: &mut BitReader<'_>,
    out: &mut Vec<u8>,
    lit: &Huffman,
    dist: &Huffman,
    max_out: usize,
) -> Result<(), ContractError> {
    loop {
        let sym = lit.decode(reader)?;
        if sym == 256 {
            return Ok(());
        }
        if sym < 256 {
            if out.len() + 1 > max_out {
                return Err(ContractError::PolicyDenied {
                    reason: "pdf decompressed output exceeds bounded limit".into(),
                });
            }
            out.push(sym as u8);
        } else if sym <= 285 {
            let li = sym - 257;
            let length = LENGTH_BASE[li] as usize
                + reader.bits(LENGTH_EXTRA[li])? as usize;
            let dsym = dist.decode(reader)?;
            if dsym >= 30 {
                return Err(ContractError::InvalidState(
                    "invalid Flate distance symbol".into(),
                ));
            }
            let distance = DIST_BASE[dsym] as usize
                + reader.bits(DIST_EXTRA[dsym])? as usize;
            if distance == 0 || distance > out.len() {
                return Err(ContractError::InvalidState(
                    "invalid Flate back-reference distance".into(),
                ));
            }
            if out.len() + length > max_out {
                return Err(ContractError::PolicyDenied {
                    reason: "pdf decompressed output exceeds bounded limit".into(),
                });
            }
            let start = out.len() - distance;
            for k in 0..length {
                let b = out[start + k];
                out.push(b);
            }
        } else {
            return Err(ContractError::InvalidState(
                "invalid Flate literal/length symbol".into(),
            ));
        }
    }
}

fn extract_pdf_literal_strings(block: &str) -> String {
    let mut out = Vec::new();
    let chars: Vec<char> = block.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '(' {
            i += 1;
            let mut s = String::new();
            let mut depth = 1usize;
            while i < chars.len() && depth > 0 {
                match chars[i] {
                    '\\' if i + 1 < chars.len() => {
                        i += 1;
                        match chars[i] {
                            'n' => s.push('\n'),
                            'r' => s.push('\r'),
                            't' => s.push('\t'),
                            '0'..='7' => {
                                // Octal escape: up to 3 octal digits.
                                let mut val: u32 = chars[i].to_digit(8).unwrap_or(0);
                                let mut digits = 1;
                                while digits < 3
                                    && i + 1 < chars.len()
                                    && chars[i + 1].is_digit(8)
                                {
                                    i += 1;
                                    val = val * 8 + chars[i].to_digit(8).unwrap_or(0);
                                    digits += 1;
                                }
                                if let Some(c) = char::from_u32(val) {
                                    s.push(c);
                                }
                            }
                            c => s.push(c),
                        }
                    }
                    '(' => {
                        depth += 1;
                        s.push('(');
                    }
                    ')' => {
                        depth -= 1;
                        if depth > 0 {
                            s.push(')');
                        }
                    }
                    c => s.push(c),
                }
                i += 1;
            }
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        } else if chars[i] == '<' && i + 1 < chars.len() && chars[i + 1] != '<' {
            // Hex string <48656C6C6F>: even hex digits (whitespace ignored).
            let mut hex = String::new();
            let mut j = i + 1;
            let mut valid = true;
            let mut closed = false;
            while j < chars.len() {
                match chars[j] {
                    '>' => {
                        closed = true;
                        break;
                    }
                    c if c.is_ascii_hexdigit() || c.is_whitespace() => {
                        if !c.is_whitespace() {
                            hex.push(c);
                        }
                    }
                    _ => {
                        valid = false;
                        break;
                    }
                }
                j += 1;
            }
            if valid && closed && !hex.is_empty() && hex.len() % 2 == 0 {
                let bytes: Vec<u8> = hex
                    .as_bytes()
                    .chunks(2)
                    .map(|pair| {
                        let hi = (pair[0] as char).to_digit(16).unwrap_or(0) as u8;
                        let lo = (pair[1] as char).to_digit(16).unwrap_or(0) as u8;
                        (hi << 4) | lo
                    })
                    .collect();
                let decoded = String::from_utf8_lossy(&bytes);
                let trimmed = decoded.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
                i = j + 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out.join(" ")
}

/// Walks a bounded ZIP archive (PK\x03\x04 local headers) enforcing anti-zip-bomb caps and
/// rejecting path-traversal entry names (`..` or leading `/`). Supports stored (`method=0`)
/// entries in pure Rust.
fn extract_bounded_zip_entries(
    bytes: &[u8],
    max_bytes: usize,
) -> Result<std::collections::BTreeMap<String, Vec<u8>>, ContractError> {
    if bytes.len() < 30 || bytes.len() > max_bytes {
        return Err(ContractError::InvalidState(format!(
            "OOXML archive size {} outside 30..={max_bytes} bytes",
            bytes.len()
        )));
    }
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err(ContractError::InvalidState(
            "invalid OOXML ZIP magic header (expected PK\\x03\\x04)".into(),
        ));
    }

    let max_uncompressed_total = max_bytes.saturating_mul(4);
    let max_entries = 128usize;
    let mut entries = std::collections::BTreeMap::new();
    let mut total_uncompressed = 0usize;
    let mut pos = 0usize;

    while pos + 30 <= bytes.len() && &bytes[pos..pos + 4] == b"PK\x03\x04" {
        if entries.len() >= max_entries {
            return Err(ContractError::PolicyDenied {
                reason: format!("zip_entry_limit_exceeded (> {max_entries} entries)"),
            });
        }
        let method = u16::from_le_bytes([bytes[pos + 8], bytes[pos + 9]]);
        let comp_size = u32::from_le_bytes([
            bytes[pos + 18],
            bytes[pos + 19],
            bytes[pos + 20],
            bytes[pos + 21],
        ]) as usize;
        let uncomp_size = u32::from_le_bytes([
            bytes[pos + 22],
            bytes[pos + 23],
            bytes[pos + 24],
            bytes[pos + 25],
        ]) as usize;
        let name_len = u16::from_le_bytes([bytes[pos + 26], bytes[pos + 27]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;

        let name_start = pos + 30;
        let name_end = name_start + name_len;
        let data_start = name_end + extra_len;
        let data_end = data_start.saturating_add(comp_size);
        if data_end > bytes.len() {
            return Err(ContractError::InvalidState("truncated ZIP entry".into()));
        }

        let name = String::from_utf8_lossy(&bytes[name_start..name_end]).to_string();
        if name.starts_with('/') || name.contains("..") || name.contains('\\') {
            return Err(ContractError::PolicyDenied {
                reason: format!("zip_path_traversal_denied: '{name}'"),
            });
        }

        total_uncompressed = total_uncompressed.saturating_add(uncomp_size);
        if total_uncompressed > max_uncompressed_total {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "zip_bomb_uncompressed_limit_exceeded: {total_uncompressed} > {max_uncompressed_total}"
                ),
            });
        }

        if method == 0 {
            entries.insert(name, bytes[data_start..data_end].to_vec());
        } else {
            return Err(ContractError::InvalidState(format!(
                "unsupported ZIP compression method {method} in pure-Rust bounded parser (stored method=0 supported offline)"
            )));
        }
        pos = data_end;
    }

    Ok(entries)
}

fn extract_xml_tag_texts(xml: &str, tag: &str) -> Vec<String> {
    let open_prefix = format!("<{tag}");
    let close_tag = format!("</{tag}>");
    let mut results = Vec::new();
    let mut cursor = 0usize;
    while let Some(start_rel) = xml[cursor..].find(&open_prefix) {
        let tag_start = cursor + start_rel;
        let Some(gt_rel) = xml[tag_start..].find('>') else {
            break;
        };
        let content_start = tag_start + gt_rel + 1;
        // Skip self-closing tags like <w:t/>
        if xml[tag_start..content_start].ends_with("/>") {
            cursor = content_start;
            continue;
        }
        let Some(end_rel) = xml[content_start..].find(&close_tag) else {
            break;
        };
        let text = xml[content_start..content_start + end_rel]
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"");
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            results.push(trimmed.to_string());
        }
        cursor = content_start + end_rel + close_tag.len();
    }
    results
}

/// Pure-Rust bounded DOCX extractor (`word/document.xml` paragraphs -> `section N`, `DEF-004`).
pub fn parse_bounded_docx_bytes(
    bytes: &[u8],
    max_bytes: usize,
) -> Result<Vec<DocumentSection>, ContractError> {
    let entries = extract_bounded_zip_entries(bytes, max_bytes)?;
    let doc_xml = entries
        .get("word/document.xml")
        .ok_or_else(|| ContractError::InvalidState("missing word/document.xml in DOCX".into()))?;
    let xml_str = String::from_utf8_lossy(doc_xml);
    let paragraphs = extract_xml_tag_texts(&xml_str, "w:p");
    let mut sections = Vec::new();
    for (idx, p_xml) in paragraphs.iter().enumerate() {
        let runs = extract_xml_tag_texts(p_xml, "w:t");
        let joined = runs.join(" ");
        if !joined.trim().is_empty() {
            sections.push(DocumentSection {
                page_or_section: format!("section {}", idx + 1),
                text: joined,
            });
        }
    }
    if sections.is_empty() {
        // Fallback: direct <w:t> scan if paragraphs were flat
        let runs = extract_xml_tag_texts(&xml_str, "w:t");
        if !runs.is_empty() {
            sections.push(DocumentSection {
                page_or_section: "section 1".into(),
                text: runs.join(" "),
            });
        }
    }
    if sections.is_empty() {
        return Err(ContractError::InvalidState("empty DOCX document".into()));
    }
    Ok(sections)
}

/// Pure-Rust bounded XLSX extractor (`xl/sharedStrings.xml` + `xl/worksheets/sheet*.xml`, `DEF-004`).
pub fn parse_bounded_xlsx_bytes(
    bytes: &[u8],
    max_bytes: usize,
) -> Result<Vec<DocumentSection>, ContractError> {
    let entries = extract_bounded_zip_entries(bytes, max_bytes)?;
    let shared_strings: Vec<String> = entries
        .get("xl/sharedStrings.xml")
        .map(|b| extract_xml_tag_texts(&String::from_utf8_lossy(b), "t"))
        .unwrap_or_default();

    let mut sections = Vec::new();
    let mut sheet_idx = 0usize;
    for (name, data) in &entries {
        if name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml") {
            sheet_idx += 1;
            let xml = String::from_utf8_lossy(data);
            let mut vals = extract_xml_tag_texts(&xml, "v");
            // Resolve numeric shared-string indices when present, keeping inline/numeric values too.
            let mut rendered = Vec::new();
            for v in vals.drain(..) {
                if let Ok(idx) = v.parse::<usize>() {
                    if let Some(s) = shared_strings.get(idx) {
                        rendered.push(s.clone());
                        continue;
                    }
                }
                rendered.push(v);
            }
            // Also include any inline <t> cells.
            rendered.extend(extract_xml_tag_texts(&xml, "t"));
            if !rendered.is_empty() {
                sections.push(DocumentSection {
                    page_or_section: format!("sheet {sheet_idx} ({name})"),
                    text: rendered.join(" | "),
                });
            }
        }
    }
    if sections.is_empty() {
        return Err(ContractError::InvalidState(
            "no extractable worksheets found in XLSX".into(),
        ));
    }
    Ok(sections)
}
