//! Real Public HTTPS Research (DNS-Rebinding-Safe Pinned IP + TLS), Isolated Chromium DOM Extraction,
//! and Independent Python OOXML Verifier (§3, §4, §7).
//!
//! Security invariants:
//! - Strict `https://`-only scheme enforcement (rejects `http://`, `file://`, etc.).
//! - Rejects embedded `@` credentials, control characters, and non-allowlisted hosts.
//! - Resolves DNS up-front and rejects if ANY returned IP is loopback, RFC1918, link-local,
//!   CGNAT/Tailscale (`100.64.0.0/10`), unspecified, broadcast, multicast, ULA, or IPv4-mapped forbidden.
//! - Pins the validated IP via `/usr/bin/curl --connect-to` to defeat DNS rebinding while preserving
//!   full OpenSSL TLS certificate verification against the original hostname.
//! - Isolated Chromium DOM snapshots always use a fresh ephemeral `--user-data-dir` deleted on drop.
//! - Independent OOXML verification executes `/usr/bin/python3` stdlib `zipfile` + `xml.etree.ElementTree`,
//!   100% independent of our Rust XLSX writer and reader.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

// ============================================================================
// 1. SSRF / Private-Network IP Classifier & Public HTTPS Target Pinning (§3)
// ============================================================================

/// Returns `true` if `ip` belongs to any forbidden non-public address range:
/// - IPv4: loopback (`127.0.0.0/8`), RFC1918 (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`),
///   link-local (`169.254.0.0/16`), CGNAT/Tailscale (`100.64.0.0/10`), unspecified (`0.0.0.0/8`),
///   broadcast (`255.255.255.255`), multicast (`224.0.0.0/4`), and reserved (`240.0.0.0/4`).
/// - IPv6: loopback (`::1`), unspecified (`::`), ULA (`fc00::/7`), link-local (`fe80::/10`),
///   deprecated site-local (`fec0::/10`), multicast (`ff00::/8`), and IPv4-mapped forbidden IPv4s.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => is_forbidden_ipv6(v6),
    }
}

fn is_forbidden_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    let is_cgnat_or_tailscale = o[0] == 100 && (o[1] & 0b1100_0000) == 64;
    let is_this_network = o[0] == 0;
    let is_reserved_future = o[0] >= 240;

    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || is_cgnat_or_tailscale
        || is_this_network
        || is_reserved_future
}

fn is_forbidden_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(mapped_v4) = v6.to_ipv4_mapped() {
        return is_forbidden_ipv4(mapped_v4);
    }
    let seg0 = v6.segments()[0];
    let is_ula = (seg0 & 0xfe00) == 0xfc00;
    let is_link_local = (seg0 & 0xffc0) == 0xfe80;
    let is_site_local = (seg0 & 0xffc0) == 0xfec0;

    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || is_ula
        || is_link_local
        || is_site_local
}

/// Validated, allowlisted public HTTPS target with a pre-resolved public IP pinned for transport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedHttpsTarget {
    pub url: String,
    pub host: String,
    pub port: u16,
    pub resolved_ip: IpAddr,
}

