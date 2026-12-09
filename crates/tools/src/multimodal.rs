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

/// Pure-Rust bounded PDF text-stream extractor (`DEF-004`).
/// Validates `%PDF-` magic header and extracts literal text operators `(...) Tj` / `[...] TJ`
/// grouped by `BT ... ET` blocks into `page N` provenance sections.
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

    let raw = String::from_utf8_lossy(bytes);
    let mut sections = Vec::new();
    let mut page_num = 0usize;

    // Extract text inside each BT ... ET block; fall back to scanning entire PDF if no BT blocks.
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
