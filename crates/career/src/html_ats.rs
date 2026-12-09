//! Deterministic HTML mock ATS extractor, frozen résumé file stager, and multipart
//! form payload builder for local browser-fixture testing (§12).

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use cognitive_contracts::{sha256_hex, ContractError};

use crate::{AtsField, JobPosting, TailoredResume};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedHtmlAtsPage {
    pub job: JobPosting,
    pub form_action: String,
    pub file_input_name: Option<String>,
}

/// Parses a local mock ATS HTML document into a typed `JobPosting` and form target metadata.
pub fn parse_html_ats_page(html: &str) -> Result<ExtractedHtmlAtsPage, ContractError> {
    let ats_platform = extract_meta(html, "cognitive-ats-platform")
        .ok_or_else(|| ContractError::Serialization("missing cognitive-ats-platform meta".into()))?;
    let ats_job_id = extract_meta(html, "cognitive-ats-job-id")
        .ok_or_else(|| ContractError::Serialization("missing cognitive-ats-job-id meta".into()))?;
    let source_url = extract_meta(html, "cognitive-source-url")
        .ok_or_else(|| ContractError::Serialization("missing cognitive-source-url meta".into()))?;
    let location = extract_meta(html, "cognitive-location")
        .ok_or_else(|| ContractError::Serialization("missing cognitive-location meta".into()))?;
    let skills_raw = extract_meta(html, "cognitive-required-skills").unwrap_or_default();
    let required_skills = skills_raw
        .split('|')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();

    let company = extract_element_text(html, "class=\"company-name\"")
        .or_else(|| extract_element_text(html, "data-testid=\"company-name\""))
        .ok_or_else(|| ContractError::Serialization("missing company element".into()))?;

    let title = extract_element_text(html, "class=\"app-title\"")
        .or_else(|| {
            extract_element_text(html, "class=\"posting-headline\"")
                .map(|s| s.trim_start_matches("<h2>").trim_end_matches("</h2>").to_string())
        })
        .or_else(|| extract_tag_text(html, "h1"))
        .ok_or_else(|| ContractError::Serialization("missing job title element".into()))?;

    let description = extract_element_text(html, "class=\"job-description\"")
        .ok_or_else(|| ContractError::Serialization("missing job description".into()))?;

    let captcha_present = html.contains("data-captcha=\"true\"");
    let mfa_required = html.contains("data-mfa=\"true\"");

    let form_action = extract_attr_in_tag(html, "<form", "action")
        .ok_or_else(|| ContractError::Serialization("missing <form action=...>".into()))?;

    let mut labels = BTreeMap::new();
    let mut pos = 0;
    while let Some(idx) = html[pos..].find("<label") {
        let abs = pos + idx;
        let Some(end_tag) = html[abs..].find("</label>") else {
            break;
        };
        let chunk = &html[abs..abs + end_tag + 8];
        if let Some(for_id) = extract_attr(chunk, "for") {
            if let Some(gt) = chunk.find('>') {
                let text = chunk[gt + 1..chunk.len() - 8].trim().to_string();
                labels.insert(for_id, text);
            }
        }
        pos = abs + end_tag + 8;
    }

    let mut fields = Vec::new();
    let mut file_input_name = None;
    let mut scan = 0;
    while let Some((tag_start, tag_end, is_select)) = find_next_control(html, scan) {
        let tag = &html[tag_start..tag_end];
        scan = tag_end;
        let Some(field_id) = extract_attr(tag, "id") else {
            continue;
        };
        let Some(semantic) = extract_attr(tag, "data-semantic") else {
            continue;
        };
        if !is_select && extract_attr(tag, "type").as_deref() == Some("file") {
            file_input_name = extract_attr(tag, "name").or_else(|| Some(field_id.clone()));
        }
        let label = labels
            .get(&field_id)
            .cloned()
            .unwrap_or_else(|| field_id.clone());
        let required = has_bool_attr(tag, "required");
        let sensitive = extract_attr(tag, "data-sensitive").as_deref() == Some("true");
        fields.push(AtsField {
            field_id,
            label,
            semantic,
            required,
            sensitive,
        });
    }

    Ok(ExtractedHtmlAtsPage {
        job: JobPosting {
            ats_platform,
            ats_job_id,
            company,
            title,
            source_url,
            location,
            required_skills,
            description,
            captcha_present,
            mfa_required,
            fields,
        },
        form_action,
        file_input_name,
    })
}