/// Validates that `url` uses `https://` ONLY, contains no embedded `@` credentials or control
/// characters, has a host explicitly present in `allowed_hosts`, resolves DNS via `ToSocketAddrs`,
/// and has ZERO forbidden IPs in its resolved address set. Returns the first validated public IP.
pub fn resolve_and_validate_public_https(
    url: &str,
    allowed_hosts: &BTreeSet<String>,
) -> Result<PinnedHttpsTarget, ContractError> {
    if url.is_empty()
        || url != url.trim()
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(ContractError::PolicyDenied {
            reason: "public_https_invalid_url_characters".into(),
        });
    }

    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| ContractError::PolicyDenied {
            reason: "public_https_scheme_required".into(),
        })?;

    if rest.is_empty() {
        return Err(ContractError::PolicyDenied {
            reason: "public_https_missing_authority".into(),
        });
    }

    let authority_end = rest
        .find(['/', '?', '#'])
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err(ContractError::PolicyDenied {
            reason: "public_https_empty_authority".into(),
        });
    }

    if authority.contains('@') {
        return Err(ContractError::PolicyDenied {
            reason: "public_https_embedded_credentials_denied".into(),
        });
    }

    let (raw_host, port) = parse_authority_host_port(authority)?;
    let host = raw_host.to_ascii_lowercase();

    if host.is_empty()
        || host.contains('\\')
        || host.contains('/')
        || host.contains(' ')
    {
        return Err(ContractError::PolicyDenied {
            reason: "public_https_invalid_host".into(),
        });
    }

    // Fail-closed on literal forbidden IP addresses even before allowlist / DNS lookup.
    if let Ok(literal_ip) = host.parse::<IpAddr>() {
        if is_forbidden_ip(literal_ip) {
            return Err(ContractError::PolicyDenied {
                reason: format!("public_https_forbidden_literal_ip:{literal_ip}"),
            });
        }
    }

    let is_allowed = allowed_hosts
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(&host));
    if !is_allowed {
        return Err(ContractError::PolicyDenied {
            reason: format!("public_https_host_not_allowlisted:{host}"),
        });
    }

    let addrs: Vec<IpAddr> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| ContractError::Storage(format!("dns resolve {host}:{port}: {e}")))?
        .map(|sa| sa.ip())
        .collect();

    if addrs.is_empty() {
        return Err(ContractError::Storage(format!(
            "dns resolve returned no addresses for {host}:{port}"
        )));
    }

    for &ip in &addrs {
        if is_forbidden_ip(ip) {
            return Err(ContractError::PolicyDenied {
                reason: format!("public_https_forbidden_resolved_ip:{ip}"),
            });
        }
    }

    Ok(PinnedHttpsTarget {
        url: url.to_string(),
        host,
        port,
        resolved_ip: addrs[0],
    })
}

fn parse_authority_host_port(authority: &str) -> Result<(&str, u16), ContractError> {
    if let Some(after_open) = authority.strip_prefix('[') {
        let close_idx = after_open.find(']').ok_or_else(|| {
            ContractError::PolicyDenied {
                reason: "public_https_unclosed_ipv6_literal".into(),
            }
        })?;
        let host = &after_open[..close_idx];
        let remainder = &after_open[close_idx + 1..];
        if remainder.is_empty() {
            return Ok((host, 443));
        }
        let port_str = remainder
            .strip_prefix(':')
            .ok_or_else(|| ContractError::PolicyDenied {
                reason: "public_https_invalid_ipv6_port_syntax".into(),
            })?;
        let port = parse_port(port_str)?;
        return Ok((host, port));
    }

    if let Some((host, port_str)) = authority.rsplit_once(':') {
        if host.contains(':') {
            return Err(ContractError::PolicyDenied {
                reason: "public_https_unbracketed_ipv6_denied".into(),
            });
        }
        let port = parse_port(port_str)?;
        Ok((host, port))
    } else {
        Ok((authority, 443))
    }
}

fn parse_port(port_str: &str) -> Result<u16, ContractError> {
    if port_str.is_empty() || !port_str.chars().all(|c| c.is_ascii_digit()) {
        return Err(ContractError::PolicyDenied {
            reason: format!("public_https_invalid_port:{port_str}"),
        });
    }
    let port: u16 = port_str.parse().map_err(|_| ContractError::PolicyDenied {
        reason: format!("public_https_port_out_of_range:{port_str}"),
    })?;
    if port == 0 {
        return Err(ContractError::PolicyDenied {
            reason: "public_https_port_zero_denied".into(),
        });
    }
    Ok(port)
}

// ============================================================================
// 2. Pinned Public HTTPS Fetcher via /usr/bin/curl (§3)
// ============================================================================

