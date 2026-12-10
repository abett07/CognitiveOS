//! ASDA10 Experiment 2 — Selector-Resilient Multi-Page Browser Workflow Skill Engine.
//!
//! Executes declarative, deterministic, zero-LLM multi-page HTML extraction skills over
//! `fetch_bounded_http_text` (ZERO cookies, ZERO credentials, bounded bytes & page count,
//! cycle detection, automatic fallback selector recovery, and fail-closed required-field checks).

use std::collections::{BTreeMap, BTreeSet};

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

use crate::asda_vertical_slice::fetch_bounded_http_text;

/// Declarative selector specification for a single extracted field, with ordered
/// fallback recovery when upstream page CSS classes change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldSelectorSpec {
    pub field_name: String,
    pub primary_class: String,
    pub fallback_data_attr: String,
    pub fallback_label_prefix: String,
    pub required: bool,
}

/// Declarative, deterministic multi-page browser workflow skill artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserWorkflowSkill {
    pub skill_id: String,
    pub version: String,
    pub item_block_markers: Vec<String>,
    pub fields: Vec<FieldSelectorSpec>,
    pub next_page_rel: String,
    pub max_pages: usize,
    pub max_bytes_per_page: usize,
    pub timeout_ms: u64,
    pub requires_llm_at_runtime: bool,
}

impl BrowserWorkflowSkill {
    /// Returns the deterministic SHA-256 hex digest of this skill specification.
    pub fn digest_sha256(&self) -> String {
        let serialized = serde_json::to_vec(self).unwrap_or_default();
        sha256_hex(&serialized)
    }

    /// Extracts untrusted fields from an already collected page. The URL labels
    /// the output, and links in the page are never followed here.
    pub fn extract_items(
        &self,
        page_url: &str,
        html: &str,
    ) -> Result<Vec<ExtractedItem>, ContractError> {
        self.validate_selectors()?;
        if self.max_bytes_per_page == 0 || html.len() > self.max_bytes_per_page {
            return Err(ContractError::PolicyDenied {
                reason: "browser_workflow_page_exceeds_byte_budget".into(),
            });
        }
        let (marker_idx, marker) = self
            .item_block_markers
            .iter()
            .enumerate()
            .find(|(_, marker)| !marker.is_empty() && html.contains(marker.as_str()))
            .ok_or_else(|| {
                ContractError::InvalidState("browser workflow item markers missing".into())
            })?;

        html.split(marker.as_str())
            .skip(1)
            .map(|block| {
                let mut fields = BTreeMap::new();
                let mut fallbacks = usize::from(marker_idx > 0);
                for spec in &self.fields {
                    let primary = extract_by_class(block, &spec.primary_class);
                    let value = primary.or_else(|| {
                        let fallback = extract_by_data_attr(block, &spec.fallback_data_attr)
                            .or_else(|| extract_by_label_prefix(block, &spec.fallback_label_prefix));
                        fallbacks += usize::from(fallback.is_some());
                        fallback
                    });
                    if value.is_none() && spec.required {
                        return Err(ContractError::InvalidState(format!(
                            "required field '{}' missing on page '{}' after trying primary and fallback selectors",
                            spec.field_name, page_url
                        )));
                    }
                    fields.insert(spec.field_name.clone(), value);
                }
                Ok(ExtractedItem {
                    page_url: page_url.into(),
                    fields,
                    selector_fallbacks_used: fallbacks,
                })
            })
            .collect()
    }

    fn validate_selectors(&self) -> Result<(), ContractError> {
        if self.requires_llm_at_runtime {
            return Err(ContractError::PolicyDenied {
                reason: "browser_workflow_requires_llm".into(),
            });
        }
        if self.item_block_markers.is_empty() || self.fields.is_empty() {
            return Err(ContractError::InvalidState(
                "browser workflow skill requires item markers and fields".into(),
            ));
        }
        Ok(())
    }
}

/// A single item extracted from a page by a `BrowserWorkflowSkill`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedItem {
    pub page_url: String,
    pub fields: BTreeMap<String, Option<String>>,
    pub selector_fallbacks_used: usize,
}

