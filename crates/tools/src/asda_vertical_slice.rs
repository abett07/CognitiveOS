//! ASDA2 & ASDA4-ASDA6 — Bounded HTTP Research Fetcher, Deterministic Table-to-XLSX Skill,
//! and Isolated Lab Probe Vertical Slice.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

use crate::multimodal::parse_bounded_xlsx_bytes;

const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const DEF004_XLSX_MAX_BYTES: usize = 1_048_576;

// ============================================================================
// 1. Bounded HTTP/1.1 Research Fetcher (ASDA2)
// ============================================================================

/// Result of a bounded, unauthenticated HTTP/1.1 research fetch.
/// Always tagged `untrusted_content = true` so downstream planners treat it as untrusted data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundedHttpResponse {
    pub status_code: u16,
    pub body: String,
    pub body_sha256: String,
    pub bytes_read: usize,
    pub untrusted_content: bool,
}

/// Fetches UTF-8 text over HTTP/1.1 with strict connect/read/write timeouts and a hard
/// `max_bytes` body cap. Sends ZERO cookies, ZERO `Authorization` headers, and ZERO
/// personal credentials. Rejects redirects and non-200 responses fail-closed.
pub fn fetch_bounded_http_text(
    host: &str,
    port: u16,
    path: &str,
    max_bytes: usize,
    timeout_ms: u64,
) -> Result<BoundedHttpResponse, ContractError> {
    if host.trim().is_empty() {
        return Err(ContractError::InvalidState(
            "research fetch host must be non-empty".into(),
        ));
    }
    if !path.starts_with('/') {
        return Err(ContractError::InvalidState(
            "research fetch path must start with '/'".into(),
        ));
    }
    if host.contains('\r')
        || host.contains('\n')
        || path.contains('\r')
        || path.contains('\n')
    {
        return Err(ContractError::PolicyDenied {
            reason: "http_header_injection_denied".into(),
        });
    }
    if max_bytes == 0 {
        return Err(ContractError::InvalidState(
            "research fetch max_bytes must be > 0".into(),
        ));
    }
    if timeout_ms == 0 {
        return Err(ContractError::InvalidState(
            "research fetch timeout_ms must be > 0".into(),
        ));
    }

    let timeout = Duration::from_millis(timeout_ms);
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| ContractError::Storage(format!("resolve {host}:{port}: {e}")))?
        .next()
        .ok_or_else(|| {
            ContractError::Storage(format!("no socket addresses resolved for {host}:{port}"))
        })?;

    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| ContractError::Storage(format!("connect {addr}: {e}")))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| ContractError::Storage(format!("set_read_timeout: {e}")))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| ContractError::Storage(format!("set_write_timeout: {e}")))?;

    // Minimal unauthenticated request: ZERO cookies, ZERO Authorization, ZERO credentials.
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: CognitiveOS-ASDA-Research/1.0\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| ContractError::Storage(format!("write HTTP request: {e}")))?;
    stream
        .flush()
        .map_err(|e| ContractError::Storage(format!("flush HTTP request: {e}")))?;

    // Phase 1: Read bounded headers until "\r\n\r\n".
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = find_subsequence(&raw, b"\r\n\r\n") {
            break pos;
        }
        if raw.len() > MAX_HTTP_HEADER_BYTES {
            return Err(ContractError::PolicyDenied {
                reason: "research_response_headers_exceed_limit".into(),
            });
        }
        let n = stream
            .read(&mut chunk)
            .map_err(|e| ContractError::Storage(format!("read HTTP headers: {e}")))?;
        if n == 0 {
            return Err(ContractError::InvalidState(
                "unexpected EOF before end of HTTP headers".into(),
            ));
        }
        raw.extend_from_slice(&chunk[..n]);
    };

    let header_str = std::str::from_utf8(&raw[..header_end])
        .map_err(|e| ContractError::InvalidState(format!("invalid UTF-8 HTTP headers: {e}")))?;
    let status_code = parse_http_status_code(header_str)?;

    if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
        return Err(ContractError::PolicyDenied {
            reason: format!("research_http_redirect_denied:{status_code}"),
        });
    }
    if status_code != 200 {
        return Err(ContractError::InvalidState(format!(
            "research HTTP fetch returned non-200 status: {status_code}"
        )));
    }

    if let Some(content_length) = parse_content_length(header_str) {
        if content_length > max_bytes {
            return Err(ContractError::PolicyDenied {
                reason: "research_response_exceeds_max_bytes".into(),
            });
        }
    }

    // Phase 2: Read body strictly bounded to `max_bytes + 1`.
    let body_start = header_end + 4;
    let mut body_bytes = raw[body_start..].to_vec();
    if body_bytes.len() > max_bytes {
        return Err(ContractError::PolicyDenied {
            reason: "research_response_exceeds_max_bytes".into(),
        });
    }

    let remaining_cap = (max_bytes + 1).saturating_sub(body_bytes.len()) as u64;
    let mut limited = stream.take(remaining_cap);
    limited
        .read_to_end(&mut body_bytes)
        .map_err(|e| ContractError::Storage(format!("read HTTP body: {e}")))?;

    if body_bytes.len() > max_bytes {
        return Err(ContractError::PolicyDenied {
            reason: "research_response_exceeds_max_bytes".into(),
        });
    }

    let bytes_read = body_bytes.len();
    let body_sha256 = sha256_hex(&body_bytes);
    let body = String::from_utf8(body_bytes)
        .map_err(|e| ContractError::InvalidState(format!("invalid UTF-8 HTTP body: {e}")))?;

    Ok(BoundedHttpResponse {
        status_code,
        body,
        body_sha256,
        bytes_read,
        untrusted_content: true,
    })
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn parse_http_status_code(header_str: &str) -> Result<u16, ContractError> {
    let status_line = header_str
        .lines()
        .next()
        .ok_or_else(|| ContractError::InvalidState("empty HTTP status line".into()))?;
    let mut parts = status_line.split_whitespace();
    let version = parts
        .next()
        .ok_or_else(|| ContractError::InvalidState("missing HTTP version".into()))?;
    if !version.starts_with("HTTP/1.") {
        return Err(ContractError::InvalidState(format!(
            "unsupported HTTP response version '{version}'"
        )));
    }
    let code_str = parts
        .next()
        .ok_or_else(|| ContractError::InvalidState("missing HTTP status code".into()))?;
    code_str
        .parse::<u16>()
        .map_err(|e| ContractError::InvalidState(format!("invalid HTTP status code '{code_str}': {e}")))
}