/// Result of a bounded, DNS-rebinding-safe public HTTPS research fetch.
/// Always tagged `untrusted_content = true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicResearchDocument {
    pub url: String,
    pub host: String,
    pub resolved_ip: String,
    pub status_code: u16,
    pub body: String,
    pub body_sha256: String,
    pub bytes_read: usize,
    pub untrusted_content: bool,
}

/// Verifies that the actual observed peer IP reported by curl (`%{remote_ip}`) parses as a valid
/// `IpAddr`, is NOT in any forbidden private/loopback/link-local/CGNAT range, and matches the
/// pre-validated pinned `expected_ip` (CLOSE-07).
pub fn verify_observed_peer_ip(
    observed_ip_str: &str,
    expected_ip: IpAddr,
) -> Result<IpAddr, ContractError> {
    let trimmed = observed_ip_str.trim();
    let normalized = if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.contains(':')
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };

    let observed_ip: IpAddr = normalized.parse().map_err(|_| ContractError::PolicyDenied {
        reason: "observed_peer_ip_mismatch".into(),
    })?;

    if is_forbidden_ip(observed_ip) || observed_ip != expected_ip {
        return Err(ContractError::PolicyDenied {
            reason: "observed_peer_ip_mismatch".into(),
        });
    }

    Ok(observed_ip)
}

/// Reads up to `max_bytes` from a spawned child process's piped `stdout` using streaming
/// `Read::take((max_bytes + 1) as u64)` (CLOSE-07 / CLOSE-08).
///
/// Security invariants:
/// - If stdout exceeds `max_bytes`, the child is immediately killed and reaped (`kill()` + `wait()`),
///   and `ContractError::PolicyDenied` is returned without buffering unbounded memory.
/// - If the child exits with ANY non-zero exit status, `ContractError::InvalidState` is returned
///   EVEN IF stdout was non-empty.
pub fn read_bounded_child_stdout(
    child: &mut Child,
    max_bytes: usize,
) -> Result<Vec<u8>, ContractError> {
    let (stdout, status, stderr_snippet) = read_bounded_child_stdout_raw(child, max_bytes)?;
    if !status.success() {
        return Err(ContractError::InvalidState(format!(
            "subprocess exited with non-zero status (exit={:?}): {stderr_snippet}",
            status.code()
        )));
    }
    Ok(stdout)
}

fn read_bounded_child_stdout_raw(
    child: &mut Child,
    max_bytes: usize,
) -> Result<(Vec<u8>, ExitStatus, String), ContractError> {
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| ContractError::InvalidState("subprocess stdout is not piped".into()))?;

    let limit = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::new();
    let read_res = {
        let mut limited = stdout_pipe.take(limit);
        limited.read_to_end(&mut buf)
    };
    if let Err(e) = read_res {
        let _ = child.kill();
        let _ = child.wait();
        return Err(ContractError::Storage(format!(
            "read bounded child stdout: {e}"
        )));
    }

    if buf.len() > max_bytes {
        let _ = child.kill();
        let _ = child.wait();
        return Err(ContractError::PolicyDenied {
            reason: format!("subprocess_stdout_exceeds_max_bytes:{max_bytes}"),
        });
    }

    let stderr_snippet = if let Some(stderr_pipe) = child.stderr.take() {
        let mut err_buf = Vec::new();
        let _ = stderr_pipe.take(4096).read_to_end(&mut err_buf);
        String::from_utf8_lossy(&err_buf).trim().to_string()
    } else {
        String::new()
    };

    let status = child
        .wait()
        .map_err(|e| ContractError::Storage(format!("wait for child process: {e}")))?;

    Ok((buf, status, stderr_snippet))
}

