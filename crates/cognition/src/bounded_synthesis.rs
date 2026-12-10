//! Bounded novel skill synthesis (Mandate B Phases 3-4).
//!
//! Applies DreamCoder-style library learning, Flash Fill-style example-driven
//! search, and counterexample-guided inductive synthesis (CEGIS) over a
//! **restricted, data-only transformation language** for table tasks.
//!
//! Safety invariants (mirroring ASDA1-ASDA5 in
//! [`crate::skill_acquisition`]):
//! - A candidate program is **data**, never code: [`TransformOp`] is a
//!   `serde(deny_unknown_fields)` enum. Unknown operations or extra fields
//!   fail deserialization. No shell, no code generation, no unrestricted
//!   generated scripts as a synthesis mechanism.
//! - Candidates **cannot modify their evaluators**: evaluation is a pure
//!   function over caller-owned [`Example`]s. The evaluator inputs are
//!   cloned before search and compared afterwards; synthesis takes the train
//!   examples by value and never sees the protected holdout set.
//! - Search is **bounded**: fixed grounded op library, maximum program
//!   depth, beam width, and candidate budget. Exhaustion is an explicit
//!   error, never a silent fallback to an unverified program.
//! - Ambiguity **abstains**: ambiguous slash dates (`05/06/2026`, where
//!   both fields are <= 12) are never guessed; the affected rows are
//!   dropped with a recorded reason, and if invalid drops exceed
//!   [`MAX_INVALID_DROP_FRACTION`] the whole program abstains.
//! - Outcomes are recorded **separately** via [`SynthesisKind`]:
//!   existing-capability discovery, predefined-recipe acquisition,
//!   genuine synthesis, composition of existing verified skills, and
//!   unqualified model-generated proposals (which can never activate).
//!
//! The language covers the mandated operation families: field extraction
//! (via header selection), selection, type conversion, normalization,
//! filtering, mapping, aggregation, validation, composition, and artifact
//! generation (artifact generation itself stays in the existing verified
//! `build_typed_xlsx_from_rows` / DEF-004 path in `cognitive-tools`; this
//! module produces the normalized table that feeds it).

use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

/// Maximum fraction of input data rows that may be dropped as *invalid*
/// before the program abstains instead of returning a partial result.
pub const MAX_INVALID_DROP_FRACTION: f64 = 0.5;

/// Default bounded-search limits.
pub const DEFAULT_MAX_DEPTH: usize = 8;
pub const DEFAULT_BEAM_WIDTH: usize = 48;
pub const DEFAULT_MAX_CANDIDATES: usize = 16_384;

/// A table is rows of string cells; row 0 is the header row.
pub type Table = Vec<Vec<String>>;

/// One input -> expected-output pair. Train examples drive the search;
/// holdout examples are evaluated only after synthesis, by a separate call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Example {
    pub input: Table,
    pub expected: Table,
}

/// Why a data row was removed while applying an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DropKind {
    /// Row failed normalization/validation (counts toward abstention).
    Invalid,
    /// Exact duplicate of an earlier row on the dedup key.
    Duplicate,
    /// Row was entirely empty.
    Empty,
}

/// One recorded row removal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DropNote {
    /// 0-based index of the row in the table the operation received
    /// (0 is the header row).
    pub row_index: usize,
    pub kind: DropKind,
    pub reason: String,
}

/// Result of applying one operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpOutcome {
    pub table: Table,
    pub dropped: Vec<DropNote>,
}

/// Restricted transformation language. Every variant is data only; there
/// is no shell, no code execution, and no dynamic dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum TransformOp {
    /// Trim leading/trailing whitespace from every cell.
    TrimCells,
    /// Keep and reorder columns by header name. A missing header is an
    /// error (abstain), never a silent column drop.
    SelectColumns {
        headers: Vec<String>,
    },
    /// Rename headers (`from` -> `to` pairs). Unknown `from` is an error.
    RenameHeaders {
        mapping: Vec<(String, String)>,
    },
    /// Normalize a date column to ISO `YYYY-MM-DD`. Accepted inputs:
    /// ISO `YYYY-MM-DD`, `YYYY/MM/DD`, `D Mon YYYY` / `D Month YYYY`,
    /// `Mon D, YYYY`, and `DD/MM/YYYY` only when the day is > 12
    /// (otherwise the slash date is ambiguous and the row is dropped).
    NormalizeDate {
        column: String,
    },
    /// Normalize a currency/decimal column to canonical 2-decimal form
    /// (`$1,234.56` -> `1234.56`, `42` -> `42.00`). An empty cell stays
    /// empty (missing optional value); an unparseable cell drops the row.
    NormalizeCurrency {
        column: String,
    },
    /// Map category aliases to canonical values (case-insensitive match).
    /// An unmapped non-empty value drops the row.
    NormalizeCategory {
        column: String,
        mapping: Vec<(String, String)>,
    },
    /// Fill empty cells in a column with a fixed value (missing optional).
    FillMissing {
        column: String,
        value: String,
    },
    /// Drop rows whose cells are all empty.
    DropEmptyRows,
    /// Drop exact duplicate rows on the key columns, keeping the first.
    Deduplicate {
        key_columns: Vec<String>,
    },
    /// Group by one column and sum another (integer-cent arithmetic, no
    /// float error). Output header is `[group_by, "total_<sum_column>"]`,
    /// rows sorted by group key.
    AggregateSum {
        group_by: String,
        sum_column: String,
    },
    /// Validate that every required header is present; otherwise abstain.
    ValidateSchema {
        required_headers: Vec<String>,
    },
}

