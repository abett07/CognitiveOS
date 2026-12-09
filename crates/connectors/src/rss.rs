//! Opt-in RSS / Atom feed reader (`INT-05`) feeding `DurableStore::ingest_research_source`.

use cognitive_contracts::ContractError;
use cognitive_memory::research_and_projects::ResearchIngestResult;
use cognitive_memory::DurableStore;
use serde::{Deserialize, Serialize};

use crate::{
    build_client, check_connector_action, read_bounded_text, resolve_url, validate_allowed_url,
    ConnectorHttpConfig,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedItem {
    pub title: String,
    pub link: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RssSyncReport {
    pub feed_url: String,
    pub items_parsed: usize,
    pub results: Vec<ResearchIngestResult>,
}

fn extract_tag(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start_open = block.find(&open)?;
    let after_open = &block[start_open + open.len()..];
    let gt = after_open.find('>')?;
    let body_start = &after_open[gt + 1..];
    let end = body_start.find(&close)?;
    let inner = body_start[..end].trim();
    let cleaned = inner
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(inner)
        .trim();
    Some(cleaned.to_string())
}

fn extract_atom_link(block: &str) -> Option<String> {
    if let Some(href_idx) = block.find("<link") {
        let slice = &block[href_idx..];
        let gt = slice.find('>')?;
        let tag_head = &slice[..gt];
        if let Some(attr) = tag_head.find("href=\"") {
            let rest = &tag_head[attr + 6..];
            let end_q = rest.find('"')?;
            return Some(rest[..end_q].to_string());
        }
    }
    extract_tag(block, "link")
}

pub fn parse_rss_or_atom(xml: &str) -> Vec<FeedItem> {
    let mut items = Vec::new();
    let mut cursor = xml;
    while let Some(pos) = cursor.find("<item") {
        let rest = &cursor[pos..];
        if let Some(end) = rest.find("</item>") {
            let block = &rest[..end + 7];
            let title = extract_tag(block, "title").unwrap_or_else(|| "Untitled".into());
            let link = extract_tag(block, "link").unwrap_or_default();
            let summary = extract_tag(block, "description")
                .or_else(|| extract_tag(block, "summary"))
                .unwrap_or_else(|| title.clone());
            if !link.is_empty() {
                items.push(FeedItem {
                    title,
                    link,
                    summary,
                });
            }
            cursor = &rest[end + 7..];
        } else {
            break;
        }
    }
    if items.is_empty() {
        let mut atom_cur = xml;
        while let Some(pos) = atom_cur.find("<entry") {
            let rest = &atom_cur[pos..];
            if let Some(end) = rest.find("</entry>") {
                let block = &rest[..end + 8];
                let title = extract_tag(block, "title").unwrap_or_else(|| "Untitled".into());
                let link = extract_atom_link(block).unwrap_or_default();
                let summary = extract_tag(block, "summary")
                    .or_else(|| extract_tag(block, "content"))
                    .unwrap_or_else(|| title.clone());
                if !link.is_empty() {
                    items.push(FeedItem {
                        title,
                        link,
                        summary,
                    });
                }
                atom_cur = &rest[end + 8..];
            } else {
                break;
            }
        }
    }
    items
}

pub fn sync_rss_or_atom_feed(
    store: &mut DurableStore,
    cfg: &ConnectorHttpConfig,
    feed_path_or_url: &str,
    scope: &str,
    now_ms: i64,
) -> Result<RssSyncReport, ContractError> {
    check_connector_action(store, cfg, scope, false, false, None)?;
    let url = resolve_url(&cfg.base_url, feed_path_or_url);
    validate_allowed_url(&url, &cfg.allowed_hosts)?;

    let client = build_client(cfg.timeout_ms)?;
    let mut req = client.get(&url);
    if let Some(tok) = &cfg.auth_token {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .map_err(|e| ContractError::Storage(format!("rss fetch '{url}': {e}")))?;
    let body = read_bounded_text(resp, cfg.max_response_bytes)?;
    let items = parse_rss_or_atom(&body);

    let mut results = Vec::with_capacity(items.len());
    for item in &items {
        let excerpt = format!("{} — {}", item.title, item.summary);
        let res = store.ingest_research_source(scope, &item.link, now_ms, &excerpt, now_ms)?;
        results.push(res);
    }
    store.record_connector_health(
        &cfg.connector_id,
        &format!("ok:rss:{}", results.len()),
        now_ms,
    )?;

    Ok(RssSyncReport {
        feed_url: url,
        items_parsed: items.len(),
        results,
    })
}