/// Fetches a public HTTPS document using `/usr/bin/curl` with `--connect-to` pinned to the
/// validated resolved IP (defeating DNS rebinding while preserving OpenSSL TLS verification
/// for the original hostname). Clears the subprocess environment, disables `~/.curlrc` via
/// `--disable` and proxies via `--noproxy '*'`, streams stdout with a hard cap (killing/reaping
/// on overflow), verifies the observed peer IP matches the pinned IP, requires HTTP 2xx, and
/// enforces hard `max_bytes` and `timeout_secs` bounds (CLOSE-07).
pub fn fetch_public_https_pinned(
    url: &str,
    allowed_hosts: &BTreeSet<String>,
    max_bytes: usize,
    timeout_secs: u64,
) -> Result<PublicResearchDocument, ContractError> {
    if max_bytes == 0 {
        return Err(ContractError::InvalidState(
            "public_https max_bytes must be > 0".into(),
        ));
    }
    if timeout_secs == 0 {
        return Err(ContractError::InvalidState(
            "public_https timeout_secs must be > 0".into(),
        ));
    }

    let target = resolve_and_validate_public_https(url, allowed_hosts)?;
    let pinned_ip_str = target.resolved_ip.to_string();
    let connect_to = match target.resolved_ip {
        IpAddr::V4(_) => format!(
            "{}:{}:{}:{}",
            target.host, target.port, pinned_ip_str, target.port
        ),
        IpAddr::V6(_) => format!(
            "{}:{}:[{}]:{}",
            target.host, target.port, pinned_ip_str, target.port
        ),
    };

    let mut child = Command::new("/usr/bin/curl")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .arg("--disable")
        .arg("--noproxy")
        .arg("*")
        .arg("--silent")
        .arg("--show-error")
        .arg("--proto")
        .arg("=https")
        .arg("--max-redirs")
        .arg("0")
        .arg("--connect-to")
        .arg(&connect_to)
        .arg("--max-filesize")
        .arg(max_bytes.to_string())
        .arg("--max-time")
        .arg(timeout_secs.to_string())
        .arg("--user-agent")
        .arg("CognitiveOS-ASDA-Research/1.0")
        .arg("-w")
        .arg("\n%{remote_ip}\t%{http_code}")
        .arg("--")
        .arg(&target.url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ContractError::Storage(format!("spawn /usr/bin/curl: {e}")))?;

    let stream_cap = max_bytes.saturating_add(512);
    let (stdout, status, stderr) = read_bounded_child_stdout_raw(&mut child, stream_cap)?;

    if !status.success() {
        if status.code() == Some(63) {
            return Err(ContractError::PolicyDenied {
                reason: format!("public_https_max_filesize_exceeded:{max_bytes}"),
            });
        }
        return Err(ContractError::Storage(format!(
            "curl public https fetch failed (exit={:?}): {stderr}",
            status.code()
        )));
    }

    let split_pos = stdout
        .iter()
        .rposition(|&b| b == b'\n')
        .ok_or_else(|| {
            ContractError::InvalidState("curl output missing metadata delimiter".into())
        })?;

    let body_bytes = &stdout[..split_pos];
    let meta_line = std::str::from_utf8(&stdout[split_pos + 1..])
        .map_err(|_| ContractError::InvalidState("curl metadata not valid UTF-8".into()))?
        .trim();
    let (remote_ip_str, status_str) = meta_line.split_once('\t').ok_or_else(|| {
        ContractError::InvalidState(format!("invalid curl metadata line '{meta_line}'"))
    })?;

    let observed_ip = verify_observed_peer_ip(remote_ip_str, target.resolved_ip)?;

    let status_code: u16 = status_str.trim().parse().map_err(|_| {
        ContractError::InvalidState(format!("invalid curl http_code '{status_str}'"))
    })?;
    if !(200..300).contains(&status_code) {
        return Err(ContractError::PolicyDenied {
            reason: format!("public_https_non_2xx_status:{status_code}"),
        });
    }

    if body_bytes.len() > max_bytes {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "public_https_body_exceeds_max_bytes:{} > {}",
                body_bytes.len(),
                max_bytes
            ),
        });
    }

    let body = String::from_utf8_lossy(body_bytes).into_owned();
    let body_sha256 = sha256_hex(body_bytes);

    Ok(PublicResearchDocument {
        url: target.url,
        host: target.host,
        resolved_ip: observed_ip.to_string(),
        status_code,
        body,
        body_sha256,
        bytes_read: body_bytes.len(),
        untrusted_content: true,
    })
}