/// A synthesized procedure: an ordered composition of restricted ops.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub ops: Vec<TransformOp>,
}

impl Program {
    /// Exact digest binding the program (used for registry activation).
    pub fn digest(&self) -> Result<String, ContractError> {
        let json = serde_json::to_vec(self)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        Ok(sha256_hex(&json))
    }
}

/// Load a synthesized program from digest-bound JSON (e.g. a candidate's
/// `artifact_content_json`). The bytes must hash to exactly
/// `expected_digest` and must deserialize as a `Program` (`deny_unknown_fields`:
/// unknown operations or extra fields are rejected). Any mismatch is denied,
/// never silently executed.
pub fn program_from_digest_bound_json(
    json: &str,
    expected_digest: &str,
) -> Result<Program, ContractError> {
    if sha256_hex(json.as_bytes()) != expected_digest {
        return Err(denied(
            "synthesized program digest mismatch: stored content does not match its bound digest",
        ));
    }
    serde_json::from_str::<Program>(json)
        .map_err(|e| ContractError::Serialization(format!("invalid synthesized program: {e}")))
}

/// How a capability came to be available. Recorded separately per outcome;
/// acquisition of one predefined capability is NOT autonomous discovery
/// or novel procedural learning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SynthesisKind {
    /// A single existing library operation already satisfies the task.
    ExistingCapability,
    /// A predefined recipe (e.g. builtin `table_to_xlsx/v1`) satisfies it.
    PredefinedRecipe,
    /// Bounded search found a genuinely new procedure only after at
    /// least one refuted composition candidate (CEGIS refinement).
    Synthesized,
    /// A composition of existing verified operations, found as the first
    /// composition candidate tried (zero refuted composition candidates).
    Composition,
    /// A model-generated proposal with no executable qualification.
    /// Recorded only; it can never be promoted or executed.
    ModelProposalUnqualified,
}

/// One refuted candidate: the first train example it failed, with detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counterexample {
    pub example_index: usize,
    pub detail: String,
}

/// Measured outcome of one bounded synthesis run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynthesisReport {
    pub kind: SynthesisKind,
    pub program: Program,
    pub program_digest: String,
    /// Candidate programs fully evaluated against the train set.
    pub candidates_evaluated: u64,
    /// Op applications attempted (including ones that errored early).
    pub expansions_attempted: u64,
    /// Single-op refutations (task is not one existing capability).
    pub single_op_refutations: u64,
    /// Refuted composition candidates (CEGIS refinement steps).
    pub composition_refutations: Vec<Counterexample>,
    pub elapsed_ms: u64,
    pub train_examples: usize,
    pub train_passed: usize,
    /// Maximum program depth allowed by the search bound.
    pub max_depth: usize,
}

/// Outcome of evaluating a program against holdout examples the search
/// never saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldoutReport {
    pub program_digest: String,
    pub passed: usize,
    pub failed: usize,
    pub abstained: usize,
    pub total: usize,
    /// Per-example latency in microseconds.
    pub latencies_us: Vec<u64>,
    pub failures: Vec<Counterexample>,
}

/// A model-generated proposal recorded without executable qualification.
/// It is inert data: there is no execution path for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelProposalRecord {
    pub kind: SynthesisKind,
    pub proposal_digest: String,
    pub qualified: bool,
    pub note: String,
}