fn parse_content_length(header_str: &str) -> Option<usize> {
    for line in header_str.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                if let Ok(len) = value.trim().parse::<usize>() {
                    return Some(len);
                }
            }
        }
    }
    None
}

// ============================================================================
// 2. Deterministic Table-to-XLSX Skill & DEF-004 Verification
// ============================================================================

/// Extracts a structured table from either a Markdown pipe table (`| Col1 | Col2 |`,
/// skipping separator rows like `|---|---|`) or RFC 4180 CSV text.
/// Fails closed on empty, malformed, or jagged tables.
pub fn extract_pipe_or_csv_table(report_text: &str) -> Result<Vec<Vec<String>>, ContractError> {
    if report_text.trim().is_empty() {
        return Err(ContractError::InvalidState(
            "cannot extract table from empty report text".into(),
        ));
    }

    // Prefer Markdown pipe table if pipe-delimited rows exist.
    let pipe_lines: Vec<&str> = report_text
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('|') && line.ends_with('|') && line.len() >= 3)
        .collect();

    if !pipe_lines.is_empty() {
        let mut rows = Vec::new();
        for line in pipe_lines {
            let inner = &line[1..line.len() - 1];
            let cells: Vec<String> = inner.split('|').map(|c| c.trim().to_string()).collect();
            if is_markdown_separator_row(&cells) {
                continue;
            }
            rows.push(cells);
        }
        return validate_uniform_table(rows, "markdown pipe table");
    }

    // Fallback: parse as CSV.
    let mut rows = Vec::new();
    for line in report_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cells = parse_csv_line(trimmed)?;
        rows.push(cells);
    }

    validate_uniform_table(rows, "CSV table")
}

fn is_markdown_separator_row(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|c| {
            !c.is_empty()
                && c.contains('-')
                && c.chars().all(|ch| ch == '-' || ch == ':' || ch.is_whitespace())
        })
}

fn parse_csv_line(line: &str) -> Result<Vec<String>, ContractError> {
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(ch);
            }
        } else {
            match ch {
                ',' => {
                    cells.push(current.trim().to_string());
                    current.clear();
                }
                '"' if current.trim().is_empty() => {
                    current.clear();
                    in_quotes = true;
                }
                '"' => {
                    return Err(ContractError::InvalidState(
                        "malformed CSV: unexpected quote in unquoted field".into(),
                    ));
                }
                other => current.push(other),
            }
        }
    }

    if in_quotes {
        return Err(ContractError::InvalidState(
            "malformed CSV: unclosed quoted field".into(),
        ));
    }

    cells.push(current.trim().to_string());
    Ok(cells)
}