// ============================================================================
// 3. Isolated Headless Chromium DOM Snapshot (§4)
// ============================================================================

/// Result of an isolated headless Chromium DOM dump using an ephemeral `--user-data-dir`.
/// Always tagged `isolated_profile_used = true` and `untrusted_content = true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolatedBrowserSnapshot {
    pub url: String,
    pub resolved_ip: String,
    pub dom_html: String,
    pub dom_sha256: String,
    pub bytes_read: usize,
    pub isolated_profile_used: bool,
    pub untrusted_content: bool,
}

/// Network egress containment policy for headless Chromium DOM extraction (CLOSE-08).
///
/// Headless Chromium can issue subresource, redirect, iframe, and WebSocket requests directly
/// without honoring the initial URL allowlist check. Public browser execution therefore fails
/// closed (`Unavailable`) unless an independent per-request egress proxy is configured or an
/// explicit lab-only override is provided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChromiumNetworkContainment {
    /// Fail closed: independent per-request egress containment is not available.
    Unavailable,
    /// Independent per-request egress proxy enforced via `--proxy-server=<proxy_server>`.
    IndependentEgressProxy { proxy_server: String },
    /// Explicit audited lab-only override allowing direct Chromium execution (never default).
    AuditedDirectLabOverride,
}

/// Fail-closed isolated headless Chromium DOM snapshot (CLOSE-08).
///
/// By default, returns `Err(ContractError::PolicyDenied { reason: "chromium_independent_network_egress_containment_unavailable" })`
/// because headless Chromium can issue subresource/redirect/WebSocket/iframe requests outside
/// the initial URL check. To enable execution, configure an independent per-request egress proxy
/// via `COGOS_CHROMIUM_EGRESS_PROXY` (or call `fetch_isolated_chromium_dom_strict` directly), or
/// explicitly opt in for audited lab runs via `COGOS_ALLOW_UNCONTAINED_CHROMIUM_LAB=1`.
pub fn fetch_isolated_chromium_dom(
    url: &str,
    allowed_hosts: &BTreeSet<String>,
    timeout_secs: u64,
    max_bytes: usize,
) -> Result<IsolatedBrowserSnapshot, ContractError> {
    let containment = if let Ok(proxy) = std::env::var("COGOS_CHROMIUM_EGRESS_PROXY") {
        let trimmed = proxy.trim();
        if !trimmed.is_empty() {
            ChromiumNetworkContainment::IndependentEgressProxy {
                proxy_server: trimmed.to_string(),
            }
        } else {
            ChromiumNetworkContainment::Unavailable
        }
    } else if std::env::var("COGOS_ALLOW_UNCONTAINED_CHROMIUM_LAB").as_deref() == Ok("1") {
        ChromiumNetworkContainment::AuditedDirectLabOverride
    } else {
        ChromiumNetworkContainment::Unavailable
    };

    fetch_isolated_chromium_dom_strict(url, allowed_hosts, timeout_secs, max_bytes, containment)
}