/// Record a model-generated proposal as explicitly unqualified. The
/// returned record can never be promoted: see [`try_activate_model_proposal`].
pub fn record_model_proposal(proposal_text: &str) -> ModelProposalRecord {
    ModelProposalRecord {
        kind: SynthesisKind::ModelProposalUnqualified,
        proposal_digest: sha256_hex(proposal_text.as_bytes()),
        qualified: false,
        note: "model-generated proposal without executable qualification; \
               never promoted, never executed"
            .into(),
    }
}

/// Activation of an unqualified model proposal is always denied.
pub fn try_activate_model_proposal(_record: &ModelProposalRecord) -> Result<(), ContractError> {
    Err(ContractError::PolicyDenied {
        reason: "model proposal has no executable qualification and cannot activate".into(),
    })
}

fn invalid(message: impl Into<String>) -> ContractError {
    ContractError::InvalidState(message.into())
}

fn denied(message: impl Into<String>) -> ContractError {
    ContractError::PolicyDenied {
        reason: message.into(),
    }
}

fn validate_table(table: &Table) -> Result<usize, ContractError> {
    if table.is_empty() {
        return Err(invalid("table must have at least a header row"));
    }
    let width = table[0].len();
    if width == 0 {
        return Err(invalid("table header row must not be empty"));
    }
    for (idx, row) in table.iter().enumerate() {
        if row.len() != width {
            return Err(invalid(format!(
                "ragged table: row {idx} has {} column(s), expected {width}",
                row.len()
            )));
        }
    }
    Ok(width)
}

fn header_index(table: &Table, column: &str) -> Result<usize, ContractError> {
    table[0]
        .iter()
        .position(|h| h == column)
        .ok_or_else(|| invalid(format!("missing column header '{column}'")))
}

// --- Scalar normalizers ---------------------------------------------------

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn valid_ymd(year: i64, month: i64, day: i64) -> bool {
    (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month)
}

fn month_from_name(name: &str) -> Option<i64> {
    match name.to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

/// Parse a date cell to ISO `YYYY-MM-DD`. Returns `None` for unparseable
/// input. `DD/MM/YYYY` with day <= 12 is ambiguous (could be MM/DD) and
/// is deliberately rejected rather than guessed.
pub fn parse_date_to_iso(cell: &str) -> Option<String> {
    let text = cell.trim();
    if text.is_empty() {
        return None;
    }
    // ISO `YYYY-MM-DD` or `YYYY/MM/DD`.
    let (sep, parts): (char, Vec<&str>) = if text.contains('-') {
        ('-', text.split('-').collect())
    } else if text.matches('/').count() == 2 && text.len() >= 8 && text.as_bytes()[4] == b'/' {
        ('/', text.split('/').collect())
    } else {
        ('\0', Vec::new())
    };
    if sep != '\0' && parts.len() == 3 {
        if let (Ok(y), Ok(m), Ok(d)) = (
            parts[0].parse::<i64>(),
            parts[1].parse::<i64>(),
            parts[2].parse::<i64>(),
        ) {
            if parts[0].len() == 4 && valid_ymd(y, m, d) {
                return Some(format!("{y:04}-{m:02}-{d:02}"));
            }
        }
        return None;
    }
    // Slash `DD/MM/YYYY`: only unambiguous when day > 12.
    if text.matches('/').count() == 2 {
        let parts: Vec<&str> = text.split('/').collect();
        if let (Ok(d), Ok(m), Ok(y)) = (
            parts[0].parse::<i64>(),
            parts[1].parse::<i64>(),
            parts[2].parse::<i64>(),
        ) {
            if parts[2].len() == 4 && d > 12 && valid_ymd(y, m, d) {
                return Some(format!("{y:04}-{m:02}-{d:02}"));
            }
        }
        return None;
    }
    // `D Mon YYYY` / `D Month YYYY`.
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() == 3 {
        if let (Ok(d), Ok(y)) = (words[0].parse::<i64>(), words[2].parse::<i64>()) {
            if let Some(m) = month_from_name(words[1]) {
                if words[2].len() == 4 && valid_ymd(y, m, d) {
                    return Some(format!("{y:04}-{m:02}-{d:02}"));
                }
            }
        }
        // `Mon D, YYYY`.
        if let Some(m) = month_from_name(words[0]) {
            let day = words[1].trim_end_matches(',');
            if let (Ok(d), Ok(y)) = (day.parse::<i64>(), words[2].parse::<i64>()) {
                if words[2].len() == 4 && valid_ymd(y, m, d) {
                    return Some(format!("{y:04}-{m:02}-{d:02}"));
                }
            }
        }
    }
    None
}

/// Parse a currency/decimal cell to integer cents. Empty stays `None`
/// (missing optional value, handled by the caller).
pub fn parse_currency_cents(cell: &str) -> Option<i64> {
    let mut text = cell.trim();
    if text.is_empty() {
        return None;
    }
    let negative = text.starts_with('-');
    if negative {
        text = &text[1..];
    }
    let text = text
        .trim_start_matches(['$', '€', '£'])
        .replace([',', ' ', '_'], "");
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    if text.matches('.').count() > 1 {
        return None;
    }
    let (whole, frac) = match text.split_once('.') {
        Some((w, f)) => (w, f),
        None => (text.as_str(), ""),
    };
    if frac.len() > 2 || whole.is_empty() && frac.is_empty() {
        return None;
    }
    if whole.len() > 15 {
        return None;
    }
    let whole_val: i128 = if whole.is_empty() {
        0
    } else {
        whole.parse::<i128>().ok()?
    };
    let frac_val: i128 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i128>().ok()? * 10,
        2 => frac.parse::<i128>().ok()?,
        _ => return None,
    };
    let cents = whole_val * 100 + frac_val;
    let cents = if negative { -cents } else { cents };
    i64::try_from(cents).ok()
}