fn validate_uniform_table(
    rows: Vec<Vec<String>>,
    kind: &str,
) -> Result<Vec<Vec<String>>, ContractError> {
    if rows.is_empty() {
        return Err(ContractError::InvalidState(format!(
            "{kind} contains no data rows"
        )));
    }
    let width = rows[0].len();
    if width < 2 {
        return Err(ContractError::InvalidState(format!(
            "{kind} must have at least 2 columns (found {width})"
        )));
    }
    for (idx, row) in rows.iter().enumerate() {
        if row.len() != width {
            return Err(ContractError::InvalidState(format!(
                "{kind} row {idx} has {} column(s), expected {width}",
                row.len()
            )));
        }
    }
    Ok(rows)
}

/// Builds a valid, zero-external-crate uncompressed (ZIP method 0 / STORE) `.xlsx` workbook
/// with valid CRC-32 checksums, Central Directory, and End-of-Central-Directory record.
/// Includes a provenance metadata row as row 1 followed by the table rows.
pub fn build_valid_xlsx_from_rows(
    sheet_title: &str,
    source_provenance: &str,
    rows: &[Vec<String>],
) -> Result<Vec<u8>, ContractError> {
    build_xlsx(sheet_title, source_provenance, rows, false)
}

/// Preserve text labels and convert only canonical, precisely representable integers in data rows.
pub fn build_typed_xlsx_from_rows(
    sheet_title: &str, source_provenance: &str, rows: &[Vec<String>],
) -> Result<Vec<u8>, ContractError> {
    build_xlsx(sheet_title, source_provenance, rows, true)
}

fn build_xlsx(
    sheet_title: &str, source_provenance: &str, rows: &[Vec<String>], typed: bool,
) -> Result<Vec<u8>, ContractError> {
    let clean_title = sanitize_sheet_title(sheet_title)?;
    let clean_provenance = source_provenance.trim();
    if clean_provenance.is_empty() {
        return Err(ContractError::InvalidState(
            "XLSX source_provenance must be non-empty".into(),
        ));
    }
    if rows.is_empty() || rows.iter().any(|r| r.is_empty()) {
        return Err(ContractError::InvalidState(
            "XLSX requires at least 1 non-empty row".into(),
        ));
    }

    // Build shared strings table (skipping empty strings so indices align 1:1 with DEF-004).
    let mut shared_strings: Vec<String> = Vec::new();
    let mut shared_index: HashMap<String, usize> = HashMap::new();
    let mut intern_string = |value: &str| -> Option<usize> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(&idx) = shared_index.get(trimmed) {
            return Some(idx);
        }
        let idx = shared_strings.len();
        shared_strings.push(trimmed.to_string());
        shared_index.insert(trimmed.to_string(), idx);
        Some(idx)
    };

    // Row 1: Provenance header row; Rows 2..: table rows.
    let mut all_rows: Vec<Vec<String>> = Vec::with_capacity(rows.len() + 1);
    all_rows.push(vec![
        format!("Sheet: {clean_title}"),
        format!("Provenance: {clean_provenance}"),
    ]);
    all_rows.extend(rows.iter().cloned());

    let mut sheet_rows_xml = String::new();
    for (row_idx, row) in all_rows.iter().enumerate() {
        let excel_row = row_idx + 1;
        sheet_rows_xml.push_str(&format!("<row r=\"{excel_row}\">"));
        for (col_idx, cell) in row.iter().enumerate() {
            let col_ref = excel_column_name(col_idx);
            let trimmed = cell.trim();
            if typed && row_idx >= 2 && trimmed.len() <= 15
                && trimmed.parse::<i64>().is_ok_and(|number| number.to_string() == trimmed)
            {
                sheet_rows_xml.push_str(&format!(
                    "<c r=\"{col_ref}{excel_row}\" t=\"n\"><v>{trimmed}</v></c>"
                ));
            } else if let Some(ss_idx) = intern_string(cell) {
                sheet_rows_xml.push_str(&format!(
                    "<c r=\"{col_ref}{excel_row}\" t=\"s\"><v>{ss_idx}</v></c>"
                ));
            }
        }
        sheet_rows_xml.push_str("</row>");
    }

    let mut sst_items_xml = String::new();
    for s in &shared_strings {
        sst_items_xml.push_str("<si><t>");
        sst_items_xml.push_str(&xml_escape(s));
        sst_items_xml.push_str("</t></si>");
    }

    let content_types_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>