/// Validates `containment` and `url`, launches headless Chromium with a cleared minimal
/// environment and brand-new ephemeral `--user-data-dir` (deleted automatically on drop), bounds
/// execution with `/usr/bin/timeout`, streams stdout with a hard `max_bytes` cap (killing and
/// reaping on overflow), and strictly rejects ANY non-zero exit code even if stdout is non-empty
/// (CLOSE-08).
pub fn fetch_isolated_chromium_dom_strict(
    url: &str,
    allowed_hosts: &BTreeSet<String>,
    timeout_secs: u64,
    max_bytes: usize,
    containment: ChromiumNetworkContainment,
) -> Result<IsolatedBrowserSnapshot, ContractError> {
    if max_bytes == 0 {
        return Err(ContractError::InvalidState(
            "isolated_chromium max_bytes must be > 0".into(),
        ));
    }
    if timeout_secs == 0 {
        return Err(ContractError::InvalidState(
            "isolated_chromium timeout_secs must be > 0".into(),
        ));
    }

    let proxy_arg: Option<String> = match containment {
        ChromiumNetworkContainment::Unavailable => {
            return Err(ContractError::PolicyDenied {
                reason: "chromium_independent_network_egress_containment_unavailable".into(),
            });
        }
        ChromiumNetworkContainment::IndependentEgressProxy { proxy_server } => {
            let trimmed = proxy_server.trim();
            if trimmed.is_empty()
                || trimmed
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace())
            {
                return Err(ContractError::PolicyDenied {
                    reason: "chromium_invalid_egress_proxy_spec".into(),
                });
            }
            Some(format!("--proxy-server={trimmed}"))
        }
        ChromiumNetworkContainment::AuditedDirectLabOverride => None,
    };

    let target = resolve_and_validate_public_https(url, allowed_hosts)?;
    let chromium_bin = locate_chromium_binary()?;
    let isolated_profile = ScopedTempDir::new("cognitiveos-asda-chromium")?;
    let user_data_arg = format!("--user-data-dir={}", isolated_profile.path().display());

    let mut cmd = Command::new("/usr/bin/timeout");
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .env("HOME", isolated_profile.path())
        .env("XDG_CONFIG_HOME", isolated_profile.path())
        .env("XDG_CACHE_HOME", isolated_profile.path())
        .arg(format!("{timeout_secs}s"))
        .arg(chromium_bin)
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-first-run")
        .arg("--disable-extensions")
        .arg("--disable-sync")
        .arg("--dump-dom")
        .arg(&user_data_arg);

    if let Some(ref proxy) = proxy_arg {
        cmd.arg(proxy);
    }

    let mut child = cmd
        .arg(&target.url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ContractError::Storage(format!("spawn isolated chromium: {e}")))?;

    let stdout = read_bounded_child_stdout(&mut child, max_bytes)?;

    let dom_html = String::from_utf8_lossy(&stdout).into_owned();
    let bytes_read = dom_html.len();
    let dom_sha256 = sha256_hex(dom_html.as_bytes());

    Ok(IsolatedBrowserSnapshot {
        url: target.url,
        resolved_ip: target.resolved_ip.to_string(),
        dom_html,
        dom_sha256,
        bytes_read,
        isolated_profile_used: true,
        untrusted_content: true,
    })
}

fn locate_chromium_binary() -> Result<&'static str, ContractError> {
    for candidate in [
        "/usr/bin/chromium-browser",
        "/snap/bin/chromium",
        "/usr/bin/chromium",
    ] {
        if Path::new(candidate).exists() {
            return Ok(candidate);
        }
    }
    Err(ContractError::Storage(
        "no isolated chromium binary found (/usr/bin/chromium-browser or /snap/bin/chromium)".into(),
    ))
}

// ============================================================================
// 4. Independent Python Stdlib OOXML (.xlsx) Verifier (§7)
// ============================================================================

/// Audit report produced by the independent `/usr/bin/python3` stdlib `zipfile` +
/// `xml.etree.ElementTree` OOXML verifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndependentXlsxAudit {
    pub valid_zip: bool,
    pub sheet_count: usize,
    pub shared_strings_count: usize,
    pub recovered_cells: Vec<String>,
    pub verified_substrings: Vec<String>,
    pub verifier_engine: String,
}

#[derive(Debug, Deserialize)]
struct PythonXlsxAuditPayload {
    valid_zip: bool,
    sheet_count: usize,
    shared_strings_count: usize,
    recovered_cells: Vec<String>,
    verified_substrings: Vec<String>,
}