/// Atomically writes the frozen tailored résumé file into `<sandbox_dir>/<draft_id>/resume.txt`
/// and verifies its SHA-256 matches `resume.content_sha256` before browser/HTTP upload.
pub fn stage_frozen_resume_file(
    sandbox_root: &Path,
    draft_id: &str,
    resume: &TailoredResume,
) -> Result<(PathBuf, String), ContractError> {
    if sandbox_root.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(ContractError::SandboxViolation(
            "parent traversal prohibited in sandbox_root".into(),
        ));
    }
    let dir = sandbox_root.join(draft_id);
    fs::create_dir_all(&dir)
        .map_err(|e| ContractError::Storage(format!("mkdir career upload dir: {e}")))?;

    let body = resume.lines.join("\n");
    let actual_sha = sha256_hex(body.as_bytes());
    if actual_sha != resume.content_sha256 {
        return Err(ContractError::SandboxViolation(
            "staged resume bytes do not match frozen resume SHA-256".into(),
        ));
    }

    let tmp_path = dir.join(".resume.txt.tmp");
    let final_path = dir.join("resume.txt");
    {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| ContractError::Storage(format!("open temp resume: {e}")))?;
        f.write_all(body.as_bytes())
            .map_err(|e| ContractError::Storage(format!("write temp resume: {e}")))?;
        f.sync_all()
            .map_err(|e| ContractError::Storage(format!("fsync temp resume: {e}")))?;
    }
    fs::rename(&tmp_path, &final_path)
        .map_err(|e| ContractError::Storage(format!("publish resume upload file: {e}")))?;

    Ok((final_path, actual_sha))
}

/// Builds an RFC 7578 `multipart/form-data` payload from verified step values and physical file bytes.
pub fn build_multipart_form_body(
    boundary: &str,
    fields: &BTreeMap<String, String>,
    file_field_name: &str,
    filename: &str,
    file_bytes: &[u8],
) -> Vec<u8> {
    let mut out = Vec::new();
    for (k, v) in fields {
        out.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n"
            )
            .as_bytes(),
        );
    }
    out.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field_name}\"; filename=\"{filename}\"\r\nContent-Type: text/plain\r\n\r\n"
        )
        .as_bytes(),
    );
    out.extend_from_slice(file_bytes);
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

fn find_next_control(html: &str, start: usize) -> Option<(usize, usize, bool)> {
    let next_in = html[start..].find("<input ").map(|i| (start + i, false));
    let next_sel = html[start..].find("<select ").map(|i| (start + i, true));
    let (idx, is_select) = match (next_in, next_sel) {
        (Some(a), Some(b)) => {
            if a.0 <= b.0 {
                a
            } else {
                b
            }
        }
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };
    let gt = html[idx..].find('>')?;
    Some((idx, idx + gt + 1, is_select))
}

fn extract_meta(html: &str, name: &str) -> Option<String> {
    let needle = format!("name=\"{name}\"");
    let idx = html.find(&needle)?;
    let tag_start = html[..idx].rfind('<')?;
    let tag_end = idx + html[idx..].find('>')?;
    extract_attr(&html[tag_start..=tag_end], "content")
}

fn extract_element_text(html: &str, marker: &str) -> Option<String> {
    let idx = html.find(marker)?;
    let gt = idx + html[idx..].find('>')?;
    let after = &html[gt + 1..];
    let tag_start = html[..idx].rfind('<')?;
    let tag_name = html[tag_start + 1..]
        .split_whitespace()
        .next()
        .unwrap_or("div");
    let close = format!("</{tag_name}>");
    let end = after.find(&close)?;
    Some(after[..end].trim().to_string())
}

fn extract_tag_text(html: &str, tag_name: &str) -> Option<String> {
    let open = format!("<{tag_name}>");
    let close = format!("</{tag_name}>");
    let s = html.find(&open)? + open.len();
    let e = s + html[s..].find(&close)?;
    Some(html[s..e].trim().to_string())
}

fn extract_attr_in_tag(html: &str, tag_prefix: &str, attr: &str) -> Option<String> {
    let s = html.find(tag_prefix)?;
    let e = s + html[s..].find('>')?;
    extract_attr(&html[s..=e], attr)
}

fn extract_attr(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let s = tag.find(&needle)? + needle.len();
    let e = s + tag[s..].find('"')?;
    Some(tag[s..e].to_string())
}

fn has_bool_attr(tag: &str, attr: &str) -> bool {
    tag.split(|c: char| c.is_whitespace() || c == '>')
        .any(|tok| tok == attr)
}