</Types>"#;

    let root_rels_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

    let workbook_rels_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>
</Relationships>"#;

    let workbook_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="{}" sheetId="1" r:id="rId1"/>
  </sheets>
</workbook>"#,
        xml_escape(&clean_title)
    );

    let shared_strings_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="{0}" uniqueCount="{0}">{1}</sst>"#,
        shared_strings.len(),
        sst_items_xml
    );

    let sheet1_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>{sheet_rows_xml}</sheetData>
</worksheet>"#
    );

    let entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types_xml.as_bytes()),
        ("_rels/.rels", root_rels_xml.as_bytes()),
        ("xl/workbook.xml", workbook_xml.as_bytes()),
        ("xl/_rels/workbook.xml.rels", workbook_rels_xml.as_bytes()),
        ("xl/sharedStrings.xml", shared_strings_xml.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet1_xml.as_bytes()),
    ];

    Ok(build_stored_zip(&entries))
}

fn sanitize_sheet_title(raw: &str) -> Result<String, ContractError> {
    let filtered: String = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']'))
        .take(31)
        .collect();
    let cleaned = filtered.trim().to_string();
    if cleaned.is_empty() {
        return Err(ContractError::InvalidState(
            "XLSX sheet_title must contain at least one valid character".into(),
        ));
    }
    Ok(cleaned)
}

fn excel_column_name(mut col_idx: usize) -> String {
    let mut chars = Vec::new();
    loop {
        let rem = (col_idx % 26) as u8;
        chars.push((b'A' + rem) as char);
        if col_idx < 26 {
            break;
        }
        col_idx = (col_idx / 26) - 1;
    }
    chars.into_iter().rev().collect()
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320u32;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn build_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central_dir = Vec::new();

    for &(name, data) in entries {
        let local_offset = out.len() as u32;
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;

        // Local File Header (PK\x03\x04)
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed to extract (2.0)
        out.extend_from_slice(&0u16.to_le_bytes()); // general purpose bit flag
        out.extend_from_slice(&0u16.to_le_bytes()); // compression method: 0 (STORE)
        out.extend_from_slice(&0u16.to_le_bytes()); // last mod file time
        out.extend_from_slice(&0u16.to_le_bytes()); // last mod file date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes()); // compressed size
        out.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra field length
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central Directory File Header (PK\x01\x02)
        central_dir.extend_from_slice(b"PK\x01\x02");
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // flags
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // method: STORE
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // mod date
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk number start
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal file attrs
        central_dir.extend_from_slice(&0u32.to_le_bytes()); // external file attrs
        central_dir.extend_from_slice(&local_offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central_dir.len() as u32;
    let entry_count = entries.len() as u16;

    out.extend_from_slice(&central_dir);

    // End of Central Directory Record (PK\x05\x06)
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u16.to_le_bytes()); // number of this disk
    out.extend_from_slice(&0u16.to_le_bytes()); // disk where CD starts
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment length

    out
}

/// Independent verification evidence produced by running `DEF-004` (`parse_bounded_xlsx_bytes`)
/// over a generated `.xlsx` workbook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxVerificationReport {
    pub xlsx_sha256: String,
    pub byte_len: usize,
    pub section_count: usize,
    pub recovered_cell_count: usize,
    pub verified_substrings: Vec<String>,
}

/// Independently verifies generated `.xlsx` bytes via `crate::multimodal::parse_bounded_xlsx_bytes`
/// (`DEF-004`) and asserts every expected cell or provenance substring is cleanly recovered.
pub fn verify_xlsx_with_def004(
    xlsx_bytes: &[u8],
    expected_substrings: &[&str],
) -> Result<XlsxVerificationReport, ContractError> {
    let sections = parse_bounded_xlsx_bytes(xlsx_bytes, DEF004_XLSX_MAX_BYTES)?;
    let combined_text = sections
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");

    let mut verified_substrings = Vec::with_capacity(expected_substrings.len());
    for &expected in expected_substrings {
        if !combined_text.contains(expected) {
            return Err(ContractError::SandboxViolation(format!(
                "DEF-004 XLSX verification failed: missing expected substring '{expected}'"
            )));
        }
        verified_substrings.push(expected.to_string());
    }

    let recovered_cell_count = sections
        .iter()
        .map(|s| s.text.split(" | ").filter(|c| !c.trim().is_empty()).count())
        .sum();

    Ok(XlsxVerificationReport {
        xlsx_sha256: sha256_hex(xlsx_bytes),
        byte_len: xlsx_bytes.len(),
        section_count: sections.len(),
        recovered_cell_count,
        verified_substrings,
    })
}