fn format_cents(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

// --- Operation application ------------------------------------------------

/// Apply one restricted operation. Pure: the input table is never mutated.
pub fn apply_op(op: &TransformOp, table: &Table) -> Result<OpOutcome, ContractError> {
    validate_table(table)?;
    let mut out: Table = table.clone();
    let mut dropped: Vec<DropNote> = Vec::new();
    match op {
        TransformOp::TrimCells => {
            for row in out.iter_mut() {
                for cell in row.iter_mut() {
                    *cell = cell.trim().to_string();
                }
            }
        }
        TransformOp::SelectColumns { headers } => {
            let idx: Vec<usize> = headers
                .iter()
                .map(|h| header_index(table, h))
                .collect::<Result<_, _>>()?;
            out = table
                .iter()
                .map(|row| idx.iter().map(|&i| row[i].clone()).collect())
                .collect();
        }
        TransformOp::RenameHeaders { mapping } => {
            for (from, to) in mapping {
                let idx = header_index(table, from)?;
                out[0][idx] = to.clone();
            }
        }
        TransformOp::NormalizeDate { column } => {
            let idx = header_index(table, column)?;
            let mut kept: Table = vec![out[0].clone()];
            for (row_no, row) in table.iter().enumerate().skip(1) {
                match parse_date_to_iso(&row[idx]) {
                    Some(iso) => {
                        let mut row = row.clone();
                        row[idx] = iso;
                        kept.push(row);
                    }
                    None => dropped.push(DropNote {
                        row_index: row_no,
                        kind: DropKind::Invalid,
                        reason: format!("unparseable or ambiguous date '{}'", row[idx]),
                    }),
                }
            }
            out = kept;
        }
        TransformOp::NormalizeCurrency { column } => {
            let idx = header_index(table, column)?;
            let mut kept: Table = vec![out[0].clone()];
            for (row_no, row) in table.iter().enumerate().skip(1) {
                let cell = row[idx].trim();
                if cell.is_empty() {
                    kept.push(row.clone());
                    continue;
                }
                match parse_currency_cents(cell) {
                    Some(cents) => {
                        let mut row = row.clone();
                        row[idx] = format_cents(cents);
                        kept.push(row);
                    }
                    None => dropped.push(DropNote {
                        row_index: row_no,
                        kind: DropKind::Invalid,
                        reason: format!("unparseable amount '{}'", row[idx]),
                    }),
                }
            }
            out = kept;
        }
        TransformOp::NormalizeCategory { column, mapping } => {
            let idx = header_index(table, column)?;
            let mut kept: Table = vec![out[0].clone()];
            for (row_no, row) in table.iter().enumerate().skip(1) {
                let cell = row[idx].trim();
                if cell.is_empty() {
                    kept.push(row.clone());
                    continue;
                }
                let found = mapping
                    .iter()
                    .find(|(alias, _)| alias.eq_ignore_ascii_case(cell))
                    .map(|(_, canonical)| canonical.clone());
                match found {
                    Some(canonical) => {
                        let mut row = row.clone();
                        row[idx] = canonical;
                        kept.push(row);
                    }
                    None => dropped.push(DropNote {
                        row_index: row_no,
                        kind: DropKind::Invalid,
                        reason: format!("unknown category '{}'", row[idx]),
                    }),
                }
            }
            out = kept;
        }
        TransformOp::FillMissing { column, value } => {
            let idx = header_index(table, column)?;
            for row in out.iter_mut().skip(1) {
                if row[idx].trim().is_empty() {
                    row[idx] = value.clone();
                }
            }
        }
        TransformOp::DropEmptyRows => {
            let mut kept: Table = vec![out[0].clone()];
            for (row_no, row) in table.iter().enumerate().skip(1) {
                if row.iter().all(|c| c.trim().is_empty()) {
                    dropped.push(DropNote {
                        row_index: row_no,
                        kind: DropKind::Empty,
                        reason: "empty row".into(),
                    });
                } else {
                    kept.push(row.clone());
                }
            }
            out = kept;
        }
        TransformOp::Deduplicate { key_columns } => {
            let idx: Vec<usize> = key_columns
                .iter()
                .map(|h| header_index(table, h))
                .collect::<Result<_, _>>()?;
            let mut seen: HashSet<Vec<String>> = HashSet::new();
            let mut kept: Table = vec![out[0].clone()];
            for (row_no, row) in table.iter().enumerate().skip(1) {
                let key: Vec<String> = idx.iter().map(|&i| row[i].clone()).collect();
                if seen.insert(key) {
                    kept.push(row.clone());
                } else {
                    dropped.push(DropNote {
                        row_index: row_no,
                        kind: DropKind::Duplicate,
                        reason: "duplicate row on dedup key".into(),
                    });
                }
            }
            out = kept;
        }
        TransformOp::AggregateSum {
            group_by,
            sum_column,
        } => {
            let gidx = header_index(table, group_by)?;
            let sidx = header_index(table, sum_column)?;
            let mut totals: BTreeMap<String, i128> = BTreeMap::new();
            for (row_no, row) in table.iter().enumerate().skip(1) {
                match parse_currency_cents(&row[sidx]) {
                    Some(cents) => {
                        *totals.entry(row[gidx].trim().to_string()).or_insert(0) +=
                            i128::from(cents);
                    }
                    None => dropped.push(DropNote {
                        row_index: row_no,
                        kind: DropKind::Invalid,
                        reason: format!("unparseable amount '{}'", row[sidx]),
                    }),
                }
            }
            let mut aggregated: Table = vec![vec![
                group_by.clone(),
                format!("total_{sum_column}"),
            ]];
            for (group, cents) in totals {
                let cents64 = i64::try_from(cents)
                    .map_err(|_| invalid("aggregate sum overflowed i64 cents"))?;
                aggregated.push(vec![group, format_cents(cents64)]);
            }
            out = aggregated;
        }
        TransformOp::ValidateSchema { required_headers } => {
            for header in required_headers {
                header_index(table, header)?;
            }
        }
    }
    Ok(OpOutcome {
        table: out,
        dropped,
    })
}

/// Apply a whole program. Returns the normalized table plus all drop
/// notes. Abstains (error) when invalid drops exceed
/// [`MAX_INVALID_DROP_FRACTION`] of the input data rows.
pub fn apply_program(program: &Program, input: &Table) -> Result<OpOutcome, ContractError> {
    validate_table(input)?;
    let data_rows = input.len().saturating_sub(1);
    let mut current = input.clone();
    let mut all_dropped: Vec<DropNote> = Vec::new();
    for op in &program.ops {
        let outcome = apply_op(op, &current)?;
        all_dropped.extend(outcome.dropped);
        current = outcome.table;
    }
    let invalid_drops = all_dropped
        .iter()
        .filter(|d| d.kind == DropKind::Invalid)
        .count();
    if data_rows > 0
        && (invalid_drops as f64) / (data_rows as f64) > MAX_INVALID_DROP_FRACTION
    {
        return Err(denied(format!(
            "synthesis abstention: {invalid_drops}/{data_rows} rows invalid (>50%); \
             refusing partial output"
        )));
    }
    Ok(OpOutcome {
        table: current,
        dropped: all_dropped,
    })
}

// --- Scoring (best-first search guidance) ----------------------------------

fn score_table(output: &Table, expected: &Table) -> i64 {
    if output.is_empty() || expected.is_empty() {
        return -1000;
    }
    let mut score: i64 = 0;
    let header_len = output[0].len().min(expected[0].len());
    for i in 0..header_len {
        if output[0][i] == expected[0][i] {
            score += 10;
        } else {
            score -= 10;
        }
    }
    score -= 5 * (output[0].len() as i64 - expected[0].len() as i64).abs();
    let out_rows = &output[1..];
    let exp_rows = &expected[1..];
    let mut used = vec![false; out_rows.len()];
    for exp in exp_rows {
        let mut best: i64 = -1;
        let mut best_idx: Option<usize> = None;
        for (i, out) in out_rows.iter().enumerate() {
            if used[i] {
                continue;
            }
            let mut s: i64 = 0;
            for (a, b) in exp.iter().zip(out.iter()) {
                if a == b {
                    s += 10;
                } else {
                    s -= 2;
                }
            }
            if s > best {
                best = s;
                best_idx = Some(i);
            }
        }
        match best_idx {
            Some(i) => {
                used[i] = true;
                score += best;
            }
            None => score -= 15,
        }
    }
    let extra = used.iter().filter(|u| !**u).count();
    score -= 8 * extra as i64;
    score
}

fn first_difference(output: &Table, expected: &Table) -> String {
    if output.len() != expected.len() {
        return format!(
            "row count {} != expected {}",
            output.len(),
            expected.len()
        );
    }
    for (r, (a, b)) in output.iter().zip(expected.iter()).enumerate() {
        for (c, (x, y)) in a.iter().zip(b.iter()).enumerate() {
            if x != y {
                return format!("row {r} col {c}: got '{x}', expected '{y}'");
            }
        }
    }
    "tables differ".into()
}

// --- Bounded search ---------------------------------------------------------

/// Grounded search request. `grounded_ops` is the task-specific library:
/// operations already parameterized with the task's column names and
/// mappings (the search composes them; it never invents new parameters).
pub struct SynthesisRequest {
    pub train: Vec<Example>,
    pub grounded_ops: Vec<TransformOp>,
    pub max_depth: usize,
    pub beam_width: usize,
    pub max_candidates: usize,
}

impl Default for SynthesisRequest {
    fn default() -> Self {
        Self {
            train: Vec::new(),
            grounded_ops: Vec::new(),
            max_depth: DEFAULT_MAX_DEPTH,
            beam_width: DEFAULT_BEAM_WIDTH,
            max_candidates: DEFAULT_MAX_CANDIDATES,
        }
    }
}

struct BeamEntry {
    program: Program,
    /// Current table per train example (incremental application).
    tables: Vec<Table>,
    score: i64,
}

/// Best-first bounded enumerative search with CEGIS-style refutation
/// logging. The search never sees holdout examples.
pub fn synthesize(request: SynthesisRequest) -> Result<SynthesisReport, ContractError> {
    let started = Instant::now();
    if request.train.is_empty() {
        return Err(invalid("synthesis requires at least one train example"));
    }
    if request.grounded_ops.is_empty() {
        return Err(invalid("synthesis requires a non-empty grounded op library"));
    }
    if request.max_depth == 0 {
        return Err(invalid("synthesis max_depth must be >= 1"));
    }

    // (1) Existing capability discovery: identity is the predefined recipe.
    let identity = Program { ops: vec![] };
    if request
        .train
        .iter()
        .all(|ex| ex.input == ex.expected)
    {
        return Ok(SynthesisReport {
            kind: SynthesisKind::PredefinedRecipe,
            program_digest: identity.digest()?,
            program: identity,
            candidates_evaluated: 0,
            expansions_attempted: 0,
            single_op_refutations: 0,
            composition_refutations: Vec::new(),
            elapsed_ms: started.elapsed().as_millis() as u64,
            train_examples: request.train.len(),
            train_passed: request.train.len(),
            max_depth: request.max_depth,
        });
    }

    // (2) Single existing operation?
    let mut single_op_refutations: u64 = 0;
    for op in &request.grounded_ops {
        let program = Program {
            ops: vec![op.clone()],
        };
        match apply_program(&program, &request.train[0].input) {
            Ok(_) => {
                if request.train.iter().all(|ex| {
                    apply_program(&program, &ex.input)
                        .map(|o| o.table == ex.expected)
                        .unwrap_or(false)
                }) {
                    return Ok(SynthesisReport {
                        kind: SynthesisKind::ExistingCapability,
                        program_digest: program.digest()?,
                        program,
                        candidates_evaluated: 1,
                        expansions_attempted: 1,
                        single_op_refutations,
                        composition_refutations: Vec::new(),
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        train_examples: request.train.len(),
                        train_passed: request.train.len(),
                        max_depth: request.max_depth,
                    });
                }
                single_op_refutations += 1;
            }
            Err(_) => single_op_refutations += 1,
        }
    }

    // (3) Bounded best-first composition search (beam over depths).
    let mut candidates_evaluated: u64 = 0;
    let mut expansions_attempted: u64 = 0;
    let mut composition_refutations: Vec<Counterexample> = Vec::new();
    let mut seen_programs: HashSet<String> = HashSet::new();
    let mut seen_outputs: HashSet<String> = HashSet::new();
    let mut beam: Vec<BeamEntry> = vec![BeamEntry {
        program: Program { ops: vec![] },
        tables: request.train.iter().map(|ex| ex.input.clone()).collect(),
        score: request
            .train
            .iter()
            .map(|ex| score_table(&ex.input, &ex.expected))
            .sum(),
    }];

    for _depth in 1..=request.max_depth {
        let mut next: Vec<BeamEntry> = Vec::new();
        for entry in &beam {
            for op in &request.grounded_ops {
                if entry
                    .program
                    .ops
                    .last()
                    .is_some_and(|last| last == op)
                {
                    continue; // identical consecutive op: no-op extension
                }
                expansions_attempted += 1;
                if expansions_attempted > request.max_candidates as u64 {
                    return Err(denied(format!(
                        "synthesis budget exhausted: >{} expansions without a passing program",
                        request.max_candidates
                    )));
                }
                let mut program = entry.program.clone();
                program.ops.push(op.clone());
                let digest = program.digest()?;
                if !seen_programs.insert(digest) {
                    continue;
                }
                // Incrementally apply the new op to each train table.
                let mut tables: Vec<Table> = Vec::with_capacity(entry.tables.len());
                let mut failed = false;
                for table in &entry.tables {
                    match apply_op(op, table) {
                        Ok(outcome) => tables.push(outcome.table),
                        Err(_) => {
                            failed = true;
                            break;
                        }
                    }
                }
                if failed {
                    continue;
                }
                // Prune prefixes whose outputs on ALL train examples were
                // already seen (same observable behavior, shorter program
                // kept). Using only train[0] would wrongly prune prefixes
                // that differ on a later train example.
                let sig = sha256_hex(
                    &serde_json::to_vec(&tables)
                        .map_err(|e| ContractError::Serialization(e.to_string()))?,
                );
                if !seen_outputs.insert(sig) {
                    continue;
                }
                candidates_evaluated += 1;
                let score: i64 = tables
                    .iter()
                    .zip(request.train.iter())
                    .map(|(t, ex)| score_table(t, &ex.expected))
                    .sum();
                let passed = tables
                    .iter()
                    .zip(request.train.iter())
                    .all(|(t, ex)| *t == ex.expected);
                if passed {
                    // Full abstention re-check on the complete program.
                    let verified = request.train.iter().all(|ex| {
                        apply_program(&program, &ex.input)
                            .map(|o| o.table == ex.expected)
                            .unwrap_or(false)
                    });
                    if verified {
                        let kind = if composition_refutations.is_empty() {
                            SynthesisKind::Composition
                        } else {
                            SynthesisKind::Synthesized
                        };
                        return Ok(SynthesisReport {
                            kind,
                            program_digest: program.digest()?,
                            program,
                            candidates_evaluated,
                            expansions_attempted,
                            single_op_refutations,
                            composition_refutations,
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            train_examples: request.train.len(),
                            train_passed: request.train.len(),
                            max_depth: request.max_depth,
                        });
                    }
                }
                // CEGIS refutation: record the first failing train example.
                if let Some((idx, (t, ex))) =
                    tables.iter().zip(request.train.iter()).enumerate().find(|(_, (t, ex))| {
                        // Only log a refutation when this candidate is close:
                        // it got the headers right but a cell wrong, i.e. the
                        // counterexample is informative for refinement.
                        !t.is_empty()
                            && !ex.expected.is_empty()
                            && t[0] == ex.expected[0]
                            && **t != ex.expected
                    })
                {
                    let detail = first_difference(t, &ex.expected);
                    if !composition_refutations
                        .iter()
                        .any(|c| c.example_index == idx && c.detail == detail)
                    {
                        composition_refutations.push(Counterexample {
                            example_index: idx,
                            detail,
                        });
                    }
                }
                next.push(BeamEntry {
                    program,
                    tables,
                    score,
                });
            }
        }
        if next.is_empty() {
            break;
        }
        next.sort_by(|a, b| b.score.cmp(&a.score));
        next.truncate(request.beam_width);
        beam = next;
    }

    Err(denied(format!(
        "synthesis exhausted: no program of depth <= {} passed {} train example(s) \
         after {candidates_evaluated} candidates ({expansions_attempted} expansions, \
         {} refuted compositions)",
        request.max_depth,
        request.train.len(),
        composition_refutations.len()
    )))
}

/// Evaluate a program against holdout examples the search never saw.
/// A program that abstains on an example counts as `abstained`, not as a
/// silent failure: the caller must surface abstentions explicitly.
pub fn verify_holdout(program: &Program, holdout: &[Example]) -> Result<HoldoutReport, ContractError> {
    let digest = program.digest()?;
    let mut passed = 0;
    let mut failed = 0;
    let mut abstained = 0;
    let mut latencies_us = Vec::with_capacity(holdout.len());
    let mut failures = Vec::new();
    for (idx, ex) in holdout.iter().enumerate() {
        let started = Instant::now();
        match apply_program(program, &ex.input) {
            Ok(outcome) => {
                latencies_us.push(started.elapsed().as_micros() as u64);
                if outcome.table == ex.expected {
                    passed += 1;
                } else {
                    failed += 1;
                    failures.push(Counterexample {
                        example_index: idx,
                        detail: first_difference(&outcome.table, &ex.expected),
                    });
                }
            }
            Err(e) => {
                latencies_us.push(started.elapsed().as_micros() as u64);
                abstained += 1;
                failures.push(Counterexample {
                    example_index: idx,
                    detail: format!("abstained: {e}"),
                });
            }
        }
    }
    Ok(HoldoutReport {
        program_digest: digest,
        passed,
        failed,
        abstained,
        total: holdout.len(),
        latencies_us,
        failures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[&[&str]]) -> Table {
        rows.iter()
            .map(|r| r.iter().map(|c| c.to_string()).collect())
            .collect()
    }

    #[test]
    fn date_parser_accepts_formats_and_rejects_ambiguous_slash() {
        assert_eq!(parse_date_to_iso("2026-01-05").as_deref(), Some("2026-01-05"));
        assert_eq!(parse_date_to_iso("2026/03/04").as_deref(), Some("2026-03-04"));
        assert_eq!(parse_date_to_iso("15/02/2026").as_deref(), Some("2026-02-15"));
        assert_eq!(parse_date_to_iso("5 Jan 2026").as_deref(), Some("2026-01-05"));
        assert_eq!(parse_date_to_iso("Jan 5, 2026").as_deref(), Some("2026-01-05"));
        assert_eq!(parse_date_to_iso("29 Feb 2024").as_deref(), Some("2024-02-29"));
        // Ambiguous: both fields <= 12, never guessed.
        assert_eq!(parse_date_to_iso("05/06/2026"), None);
        assert_eq!(parse_date_to_iso("2026-13-40"), None);
        assert_eq!(parse_date_to_iso("29 Feb 2026"), None);
        assert_eq!(parse_date_to_iso("not-a-date"), None);
    }

    #[test]
    fn currency_parser_normalizes_and_rejects_garbage() {
        assert_eq!(parse_currency_cents("$1,234.56"), Some(123_456));
        assert_eq!(parse_currency_cents("42"), Some(4_200));
        assert_eq!(parse_currency_cents("7.5"), Some(750));
        assert_eq!(parse_currency_cents("-3.25"), Some(-325));
        assert_eq!(parse_currency_cents(""), None);
        assert_eq!(parse_currency_cents("abc"), None);
        assert_eq!(parse_currency_cents("1.234"), None);
        assert_eq!(format_cents(123_456), "1234.56");
        assert_eq!(format_cents(-325), "-3.25");
    }

    #[test]
    fn hostile_program_json_is_rejected() {
        assert!(serde_json::from_str::<Program>(
            r#"{"ops":["TrimCells",{"ShellExec":{"cmd":"id"}}]}"#
        )
        .is_err());
        assert!(serde_json::from_str::<Program>(
            r#"{"ops":[{"SelectColumns":{"headers":["a"],"extra":1}}]}"#
        )
        .is_err());
        assert!(serde_json::from_str::<Program>(r#"{"ops":["TrimCells"],"extra":1}"#).is_err());
    }

    #[test]
    fn ragged_table_abstains() {
        let program = Program {
            ops: vec![TransformOp::TrimCells],
        };
        let ragged = table(&[&["a", "b"], &["only-one"]]);
        assert!(apply_program(&program, &ragged).is_err());
    }

    #[test]
    fn excessive_invalid_drops_abstain_instead_of_partial_output() {
        let program = Program {
            ops: vec![TransformOp::NormalizeDate {
                column: "date".into(),
            }],
        };
        let input = table(&[
            &["date", "x"],
            &["05/06/2026", "1"],
            &["06/07/2026", "2"],
            &["2026-01-05", "3"],
        ]);
        // 2/3 invalid > 50% -> explicit abstention, not a 1-row result.
        assert!(apply_program(&program, &input).is_err());
    }
}
