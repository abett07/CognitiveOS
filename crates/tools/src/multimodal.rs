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