const PYTHON_OOXML_VERIFIER_SCRIPT: &str = r#"
import json
import sys
import xml.etree.ElementTree as ET
import zipfile

xlsx_path = sys.argv[1]
expected_substrings = json.loads(sys.argv[2])

required_parts = [
    "[Content_Types].xml",
    "xl/workbook.xml",
    "xl/sharedStrings.xml",
    "xl/worksheets/sheet1.xml",
]

with zipfile.ZipFile(xlsx_path, "r") as zf:
    bad_member = zf.testzip()
    if bad_member is not None:
        sys.stderr.write(f"CRC check failed for zip member: {bad_member}\n")
        sys.exit(2)

    names = set(zf.namelist())
    missing_parts = [p for p in required_parts if p not in names]
    if missing_parts:
        sys.stderr.write(f"Missing required OOXML parts: {missing_parts}\n")
        sys.exit(3)

    # Validate [Content_Types].xml is well-formed XML.
    ET.fromstring(zf.read("[Content_Types].xml"))

    # Parse xl/workbook.xml and count <sheet> elements.
    wb_root = ET.fromstring(zf.read("xl/workbook.xml"))
    sheet_count = sum(1 for el in wb_root.iter() if el.tag.endswith("}sheet") or el.tag == "sheet")
    if sheet_count < 1:
        sys.stderr.write("xl/workbook.xml contains zero <sheet> entries\n")
        sys.exit(4)

    # Parse xl/sharedStrings.xml and extract all <si> entries.
    sst_root = ET.fromstring(zf.read("xl/sharedStrings.xml"))
    shared_strings = []
    for el in sst_root.iter():
        if el.tag.endswith("}si") or el.tag == "si":
            parts = []
            for child in el.iter():
                if (child.tag.endswith("}t") or child.tag == "t") and child.text is not None:
                    parts.append(child.text)
            shared_strings.append("".join(parts))

    # Parse xl/worksheets/sheet1.xml and recover all cell values.
    sheet_root = ET.fromstring(zf.read("xl/worksheets/sheet1.xml"))
    recovered_cells = []
    for el in sheet_root.iter():
        if el.tag.endswith("}c") or el.tag == "c":
            cell_type = el.attrib.get("t", "")
            if cell_type == "s":
                v_el = None
                for child in el:
                    if child.tag.endswith("}v") or child.tag == "v":
                        v_el = child
                        break
                if v_el is not None and v_el.text is not None:
                    idx = int(v_el.text.strip())
                    if idx < 0 or idx >= len(shared_strings):
                        sys.stderr.write(f"Shared string index out of range: {idx}\n")
                        sys.exit(5)
                    recovered_cells.append(shared_strings[idx])
            elif cell_type == "inlineStr":
                parts = []
                for child in el.iter():
                    if (child.tag.endswith("}t") or child.tag == "t") and child.text is not None:
                        parts.append(child.text)
                recovered_cells.append("".join(parts))
            else:
                for child in el:
                    if (child.tag.endswith("}v") or child.tag == "v") and child.text is not None:
                        recovered_cells.append(child.text)
                        break

    verified_substrings = []
    missing_substrings = []
    for needle in expected_substrings:
        if any(needle in cell for cell in recovered_cells):
            verified_substrings.append(needle)
        else:
            missing_substrings.append(needle)

    if missing_substrings:
        sys.stderr.write(f"Missing expected substrings in recovered cells: {missing_substrings}\n")
        sys.exit(6)

    result = {
        "valid_zip": True,
        "sheet_count": sheet_count,
        "shared_strings_count": len(shared_strings),
        "recovered_cells": recovered_cells,
        "verified_substrings": verified_substrings,
    }
    sys.stdout.write(json.dumps(result, ensure_ascii=False))
"#;