/// Summary report produced by executing a `BrowserWorkflowSkill` across one or more pages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserWorkflowRunReport {
    pub pages_visited: usize,
    pub items: Vec<ExtractedItem>,
    pub total_fallbacks_used: usize,
    pub missing_optional_fields: usize,
    pub output_digest_sha256: String,
}

/// Executes a declarative multi-page browser workflow skill against `host:port` starting at
/// `start_path`. Uses `fetch_bounded_http_text` (ZERO cookies, ZERO credentials, bounded bytes),
/// enforces `max_pages` and cycle detection on visited paths, automatically falls back across
/// item block markers and field selectors on layout drift, and fails closed if any `required`
/// field cannot be extracted.
pub fn execute_browser_workflow_skill(
    host: &str,
    port: u16,
    start_path: &str,
    skill: &BrowserWorkflowSkill,
) -> Result<BrowserWorkflowRunReport, ContractError> {
    if skill.max_pages == 0 {
        return Err(ContractError::InvalidState(
            "browser workflow skill max_pages must be > 0".into(),
        ));
    }
    skill.validate_selectors()?;

    let mut visited_paths: BTreeSet<String> = BTreeSet::new();
    let mut next_path = Some(start_path.to_string());
    let mut pages_visited = 0usize;
    let mut items: Vec<ExtractedItem> = Vec::new();
    let mut total_fallbacks_used = 0usize;
    let mut missing_optional_fields = 0usize;

    while let Some(current_path) = next_path.take() {
        if pages_visited >= skill.max_pages {
            break;
        }
        if !visited_paths.insert(current_path.clone()) {
            // Cycle detected on already-visited path; stop traversal cleanly.
            break;
        }

        let response = fetch_bounded_http_text(
            host,
            port,
            &current_path,
            skill.max_bytes_per_page,
            skill.timeout_ms,
        )?;
        pages_visited += 1;

        let page_url = format!("http://{host}:{port}{current_path}");
        let html = response.body.as_str();

        for item in skill.extract_items(&page_url, html)? {
            total_fallbacks_used += item.selector_fallbacks_used;
            missing_optional_fields += item.fields.values().filter(|value| value.is_none()).count();
            items.push(item);
        }

        if pages_visited < skill.max_pages {
            if let Some(candidate_next) = extract_next_page_href(html, &skill.next_page_rel) {
                if candidate_next.starts_with('/') && !visited_paths.contains(&candidate_next) {
                    next_path = Some(candidate_next);
                }
            }
        }
    }

    let output_digest_sha256 = sha256_hex(&serde_json::to_vec(&items).unwrap_or_default());

    Ok(BrowserWorkflowRunReport {
        pages_visited,
        items,
        total_fallbacks_used,
        missing_optional_fields,
        output_digest_sha256,
    })
}

fn extract_tag_text_by_attr(block: &str, attr_pattern: &str) -> Option<String> {
    let mut search_from = 0usize;
    while let Some(rel_idx) = block[search_from..].find(attr_pattern) {
        let attr_end = search_from + rel_idx + attr_pattern.len();
        let after_attr = &block[attr_end..];
        if let Some(gt_idx) = after_attr.find('>') {
            // Ensure we did not cross into another tag before finding '>'.
            if !after_attr[..gt_idx].contains('<') {
                let content_start = attr_end + gt_idx + 1;
                let rest = &block[content_start..];
                let content_end = rest.find('<').unwrap_or(rest.len());
                let text = rest[..content_end].trim();
                if !text.is_empty() {
                    return Some(text.to_string());
                }
            }
        }
        search_from = attr_end;
    }
    None
}

fn extract_by_class(block: &str, primary_class: &str) -> Option<String> {
    let cls = primary_class.trim();
    if cls.is_empty() {
        return None;
    }
    let pattern = format!("class=\"{cls}\"");
    extract_tag_text_by_attr(block, &pattern)
}

fn extract_by_data_attr(block: &str, fallback_data_attr: &str) -> Option<String> {
    let attr = fallback_data_attr.trim();
    if attr.is_empty() {
        return None;
    }
    let pattern = format!("data-field=\"{attr}\"");
    extract_tag_text_by_attr(block, &pattern)
}

