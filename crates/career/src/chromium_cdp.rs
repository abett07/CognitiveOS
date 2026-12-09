//! Read-only headless Chromium / Chromium-browser ATS DOM preview adapter (§12, Phase 7/11).
//! Strictly restricted to loopback HTTP URLs (`127.0.0.1` / `localhost`) for safe verification;
//! never submits external forms or navigates off-host.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChromiumDomPreview {
    pub chromium_path: String,
    pub url: String,
    pub title: String,
    pub form_count: usize,
    pub field_names: Vec<String>,
    pub dom_sha256: String,
    pub dom_bytes: usize,
}

pub fn find_chromium_binary() -> Option<PathBuf> {
    let candidates = [
        "/snap/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/chromium",
        "/usr/bin/google-chrome",
        "chromium",
        "chromium-browser",
    ];
    for cand in candidates {
        let p = PathBuf::from(cand);
        if p.is_absolute() && p.is_file() {
            return Some(p);
        }
        if let Ok(status) = Command::new(cand)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            if status.success() {
                return Some(p);
            }
        }
    }
    None
}

fn validate_loopback_preview_url(url: &str) -> Result<(), ContractError> {
    let lower = url.trim().to_ascii_lowercase();
    let ok = lower.starts_with("http://127.0.0.1:")
        || lower == "http://127.0.0.1"
        || lower.starts_with("http://localhost:")
        || lower == "http://localhost";
    if !ok {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "chromium preview refused non-loopback URL '{url}' without explicit live browser grant"
            ),
        });
    }
    Ok(())
}

fn extract_title(dom: &str) -> String {
    let lower = dom.to_ascii_lowercase();
    if let (Some(start), Some(end)) = (lower.find("<title>"), lower.find("</title>")) {
        if end > start + 7 {
            return dom[start + 7..end].trim().to_string();
        }
    }
    String::new()
}

fn extract_field_names(dom: &str) -> Vec<String> {
    let mut names = Vec::new();
    for tag in ["<input", "<textarea", "<select"] {
        let mut cursor = dom;
        let lower_dom = dom.to_ascii_lowercase();
        let mut offset = 0usize;
        while let Some(pos) = lower_dom[offset..].find(tag) {
            let abs = offset + pos;
            let rest = &cursor[abs..];
            let gt = match rest.find('>') {
                Some(i) => i,
                None => break,
            };
            let fragment = &rest[..gt];
            let frag_lower = fragment.to_ascii_lowercase();
            if let Some(np) = frag_lower.find("name=\"") {
                let val_start = np + 6;
                if let Some(end_q) = fragment[val_start..].find('"') {
                    let fname = fragment[val_start..val_start + end_q].trim();
                    if !fname.is_empty() && !names.iter().any(|n| n == fname) {
                        names.push(fname.to_string());
                    }
                }
            } else if let Some(np) = frag_lower.find("name='") {
                let val_start = np + 6;
                if let Some(end_q) = fragment[val_start..].find('\'') {
                    let fname = fragment[val_start..val_start + end_q].trim();
                    if !fname.is_empty() && !names.iter().any(|n| n == fname) {
                        names.push(fname.to_string());
                    }
                }
            }
            offset = abs + gt + 1;
            cursor = dom;
        }
    }
    names
}

/// Renders a local loopback ATS/dashboard page with real headless Chromium (`--dump-dom`)
/// without clicking any submit controls, returning inspected form structure and DOM SHA-256.
pub fn render_loopback_ats_preview(
    url: &str,
    timeout_secs: u64,
) -> Result<ChromiumDomPreview, ContractError> {
    validate_loopback_preview_url(url)?;
    let bin = find_chromium_binary().ok_or_else(|| {
        ContractError::NotFound("chromium or chromium-browser binary not found".into())
    })?;

    let mut child = Command::new(&bin)
        .arg("--headless=new")
        .arg("--no-sandbox")
        .arg("--disable-gpu")
        .arg("--disable-extensions")
        .arg("--dump-dom")
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ContractError::Storage(format!("spawn chromium '{}': {e}", bin.display())))?;

    let deadline = Instant::now() + Duration::from_secs(timeout_secs.clamp(3, 60));
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ContractError::Storage(format!(
                        "chromium preview timed out after {timeout_secs}s"
                    )));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                return Err(ContractError::Storage(format!("wait chromium: {e}")));
            }
        }
    }

    let out = child
        .wait_with_output()
        .map_err(|e| ContractError::Storage(format!("read chromium output: {e}")))?;
    if !out.status.success() {
        return Err(ContractError::Storage(format!(
            "chromium exited {} ({})",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    let dom = String::from_utf8_lossy(&out.stdout).into_owned();
    let lower = dom.to_ascii_lowercase();
    let form_count = lower.matches("<form").count();
    let title = extract_title(&dom);
    let field_names = extract_field_names(&dom);
    let dom_sha256 = sha256_hex(dom.as_bytes());
    let dom_bytes = dom.len();

    Ok(ChromiumDomPreview {
        chromium_path: bin.display().to_string(),
        url: url.to_string(),
        title,
        form_count,
        field_names,
        dom_sha256,
        dom_bytes,
    })
}
