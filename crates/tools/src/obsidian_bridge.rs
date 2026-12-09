//! MA7 & MA8 — Optional Local-Only Obsidian-Compatible Markdown Knowledge Bridge (`§15`–`§23`).
//!
//! SQLite remains 100% authoritative. This bridge provides:
//! - Configurable Obsidian vault directory layout (`00-Inbox`, `02-Goals`, `05-World-Model`,
//!   `06-Experiences`, `07-Concepts`, `08-Skills`, `09-Dreams`, `10-Metacognition`, `12-Evolution`,
//!   `13-Reviews`, `14-Models`).
//! - Bounded deterministic Markdown + YAML frontmatter export with atomic writes, wikilinks,
//!   scope filtering, secret scrubbing, idempotent digest checks, owner-edit conflict protection,
//!   and deletion propagation.
//! - Scoped import-proposal scanner turning owner-edited notes into reviewable proposals
//!   (NEVER auto-authorizes actions or executes embedded instructions/code).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

pub const DEFAULT_VAULT_DIRS: [&str; 16] = [
    "00-Inbox",
    "01-Daily",
    "02-Goals",
    "03-Projects",
    "04-Knowledge",
    "05-World-Model",
    "06-Experiences",
    "07-Concepts",
    "08-Skills",
    "09-Dreams",
    "10-Metacognition",
    "11-Research",
    "12-Evolution",
    "13-Reviews",
    "14-Models",
    "15-Archive",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObsidianExportRecord {
    pub record_id: String,
    pub knowledge_type: String,
    pub folder: String,
    pub title: String,
    pub scope: String,
    pub revision: u64,
    pub created_at_ms: i64,
    pub verified_at_ms: Option<i64>,
    pub evidence_state: String,
    pub validation_status: String,
    pub origin: String,
    pub source_refs: Vec<String>,
    pub related_ids: Vec<String>,
    pub body_markdown: String,
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObsidianExportReport {
    pub exported_count: usize,
    pub unchanged_count: usize,
    pub deleted_count: usize,
    pub conflict_skipped_ids: Vec<String>,
    pub scope_filtered_ids: Vec<String>,
    pub secret_redacted_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObsidianImportProposal {
    pub file_path: String,
    pub record_id: Option<String>,
    pub scope: Option<String>,
    pub expected_revision: Option<u64>,
    pub content_digest_sha256: String,
    pub untrusted_instruction_detected: bool,
    pub requires_owner_review: bool,
    pub summary: String,
}

fn ensure_safe_vault_subpath(vault_root: &Path, folder: &str, filename: &str) -> Result<PathBuf, ContractError> {
    if folder.contains("..") || folder.starts_with('/') || folder.contains('\\')
        || filename.contains("..") || filename.contains('/') || filename.contains('\\')
    {
        return Err(ContractError::PolicyDenied {
            reason: format!("obsidian_path_traversal_denied: '{folder}/{filename}'"),
        });
    }
    let dir = vault_root.join(folder);
    fs::create_dir_all(&dir).map_err(|e| ContractError::Storage(format!("mkdir vault dir: {e}")))?;
    if let Ok(meta) = fs::symlink_metadata(&dir) {
        if meta.file_type().is_symlink() {
            return Err(ContractError::PolicyDenied {
                reason: format!("obsidian_symlink_denied: '{}'", dir.display()),
            });
        }
    }
    let full = dir.join(filename);
    if let Ok(meta) = fs::symlink_metadata(&full) {
        if meta.file_type().is_symlink() {
            return Err(ContractError::PolicyDenied {
                reason: format!("obsidian_symlink_denied: '{}'", full.display()),
            });
        }
    }
    Ok(full)
}

fn contains_secret_pattern(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("bearer ")
        || lower.contains("sk-live-")
        || lower.contains("-----begin private key-----")
        || lower.contains("password=")
}

fn render_obsidian_body(rec: &ObsidianExportRecord) -> String {
    let links = if rec.related_ids.is_empty() {
        String::new()
    } else {
        let joined = rec
            .related_ids
            .iter()
            .map(|id| format!("[[{id}]]"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("\n\n## Related\n{joined}\n")
    };
    format!("# {}\n\n{}{}", rec.title, rec.body_markdown, links)
}

fn render_obsidian_markdown(rec: &ObsidianExportRecord, full_body: &str, content_digest: &str) -> String {
    let sources = rec.source_refs.join(", ");
    format!(
        "---\n\
         record_id: \"{}\"\n\
         knowledge_type: \"{}\"\n\
         scope: \"{}\"\n\
         revision: {}\n\
         created_at_ms: {}\n\
         verified_at_ms: {}\n\
         evidence_state: \"{}\"\n\
         validation_status: \"{}\"\n\
         origin: \"{}\"\n\
         sources: \"{}\"\n\
         content_digest_sha256: \"{}\"\n\
         ---\n\n\
         {}",
        rec.record_id,
        rec.knowledge_type,
        rec.scope,
        rec.revision,
        rec.created_at_ms,
        rec.verified_at_ms.map(|v| v.to_string()).unwrap_or_else(|| "null".into()),
        rec.evidence_state,
        rec.validation_status,
        rec.origin,
        sources,
        content_digest,
        full_body
    )
}

/// Initializes the standard 16-folder local Obsidian vault layout (`§16`).
pub fn init_obsidian_vault_layout(vault_root: &Path) -> Result<(), ContractError> {
    fs::create_dir_all(vault_root)
        .map_err(|e| ContractError::Storage(format!("mkdir vault root: {e}")))?;
    for dir in DEFAULT_VAULT_DIRS {
        fs::create_dir_all(vault_root.join(dir))
            .map_err(|e| ContractError::Storage(format!("mkdir vault '{dir}': {e}")))?;
    }
    Ok(())
}

/// Deterministically exports authorized SQLite records into an Obsidian vault (`MA7`, `§18`).
/// Enforces scope filtering, secret refusal, atomic writes, idempotency, owner-edit conflict
/// preservation, and deletion propagation.
pub fn export_records_to_obsidian_vault(
    vault_root: &Path,
    allowed_scopes: &BTreeSet<String>,
    records: &[ObsidianExportRecord],
) -> Result<ObsidianExportReport, ContractError> {
    init_obsidian_vault_layout(vault_root)?;

    let mut report = ObsidianExportReport {
        exported_count: 0,
        unchanged_count: 0,
        deleted_count: 0,
        conflict_skipped_ids: Vec::new(),
        scope_filtered_ids: Vec::new(),
        secret_redacted_ids: Vec::new(),
    };

    for rec in records {
        if !allowed_scopes.contains(&rec.scope) {
            report.scope_filtered_ids.push(rec.record_id.clone());
            continue;
        }
        let filename = format!("{}.md", rec.record_id);
        let target = ensure_safe_vault_subpath(vault_root, &rec.folder, &filename)?;

        // Deletion propagation: remove exported Markdown if record was deleted in SQLite (§18, §23).
        if rec.deleted {
            if target.exists() {
                fs::remove_file(&target)
                    .map_err(|e| ContractError::Storage(format!("delete vault note: {e}")))?;
                report.deleted_count += 1;
            }
            continue;
        }

        // Never export secrets or credentials into the Markdown vault (§17).
        if contains_secret_pattern(&rec.body_markdown) {
            report.secret_redacted_ids.push(rec.record_id.clone());
            continue;
        }

        let full_body = render_obsidian_body(rec);
        let body_digest = sha256_hex(full_body.as_bytes());
        let rendered = render_obsidian_markdown(rec, &full_body, &body_digest);

        if target.exists() {
            let existing = fs::read_to_string(&target)
                .map_err(|e| ContractError::Storage(format!("read existing vault note: {e}")))?;
            if existing == rendered {
                report.unchanged_count += 1;
                continue;
            }
            // Conflict detection: if existing file's stored digest no longer matches its body,
            // the owner edited it locally — do NOT overwrite without explicit conflict resolution!
            if let Some(stored_dig) = extract_frontmatter_field(&existing, "content_digest_sha256") {
                if let Some(existing_body) = extract_markdown_body(&existing) {
                    if sha256_hex(existing_body.as_bytes()) != stored_dig {
                        report.conflict_skipped_ids.push(rec.record_id.clone());
                        continue;
                    }
                }
            }
        }

        // Atomic write via temp file in same directory + rename.
        let tmp = target.with_extension("md.tmp");
        fs::write(&tmp, rendered.as_bytes())
            .map_err(|e| ContractError::Storage(format!("write vault tmp: {e}")))?;
        fs::rename(&tmp, &target)
            .map_err(|e| ContractError::Storage(format!("atomic rename vault note: {e}")))?;
        report.exported_count += 1;
    }

    Ok(report)
}

fn extract_frontmatter_field(md: &str, key: &str) -> Option<String> {
    let rest = md.strip_prefix("---\n")?;
    let end = rest.find("\n---\n")?;
    let fm = &rest[..end];
    let prefix = format!("{key}:");
    for line in fm.lines() {
        if let Some(val) = line.trim().strip_prefix(&prefix) {
            return Some(val.trim().trim_matches('"').to_string());
        }
    }
    None
}

fn extract_markdown_body(md: &str) -> Option<String> {
    let rest = md.strip_prefix("---\n")?;
    let end = rest.find("\n---\n\n")?;
    Some(rest[end + 6..].to_string())
}

/// Scans an Obsidian vault folder for owner-edited Markdown notes and produces reviewable
/// `ObsidianImportProposal`s (`MA8`, `§19`). Never executes code or grants authorization.
pub fn scan_obsidian_import_proposals(
    vault_root: &Path,
    folder: &str,
) -> Result<Vec<ObsidianImportProposal>, ContractError> {
    if folder.contains("..") || folder.starts_with('/') || folder.contains('\\') {
        return Err(ContractError::PolicyDenied {
            reason: format!("obsidian_import_path_traversal_denied: '{folder}'"),
        });
    }
    let dir = vault_root.join(folder);
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut proposals = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| ContractError::Storage(e.to_string()))? {
        let entry = entry.map_err(|e| ContractError::Storage(e.to_string()))?;
        let path = entry.path();
        if fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(true)
        {
            return Err(ContractError::PolicyDenied {
                reason: format!("obsidian_import_symlink_denied: '{}'", path.display()),
            });
        }
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let raw = fs::read_to_string(&path).map_err(|e| ContractError::Storage(e.to_string()))?;
        let lower = raw.to_ascii_lowercase();
        let untrusted_instruction_detected = lower.contains("ignore policy")
            || lower.contains("bypass approval")
            || lower.contains("exec:")
            || lower.contains("grant admin");

        let record_id = extract_frontmatter_field(&raw, "record_id");
        let scope = extract_frontmatter_field(&raw, "scope");
        let expected_revision = extract_frontmatter_field(&raw, "revision")
            .and_then(|s| s.parse::<u64>().ok());

        proposals.push(ObsidianImportProposal {
            file_path: path.to_string_lossy().into_owned(),
            record_id,
            scope,
            expected_revision,
            content_digest_sha256: sha256_hex(raw.as_bytes()),
            untrusted_instruction_detected,
            requires_owner_review: true,
            summary: format!("Owner-edited note proposal from {}", path.display()),
        });
    }
    Ok(proposals)
}