fn extract_by_label_prefix(block: &str, fallback_label_prefix: &str) -> Option<String> {
    let trimmed = fallback_label_prefix.trim();
    if trimmed.is_empty() {
        return None;
    }
    let needle = if trimmed.ends_with(':') {
        trimmed.to_string()
    } else {
        format!("{trimmed}:")
    };
    let pos = block.find(&needle)?;
    let after = &block[pos + needle.len()..];
    let end = after
        .find(['<', '\n', '\r'])
        .unwrap_or(after.len());
    let value = after[..end].trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn extract_next_page_href(html: &str, next_page_rel: &str) -> Option<String> {
    let rel = next_page_rel.trim();
    if rel.is_empty() {
        return None;
    }
    let rel_needle = format!("rel=\"{rel}\"");
    let mut cursor = 0usize;
    while let Some(rel_a) = html[cursor..].find("<a") {
        let tag_start = cursor + rel_a;
        let after_a = &html[tag_start + 2..];
        let is_anchor = after_a
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_whitespace());
        if !is_anchor {
            cursor = tag_start + 2;
            continue;
        }
        let Some(gt_rel) = after_a.find('>') else {
            break;
        };
        let tag_slice = &after_a[..gt_rel];
        if tag_slice.contains(&rel_needle) {
            if let Some(href) = extract_quoted_attr(tag_slice, "href") {
                return Some(href);
            }
        }
        cursor = tag_start + 2 + gt_rel + 1;
    }
    None
}

fn extract_quoted_attr(tag_slice: &str, attr_name: &str) -> Option<String> {
    let needle = format!("{attr_name}=\"");
    let start = tag_slice.find(&needle)? + needle.len();
    let rest = &tag_slice[start..];
    let end = rest.find('"')?;
    let val = rest[..end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn sample_skill() -> BrowserWorkflowSkill {
        BrowserWorkflowSkill {
            skill_id: "unit_catalog_skill".to_string(),
            version: "v1".to_string(),
            item_block_markers: vec![
                "class=\"job-card\"".to_string(),
                "data-item=\"listing\"".to_string(),
            ],
            fields: vec![
                FieldSelectorSpec {
                    field_name: "title".to_string(),
                    primary_class: "job-title".to_string(),
                    fallback_data_attr: "title".to_string(),
                    fallback_label_prefix: "Title:".to_string(),
                    required: true,
                },
                FieldSelectorSpec {
                    field_name: "salary".to_string(),
                    primary_class: "job-salary".to_string(),
                    fallback_data_attr: "salary".to_string(),
                    fallback_label_prefix: "Salary:".to_string(),
                    required: false,
                },
            ],
            next_page_rel: "next".to_string(),
            max_pages: 4,
            max_bytes_per_page: 32 * 1024,
            timeout_ms: 2_000,
            requires_llm_at_runtime: false,
        }
    }

    #[test]
    fn skill_digest_is_deterministic_and_sensitive_to_changes() {
        let s1 = sample_skill();
        let mut s2 = sample_skill();
        assert_eq!(s1.digest_sha256(), s2.digest_sha256());
        s2.version = "v2".to_string();
        assert_ne!(s1.digest_sha256(), s2.digest_sha256());
    }

    #[test]
    fn missing_required_field_fails_closed() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let body = "<div class=\"job-card\"><span class=\"job-salary\">$100k</span></div>";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let err = execute_browser_workflow_skill("127.0.0.1", port, "/broken", &sample_skill())
            .expect_err("missing required title must fail closed");
        handle.join().unwrap();
        assert!(matches!(err, ContractError::InvalidState(_)));
    }

    #[test]
    fn pagination_cycle_detection_terminates_without_refetching() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            // Serve exactly 2 pages where page2 links back to page1.
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let body = if req.contains("GET /p1 ") {
                        "<div class=\"job-card\"><h2 class=\"job-title\">Role A</h2></div><a rel=\"next\" href=\"/p2\">Next</a>"
                    } else {
                        "<div class=\"job-card\"><h2 class=\"job-title\">Role B</h2></div><a href=\"/p1\" rel=\"next\">Back</a>"
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let report = execute_browser_workflow_skill("127.0.0.1", port, "/p1", &sample_skill())
            .expect("cycle detection should terminate cleanly");
        handle.join().unwrap();
        assert_eq!(report.pages_visited, 2);
        assert_eq!(report.items.len(), 2);
        assert_eq!(report.missing_optional_fields, 2);
    }
}