// ============================================================================
// 3. Isolated Lab Probe (`bwrap`)
// ============================================================================

/// Result of probing host `bubblewrap` (`bwrap`) isolation availability and clean-env behavior.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabIsolationReport {
    pub bwrap_available: bool,
    pub verified_clean_env: bool,
    pub details: String,
}

/// Probes whether `bwrap` is installed and can execute a harmless isolated command with
/// `--unshare-net --clearenv`, verifying zero inherited environment variables.
pub fn probe_bwrap_lab_isolation() -> LabIsolationReport {
    let bwrap_bin = if Path::new("/usr/bin/bwrap").exists() {
        "/usr/bin/bwrap"
    } else if Command::new("bwrap")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        "bwrap"
    } else {
        return LabIsolationReport {
            bwrap_available: false,
            verified_clean_env: false,
            details: "bwrap binary not found at /usr/bin/bwrap or in PATH".into(),
        };
    };

    let env_bin = if Path::new("/usr/bin/env").exists() {
        "/usr/bin/env"
    } else {
        "/bin/env"
    };

    let output = Command::new(bwrap_bin)
        .args(["--unshare-net", "--clearenv", "--ro-bind", "/", "/", env_bin])
        .env("ASDA_ISOLATION_CANARY", "must_not_leak")
        .output();

    match output {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let leaked = stdout.contains("ASDA_ISOLATION_CANARY")
                || stdout
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .any(|l| !l.starts_with("PWD="));
            if leaked {
                LabIsolationReport {
                    bwrap_available: true,
                    verified_clean_env: false,
                    details: format!(
                        "bwrap ran but environment was not empty: {}",
                        stdout.trim()
                    ),
                }
            } else {
                LabIsolationReport {
                    bwrap_available: true,
                    verified_clean_env: true,
                    details: format!(
                        "{bwrap_bin} --unshare-net --clearenv verified zero inherited env vars"
                    ),
                }
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            LabIsolationReport {
                bwrap_available: true,
                verified_clean_env: false,
                details: format!(
                    "{bwrap_bin} present but isolation probe exited with {}: {}",
                    out.status,
                    stderr.trim()
                ),
            }
        }
        Err(err) => LabIsolationReport {
            bwrap_available: false,
            verified_clean_env: false,
            details: format!("failed to execute {bwrap_bin}: {err}"),
        },
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    fn spawn_single_response_server(
        response: Vec<u8>,
    ) -> (u16, mpsc::Receiver<String>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test listener");
        let port = listener.local_addr().expect("local_addr").port();
        let (tx, rx) = mpsc::channel();

        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                let req_str = String::from_utf8_lossy(&req_buf[..n]).to_string();
                let _ = tx.send(req_str);
                let _ = stream.write_all(&response);
                let _ = stream.flush();
            }
        });

        (port, rx, handle)
    }

    #[test]
    fn bounded_http_fetch_succeeds_with_zero_credentials_and_exact_sha256() {
        let body = "| Metric | Value |\n| --- | --- |\n| Latency | 12ms |\n";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let (port, rx, handle) = spawn_single_response_server(response.into_bytes());

        let fetched = fetch_bounded_http_text("127.0.0.1", port, "/research/report.md", 4096, 2000)
            .expect("bounded fetch should succeed");

        let received_req = rx.recv().expect("server should receive request");
        handle.join().expect("server thread join");

        assert_eq!(fetched.status_code, 200);
        assert_eq!(fetched.body, body);
        assert_eq!(fetched.bytes_read, body.len());
        assert_eq!(fetched.body_sha256, sha256_hex(body.as_bytes()));
        assert!(fetched.untrusted_content);

        // Verify minimal request with ZERO cookies or Authorization headers.
        let lower_req = received_req.to_ascii_lowercase();
        assert!(received_req.starts_with("GET /research/report.md HTTP/1.1\r\n"));
        assert!(received_req.contains("User-Agent: CognitiveOS-ASDA-Research/1.0\r\n"));
        assert!(!lower_req.contains("cookie:"));
        assert!(!lower_req.contains("authorization:"));
    }

    #[test]
    fn bounded_http_fetch_denies_oversized_payload() {
        let oversized_body = "A".repeat(128);
        // Intentionally omit Content-Length to prove the streaming read cap enforces max_bytes.
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n{}",
            oversized_body
        );
        let (port, _rx, handle) = spawn_single_response_server(response.into_bytes());

        let err = fetch_bounded_http_text("127.0.0.1", port, "/huge", 64, 2000)
            .expect_err("oversized payload must be denied");
        handle.join().expect("server thread join");

        assert_eq!(
            err,
            ContractError::PolicyDenied {
                reason: "research_response_exceeds_max_bytes".into()
            }
        );
    }

    #[test]
    fn bounded_http_fetch_rejects_redirects() {
        let response = b"HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/\r\nConnection: close\r\n\r\n".to_vec();
        let (port, _rx, handle) = spawn_single_response_server(response);

        let err = fetch_bounded_http_text("127.0.0.1", port, "/redirect", 1024, 2000)
            .expect_err("redirects must be denied fail-closed");
        handle.join().expect("server thread join");

        assert!(matches!(
            err,
            ContractError::PolicyDenied { ref reason } if reason.contains("redirect_denied:302")
        ));
    }

    #[test]
    fn pipe_table_to_xlsx_round_trip_verified_by_def004() {
        let markdown_report = "\
# ASDA Benchmark Summary

| Engine | Throughput | Notes |
| --- | :---: | ---: |
| CognitiveOS | 1,250 req/s | Zero-copy & deterministic |
| Baseline | 420 req/s | Legacy <v1> |
";

        let rows = extract_pipe_or_csv_table(markdown_report).expect("extract pipe table");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], vec!["Engine", "Throughput", "Notes"]);
        assert_eq!(
            rows[1],
            vec!["CognitiveOS", "1,250 req/s", "Zero-copy & deterministic"]
        );
        assert_eq!(rows[2], vec!["Baseline", "420 req/s", "Legacy <v1>"]);

        let provenance = "http://127.0.0.1/research/report.md#sha256=abc123";
        let xlsx_bytes = build_valid_xlsx_from_rows("Benchmark Results", provenance, &rows)
            .expect("build valid xlsx");

        // Confirm valid ZIP local header & EOCD signatures.
        assert!(xlsx_bytes.starts_with(b"PK\x03\x04"));
        assert!(find_subsequence(&xlsx_bytes, b"PK\x01\x02").is_some());
        assert!(find_subsequence(&xlsx_bytes, b"PK\x05\x06").is_some());

        let report = verify_xlsx_with_def004(
            &xlsx_bytes,
            &[
                "Sheet: Benchmark Results",
                provenance,
                "CognitiveOS",
                "1,250 req/s",
                "Zero-copy & deterministic",
                "Legacy <v1>",
            ],
        )
        .expect("DEF-004 verification must pass");

        assert_eq!(report.xlsx_sha256, sha256_hex(&xlsx_bytes));
        assert_eq!(report.byte_len, xlsx_bytes.len());
        assert_eq!(report.section_count, 1);
        assert!(report.recovered_cell_count >= 11);
        assert_eq!(report.verified_substrings.len(), 6);
    }

    #[test]
    fn csv_table_to_xlsx_round_trip_and_malformed_rejection() {
        let csv_report = "Vendor,Price,Comment\nAcme,\"$1,200.00\",\"Fast, reliable\"\nBeta,$900.00,Standard\n";
        let rows = extract_pipe_or_csv_table(csv_report).expect("extract CSV table");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], vec!["Acme", "$1,200.00", "Fast, reliable"]);

        let xlsx = build_valid_xlsx_from_rows("Pricing", "csv-inline-source", &rows)
            .expect("build xlsx from CSV");
        let report = verify_xlsx_with_def004(
            &xlsx,
            &["Provenance: csv-inline-source", "Acme", "$1,200.00", "Fast, reliable"],
        )
        .expect("verify CSV-derived xlsx");
        assert_eq!(report.section_count, 1);

        // Fail closed on empty, jagged, or non-table text.
        assert!(extract_pipe_or_csv_table("   ").is_err());
        assert!(extract_pipe_or_csv_table("Just a single sentence without table").is_err());
        assert!(extract_pipe_or_csv_table("a,b\n1,2,3").is_err());
        assert!(extract_pipe_or_csv_table("| a | b |\n| --- | --- |\n| 1 |").is_err());
    }

    #[test]
    fn probe_bwrap_lab_isolation_reports_cleanly() {
        let report = probe_bwrap_lab_isolation();
        assert!(!report.details.is_empty());
        if !report.bwrap_available {
            assert!(!report.verified_clean_env);
        }
    }
}
