//! Opt-in CalDAV / `.ics` VEVENT parser & sync adapter (`INT-04`, `PERS-02`).

use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_memory::sync_assistant::{CalendarSyncReport, SyntheticCalendarEvent};
use cognitive_memory::DurableStore;

use crate::{
    build_client, check_connector_action, read_bounded_text, resolve_url, validate_allowed_url,
    ConnectorHttpConfig,
};

fn parse_ics_utc_ms(raw: &str) -> Option<i64> {
    // Supports `YYYYMMDDTHHMMSSZ` or `YYYYMMDDTHHMMSS` (interpreted as UTC epoch ms via Howard Hinnant's civil-from-days formula).
    let cleaned = raw.trim().trim_end_matches('Z');
    let (date_part, time_part) = cleaned.split_once('T')?;
    if date_part.len() != 8 || time_part.len() < 6 {
        return None;
    }
    let y: i64 = date_part[0..4].parse().ok()?;
    let m: i64 = date_part[4..6].parse().ok()?;
    let d: i64 = date_part[6..8].parse().ok()?;
    let hh: i64 = time_part[0..2].parse().ok()?;
    let mm: i64 = time_part[2..4].parse().ok()?;
    let ss: i64 = time_part[4..6].parse().ok()?;

    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hh * 3_600 + mm * 60 + ss;
    Some(secs * 1_000)
}

pub fn parse_ics_events(ics_text: &str) -> Vec<SyntheticCalendarEvent> {
    let mut events = Vec::new();
    let mut in_event = false;
    let mut uid = String::new();
    let mut summary = String::new();
    let mut dtstart_ms: Option<i64> = None;
    let mut dtend_ms: Option<i64> = None;

    for raw_line in ics_text.lines() {
        let line = raw_line.trim();
        if line == "BEGIN:VEVENT" {
            in_event = true;
            uid.clear();
            summary.clear();
            dtstart_ms = None;
            dtend_ms = None;
            continue;
        }
        if line == "END:VEVENT" {
            if in_event {
                if let (Some(st), Some(en)) = (dtstart_ms, dtend_ms) {
                    let ext_id = if uid.is_empty() {
                        format!("ics-{}", &sha256_hex(summary.as_bytes())[..12])
                    } else {
                        uid.clone()
                    };
                    let delivery_id = format!("dlv-{ext_id}-{st}");
                    events.push(SyntheticCalendarEvent {
                        delivery_id,
                        external_id: ext_id,
                        title: if summary.is_empty() {
                            "Untitled Event".into()
                        } else {
                            summary.clone()
                        },
                        start_at_ms: st,
                        end_at_ms: en,
                        timezone: "UTC".into(),
                    });
                }
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        if let Some((k_full, val)) = line.split_once(':') {
            let key = k_full.split(';').next().unwrap_or("");
            match key {
                "UID" => uid = val.trim().to_string(),
                "SUMMARY" => summary = val.trim().to_string(),
                "DTSTART" => dtstart_ms = parse_ics_utc_ms(val),
                "DTEND" => dtend_ms = parse_ics_utc_ms(val),
                _ => {}
            }
        }
    }
    events
}

pub fn sync_ics_feed(
    store: &mut DurableStore,
    cfg: &ConnectorHttpConfig,
    ics_path_or_url: &str,
    scope: &str,
    owner_tz: &str,
    now_ms: i64,
) -> Result<CalendarSyncReport, ContractError> {
    check_connector_action(store, cfg, scope, false, false, None)?;
    let url = resolve_url(&cfg.base_url, ics_path_or_url);
    validate_allowed_url(&url, &cfg.allowed_hosts)?;

    let client = build_client(cfg.timeout_ms)?;
    let mut req = client.get(&url);
    if let Some(tok) = &cfg.auth_token {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .map_err(|e| ContractError::Storage(format!("ics GET '{url}': {e}")))?;
    let body = read_bounded_text(resp, cfg.max_response_bytes)?;
    let events = parse_ics_events(&body);
    let cursor = format!("ics-{}", &sha256_hex(body.as_bytes())[..12]);
    let report = store.sync_synthetic_calendar_batch(
        &cfg.connector_id,
        scope,
        &cursor,
        &events,
        owner_tz,
        now_ms,
    )?;
    store.record_connector_health(
        &cfg.connector_id,
        &format!("ok:ics:{}", events.len()),
        now_ms,
    )?;
    Ok(report)
}