/// Independently verifies an `.xlsx` byte buffer using `/usr/bin/python3` stdlib `zipfile` and
/// `xml.etree.ElementTree` (100% independent of CognitiveOS's Rust XLSX writer & reader).
/// Validates ZIP CRC-32 integrity, `[Content_Types].xml`, `xl/workbook.xml`, `xl/sharedStrings.xml`,
/// and `xl/worksheets/sheet1.xml`, recovers all cell values, and asserts every string in
/// `expected_substrings` is present.
pub fn verify_xlsx_independently_with_python(
    xlsx_bytes: &[u8],
    expected_substrings: &[&str],
) -> Result<IndependentXlsxAudit, ContractError> {
    if xlsx_bytes.is_empty() {
        return Err(ContractError::InvalidState(
            "xlsx_bytes must be non-empty".into(),
        ));
    }

    let temp_xlsx = ScopedTempFile::new_with_bytes("cognitiveos-asda-xlsx", "xlsx", xlsx_bytes)?;
    let expected_json = serde_json::to_string(expected_substrings)
        .map_err(|e| ContractError::Serialization(format!("serialize expected_substrings: {e}")))?;

    let output = Command::new("/usr/bin/python3")
        .arg("-c")
        .arg(PYTHON_OOXML_VERIFIER_SCRIPT)
        .arg(temp_xlsx.path())
        .arg(&expected_json)
        .output()
        .map_err(|e| ContractError::Storage(format!("spawn /usr/bin/python3: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(ContractError::SandboxViolation(format!(
            "independent python OOXML verification failed (exit={:?}): {stderr}",
            output.status.code()
        )));
    }

    let parsed: PythonXlsxAuditPayload = serde_json::from_slice(&output.stdout).map_err(|e| {
        ContractError::Serialization(format!("parse python OOXML verifier JSON: {e}"))
    })?;

    Ok(IndependentXlsxAudit {
        valid_zip: parsed.valid_zip,
        sheet_count: parsed.sheet_count,
        shared_strings_count: parsed.shared_strings_count,
        recovered_cells: parsed.recovered_cells,
        verified_substrings: parsed.verified_substrings,
        verifier_engine: "python3_stdlib_zipfile_xml".to_string(),
    })
}

// ============================================================================
// 5. Zero-Dependency RAII Ephemeral Temp File & Temp Directory Guards
// ============================================================================

struct ScopedTempDir {
    path: PathBuf,
}

impl ScopedTempDir {
    fn new(prefix: &str) -> Result<Self, ContractError> {
        let base = std::env::temp_dir();
        for _ in 0..32 {
            let candidate = base.join(unique_temp_name(prefix, None));
            match fs::create_dir(&candidate) {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(ContractError::Storage(format!(
                        "create isolated temp dir '{}': {e}",
                        candidate.display()
                    )));
                }
            }
        }
        Err(ContractError::Storage(
            "failed to allocate unique isolated temp dir after 32 attempts".into(),
        ))
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScopedTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct ScopedTempFile {
    path: PathBuf,
}

impl ScopedTempFile {
    fn new_with_bytes(prefix: &str, ext: &str, bytes: &[u8]) -> Result<Self, ContractError> {
        let base = std::env::temp_dir();
        for _ in 0..32 {
            let candidate = base.join(unique_temp_name(prefix, Some(ext)));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(mut file) => {
                    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                        let _ = fs::remove_file(&candidate);
                        return Err(ContractError::Storage(format!(
                            "write temp file '{}': {e}",
                            candidate.display()
                        )));
                    }
                    return Ok(Self { path: candidate });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(ContractError::Storage(format!(
                        "create temp file '{}': {e}",
                        candidate.display()
                    )));
                }
            }
        }
        Err(ContractError::Storage(
            "failed to allocate unique temp file after 32 attempts".into(),
        ))
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScopedTempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn unique_temp_name(prefix: &str, ext: Option<&str>) -> String {
    let pid = std::process::id();
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    match ext {
        Some(e) => format!("{prefix}-{pid}-{nanos}-{seq}.{e}"),
        None => format!("{prefix}-{pid}-{nanos}-{seq}"),
    }
}
