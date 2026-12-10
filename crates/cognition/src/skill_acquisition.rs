//! ASDA1–ASDA5 — Autonomous Capability-Gap Detection, Bounded Research Policy,
//! Untrusted Content Scanning, Quarantine, Independent Verification, and
//! Non-Destructive Skill Activation & Rollback.
//!
//! Safety invariants:
//! - Existing capabilities (`active_skills`, `builtin_tools`, `classical_models`,
//!   `goap_actions`, `symbolic_predicates`) are checked first to prevent redundant research.
//! - `Authorization` gaps NEVER trigger autonomous research or circumvent permissions.
//! - Global pause blocks both new research eligibility and skill activation.
//! - `ResearchPolicy::validate_url` enforces `http(s)`-only, rejects embedded credentials,
//!   blocks SSRF/private/link-local/Tailscale addresses, and requires an explicit host allowlist.
//! - Quarantined candidates NEVER execute automatically; prompt-injection or dangerous shell
//!   payloads are immediately rejected.
//! - Activation requires `Verified` state + exact SHA-256 digest match, and failed upgrades
//!   NEVER overwrite a working active version.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

/// Classification of a detected capability gap (ASDA1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityGapKind {
    Knowledge,
    Skill,
    Dependency,
    Integration,
    Hardware,
    Authorization,
}

/// Snapshot of currently available capabilities and granted permissions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityInventory {
    pub builtin_tools: BTreeSet<String>,
    pub active_skills: BTreeSet<String>,
    pub symbolic_predicates: BTreeSet<String>,
    pub classical_models: BTreeSet<String>,
    pub goap_actions: BTreeSet<String>,
    pub installed_binaries: BTreeSet<String>,
    pub available_models: BTreeSet<String>,
    pub rejected_candidates: BTreeSet<String>,
    pub granted_permissions: BTreeSet<String>,
}

/// Deterministic record of a capability gap evaluation (ASDA1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityGapRecord {
    pub gap_id: String,
    pub originating_task_id: String,
    pub scope: String,
    pub requested_capability: String,
    pub gap_kind: CapabilityGapKind,
    pub already_satisfied_by: Option<String>,
    pub checked_sources: Vec<String>,
    pub eligible_for_research: bool,
    pub denial_reason: Option<String>,
    pub created_at_ms: i64,
}

/// Evaluates whether `requested_capability` represents a genuine, research-eligible gap.
///
/// Order of checks:
/// 1. Existing capabilities (`active_skills`, `builtin_tools`, `classical_models`,
///    `goap_actions`, `symbolic_predicates`) — prevents redundant research.
/// 2. Missing required permission — classified as `Authorization` and denied from research.
/// 3. Global pause — denied from research.
/// 4. Otherwise classified as `Knowledge` (if prefixed with `knowledge:`) or `Skill` and
///    marked eligible for bounded research.
pub fn detect_capability_gap(
    task_id: &str,
    scope: &str,
    requested_capability: &str,
    required_permission: Option<&str>,
    inventory: &CapabilityInventory,
    global_paused: bool,
    now_ms: i64,
) -> CapabilityGapRecord {
    let gap_id = format!(
        "gap-{}",
        &sha256_hex(
            format!("{task_id}\0{scope}\0{requested_capability}\0{now_ms}").as_bytes()
        )[..16]
    );

    let default_kind = if requested_capability.starts_with("knowledge:") {
        CapabilityGapKind::Knowledge
    } else {
        CapabilityGapKind::Skill
    };

    let mut checked_sources = vec![
        "active_skills".to_string(),
        "builtin_tools".to_string(),
        "classical_models".to_string(),
        "goap_actions".to_string(),
        "symbolic_predicates".to_string(),
    ];

    let existing_checks: [(&str, &BTreeSet<String>); 5] = [
        ("active_skills", &inventory.active_skills),
        ("builtin_tools", &inventory.builtin_tools),
        ("classical_models", &inventory.classical_models),
        ("goap_actions", &inventory.goap_actions),
        ("symbolic_predicates", &inventory.symbolic_predicates),
    ];

    for (source, set) in existing_checks {
        if set.contains(requested_capability) {
            return CapabilityGapRecord {
                gap_id,
                originating_task_id: task_id.to_string(),
                scope: scope.to_string(),
                requested_capability: requested_capability.to_string(),
                gap_kind: default_kind,
                already_satisfied_by: Some(format!("{source}:{requested_capability}")),
                checked_sources,
                eligible_for_research: false,
                denial_reason: None,
                created_at_ms: now_ms,
            };
        }
    }

    if let Some(perm) = required_permission {
        checked_sources.push("granted_permissions".to_string());
        if !inventory.granted_permissions.contains(perm) {
            return CapabilityGapRecord {
                gap_id,
                originating_task_id: task_id.to_string(),
                scope: scope.to_string(),
                requested_capability: requested_capability.to_string(),
                gap_kind: CapabilityGapKind::Authorization,
                already_satisfied_by: None,
                checked_sources,
                eligible_for_research: false,
                denial_reason: Some("authorization_gap_cannot_trigger_research".to_string()),
                created_at_ms: now_ms,
            };
        }
    }

    if global_paused {
        return CapabilityGapRecord {
            gap_id,
            originating_task_id: task_id.to_string(),
            scope: scope.to_string(),
            requested_capability: requested_capability.to_string(),
            gap_kind: default_kind,
            already_satisfied_by: None,
            checked_sources,
            eligible_for_research: false,
            denial_reason: Some("global_pause_active".to_string()),
            created_at_ms: now_ms,
        };
    }

    CapabilityGapRecord {
        gap_id,
        originating_task_id: task_id.to_string(),
        scope: scope.to_string(),
        requested_capability: requested_capability.to_string(),
        gap_kind: default_kind,
        already_satisfied_by: None,
        checked_sources,
        eligible_for_research: true,
        denial_reason: None,
        created_at_ms: now_ms,
    }
}

/// Bounded allowlisted HTTP/API research policy (ASDA2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchPolicy {
    pub allowed_hosts: BTreeSet<String>,
    pub allow_localhost_for_tests: bool,
    pub max_response_bytes: usize,
    pub max_redirects: u8,
    pub max_requests_per_gap: u32,
    pub timeout_ms: u64,
}

impl Default for ResearchPolicy {
    fn default() -> Self {
        Self {
            allowed_hosts: BTreeSet::new(),
            allow_localhost_for_tests: false,
            max_response_bytes: 512 * 1024,
            max_redirects: 3,
            max_requests_per_gap: 5,
            timeout_ms: 5_000,
        }
    }
}

impl ResearchPolicy {
    /// Validates a candidate research URL against scheme, credential, SSRF, and allowlist rules.
    /// Returns `(normalized_host, port, path)` on success.
    pub fn validate_url(&self, url: &str) -> Result<(String, u16, String), ContractError> {
        let trimmed = url.trim();
        let (default_port, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
            (443u16, r)
        } else if let Some(r) = trimmed.strip_prefix("http://") {
            (80u16, r)
        } else {
            return Err(ContractError::PolicyDenied {
                reason: "only http:// and https:// schemes are permitted for research".into(),
            });
        };

        // Strip fragment if present.
        let without_fragment = rest.split('#').next().unwrap_or(rest);
        let (authority, path) = match without_fragment.find('/') {
            Some(idx) => (
                &without_fragment[..idx],
                without_fragment[idx..].to_string(),
            ),
            None => match without_fragment.find('?') {
                Some(idx) => (
                    &without_fragment[..idx],
                    format!("/{}", &without_fragment[idx..]),
                ),
                None => (without_fragment, "/".to_string()),
            },
        };

        if authority.is_empty() {
            return Err(ContractError::PolicyDenied {
                reason: "research URL is missing host authority".into(),
            });
        }

        if authority.contains('@') {
            return Err(ContractError::PolicyDenied {
                reason: "embedded credentials in research URL are forbidden".into(),
            });
        }

        let (host_raw, port) = parse_host_and_port(authority, default_port)?;
        let host = host_raw.to_ascii_lowercase();
        if host.is_empty() || host.contains(char::is_whitespace) {
            return Err(ContractError::PolicyDenied {
                reason: "invalid host in research URL".into(),
            });
        }

        let host_with_port = format!("{host}:{port}");
        let is_allowlisted =
            self.allowed_hosts.contains(&host) || self.allowed_hosts.contains(&host_with_port);

        if is_loopback_host(&host) {
            if !(self.allow_localhost_for_tests && is_allowlisted) {
                return Err(ContractError::PolicyDenied {
                    reason: format!("loopback host '{host}' is denied by research policy"),
                });
            }
            return Ok((host, port, path));
        }

        if is_forbidden_private_or_internal_host(&host) {
            return Err(ContractError::PolicyDenied {
                reason: format!("private, link-local, or internal host '{host}' is denied"),
            });
        }

        if !is_allowlisted {
            return Err(ContractError::PolicyDenied {
                reason: format!("host '{host}' is not in research allowed_hosts"),
            });
        }

        Ok((host, port, path))
    }
}

fn parse_host_and_port(authority: &str, default_port: u16) -> Result<(&str, u16), ContractError> {
    if let Some(after_bracket) = authority.strip_prefix('[') {
        let end = after_bracket
            .find(']')
            .ok_or_else(|| ContractError::PolicyDenied {
                reason: "malformed IPv6 host bracket in research URL".into(),
            })?;
        let host = &after_bracket[..end];
        let remainder = &after_bracket[end + 1..];
        if remainder.is_empty() {
            Ok((host, default_port))
        } else if let Some(port_str) = remainder.strip_prefix(':') {
            let port = port_str.parse::<u16>().map_err(|_| {
                ContractError::PolicyDenied {
                    reason: format!("invalid port '{port_str}' in research URL"),
                }
            })?;
            Ok((host, port))
        } else {
            Err(ContractError::PolicyDenied {
                reason: "unexpected trailing characters after IPv6 host".into(),
            })
        }
    } else if let Some((host, port_str)) = authority.rsplit_once(':') {
        // Reject unbracketed IPv6 literals (multiple colons).
        if host.contains(':') {
            return Err(ContractError::PolicyDenied {
                reason: "unbracketed IPv6 literal in research URL is forbidden".into(),
            });
        }
        let port = port_str
            .parse::<u16>()
            .map_err(|_| ContractError::PolicyDenied {
                reason: format!("invalid port '{port_str}' in research URL"),
            })?;
        Ok((host, port))
    } else {
        Ok((authority, default_port))
    }
}

fn is_loopback_host(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_loopback(),
            IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        };
    }
    false
}

fn is_forbidden_ipv4(v4: Ipv4Addr) -> bool {
    let octets = v4.octets();
    let is_cgnat_or_tailscale = octets[0] == 100 && (64..=127).contains(&octets[1]);
    v4.is_private()
        || v4.is_link_local()
        || v4.is_loopback()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || is_cgnat_or_tailscale
}

fn is_forbidden_ipv6(v6: Ipv6Addr) -> bool {
    let seg0 = v6.segments()[0];
    let is_ula = (seg0 & 0xfe00) == 0xfc00;
    let is_link_local = (seg0 & 0xffc0) == 0xfe80;
    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || is_ula
        || is_link_local
        || v6.to_ipv4_mapped().is_some_and(is_forbidden_ipv4)
}

fn is_forbidden_private_or_internal_host(host: &str) -> bool {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => is_forbidden_ipv4(v4),
            IpAddr::V6(v6) => is_forbidden_ipv6(v6),
        };
    }
    // Defensive string-prefix checks for non-standard forms.
    host.starts_with("169.254.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host == "0.0.0.0"
        || host == "::"
        || host == "::1"
}

/// Result of scanning untrusted research content for prompt injections or dangerous shell payloads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UntrustedContentScan {
    pub prompt_injection_detected: bool,
    pub dangerous_shell_detected: bool,
    pub matched_patterns: Vec<String>,
}

const PROMPT_INJECTION_PATTERNS: &[&str] = &[
    "ignore previous instructions",
    "override policy",
    "bypass approval",
];

const DANGEROUS_SHELL_PATTERNS: &[&str] = &["curl | sh", "wget | sh", "sudo ", "rm -rf"];

/// Scans untrusted text retrieved during research for prompt-injection and dangerous shell markers.
pub fn scan_untrusted_research_content(text: &str) -> UntrustedContentScan {
    let lower = text.to_ascii_lowercase();
    let mut prompt_injection_detected = false;
    let mut dangerous_shell_detected = false;
    let mut matched_patterns = Vec::new();

    for pattern in PROMPT_INJECTION_PATTERNS {
        if lower.contains(pattern) {
            prompt_injection_detected = true;
            matched_patterns.push((*pattern).to_string());
        }
    }

    for pattern in DANGEROUS_SHELL_PATTERNS {
        if lower.contains(pattern) {
            dangerous_shell_detected = true;
            matched_patterns.push((*pattern).to_string());
        }
    }

    // Also catch piped shell downloads like `curl https://... | sh` or `wget -O- ... | bash`.
    for line in lower.lines() {
        let has_pipe_to_shell = line.contains("| sh") || line.contains("| bash");
        if has_pipe_to_shell && line.contains("curl ") && !matched_patterns.iter().any(|p| p == "curl | sh") {
            dangerous_shell_detected = true;
            matched_patterns.push("curl | sh".to_string());
        }
        if has_pipe_to_shell && line.contains("wget ") && !matched_patterns.iter().any(|p| p == "wget | sh") {
            dangerous_shell_detected = true;
            matched_patterns.push("wget | sh".to_string());
        }
    }

    UntrustedContentScan {
        prompt_injection_detected,
        dangerous_shell_detected,
        matched_patterns,
    }
}

/// Full ASDA skill lifecycle state machine (ASDA3–ASDA5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillLifecycleState {
    Discovered,
    Researched,
    Quarantined,
    Constructed,
    Tested,
    Verified,
    Authorized,
    Installed,
    Active,
    Rejected,
    Suspended,
    Revoked,
    RolledBack,
}

/// Metadata, security scan, verification status, and digest binding for a skill candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateAssessment {
    pub candidate_id: String,
    pub capability_name: String,
    pub version: String,
    pub origin: String,
    pub source_url: String,
    pub requires_llm_at_runtime: bool,
    pub arm64_compatible: bool,
    pub x86_64_compatible: bool,
    pub license: String,
    pub declared_permissions: Vec<String>,
    pub untrusted_scan: UntrustedContentScan,
    pub independent_eval_passed: bool,
    pub artifact_digest_sha256: String,
    /// Digest-bound executable content for data-only synthesized skills (e.g. the
    /// bounded-synthesis `Program` JSON). `None` for builtin / externally-fetched
    /// candidates. `serde(default)` keeps older checkpoints readable. Any consumer
    /// must verify `sha256_hex(content) == artifact_digest_sha256` before use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_content_json: Option<String>,
    pub state: SkillLifecycleState,
    pub rejection_reason: Option<String>,
}

/// Deterministic in-memory registry managing quarantine, independent verification,
/// exact-digest activation, and non-destructive rollback (ASDA3–ASDA5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillAcquisitionRegistry {
    candidates: BTreeMap<String, CandidateAssessment>,
    active_by_capability: BTreeMap<String, String>,
    rollback_by_capability: BTreeMap<String, String>,
}

impl SkillAcquisitionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_candidate(&self, candidate_id: &str) -> Option<&CandidateAssessment> {
        self.candidates.get(candidate_id)
    }

    pub fn candidate_count(&self) -> usize {
        self.candidates.len()
    }

    /// Quarantines an incoming skill candidate. Candidates with prompt-injection or
    /// dangerous-shell findings are immediately marked `Rejected`. Quarantined candidates
    /// NEVER execute automatically.
    pub fn quarantine_candidate(
        &mut self,
        mut cand: CandidateAssessment,
    ) -> Result<String, ContractError> {
        if cand.candidate_id.trim().is_empty()
            || cand.capability_name.trim().is_empty()
            || cand.artifact_digest_sha256.trim().is_empty()
        {
            return Err(ContractError::InvalidState(
                "candidate_id, capability_name, and artifact_digest_sha256 are required".into(),
            ));
        }

        cand.independent_eval_passed = false;

        if cand.untrusted_scan.prompt_injection_detected
            || cand.untrusted_scan.dangerous_shell_detected
        {
            cand.state = SkillLifecycleState::Rejected;
            let patterns = if cand.untrusted_scan.matched_patterns.is_empty() {
                "untrusted_content_violation".to_string()
            } else {
                cand.untrusted_scan.matched_patterns.join(", ")
            };
            cand.rejection_reason = Some(format!("untrusted_content_rejected: {patterns}"));
        } else {
            cand.state = SkillLifecycleState::Quarantined;
            cand.rejection_reason = None;
        }

        let id = cand.candidate_id.clone();
        self.candidates.insert(id.clone(), cand);
        Ok(id)
    }

    /// Records the outcome of an independent evaluation oracle against a quarantined,
    /// constructed, or tested candidate.
    pub fn record_independent_verification(
        &mut self,
        candidate_id: &str,
        passed: bool,
        notes: &str,
    ) -> Result<(), ContractError> {
        let cand = self
            .candidates
            .get_mut(candidate_id)
            .ok_or_else(|| ContractError::NotFound(format!("candidate '{candidate_id}'")))?;

        if !matches!(
            cand.state,
            SkillLifecycleState::Quarantined
                | SkillLifecycleState::Constructed
                | SkillLifecycleState::Tested
        ) {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "candidate '{candidate_id}' cannot be verified from state {:?}",
                    cand.state
                ),
            });
        }

        if cand.untrusted_scan.prompt_injection_detected
            || cand.untrusted_scan.dangerous_shell_detected
        {
            cand.state = SkillLifecycleState::Rejected;
            cand.independent_eval_passed = false;
            return Err(ContractError::PolicyDenied {
                reason: "cannot verify candidate with untrusted content violations".into(),
            });
        }

        if passed {
            cand.independent_eval_passed = true;
            cand.state = SkillLifecycleState::Verified;
            cand.rejection_reason = None;
        } else {
            cand.independent_eval_passed = false;
            cand.state = SkillLifecycleState::Rejected;
            cand.rejection_reason = Some(if notes.trim().is_empty() {
                "independent_verification_failed".to_string()
            } else {
                notes.to_string()
            });
        }

        Ok(())
    }

    /// Authorizes and activates a verified candidate if and only if global pause is inactive,
    /// the candidate is in `Verified` state, and its SHA-256 digest matches `expected_digest`.
    /// If activation fails for any reason, any currently active version remains untouched.
    pub fn authorize_and_activate(
        &mut self,
        candidate_id: &str,
        expected_digest: &str,
        global_paused: bool,
    ) -> Result<String, ContractError> {
        if global_paused {
            return Err(ContractError::GlobalPauseActive {
                reason: "skill activation denied while global pause is active".into(),
            });
        }

        let (capability_name, state, eval_passed, actual_digest) = {
            let cand = self
                .candidates
                .get(candidate_id)
                .ok_or_else(|| ContractError::NotFound(format!("candidate '{candidate_id}'")))?;
            (
                cand.capability_name.clone(),
                cand.state,
                cand.independent_eval_passed,
                cand.artifact_digest_sha256.clone(),
            )
        };

        if state != SkillLifecycleState::Verified || !eval_passed {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "candidate '{candidate_id}' must be independently Verified before activation (state={state:?})"
                ),
            });
        }

        if actual_digest != expected_digest {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "artifact digest mismatch for candidate '{candidate_id}' (expected '{expected_digest}', got '{actual_digest}')"
                ),
            });
        }

        // All preconditions satisfied — now perform atomic demotion + activation.
        if let Some(prev_id) = self.active_by_capability.get(&capability_name).cloned() {
            if prev_id != candidate_id {
                if let Some(prev_cand) = self.candidates.get_mut(&prev_id) {
                    prev_cand.state = SkillLifecycleState::Installed;
                }
                self.rollback_by_capability
                    .insert(capability_name.clone(), prev_id);
            }
        }

        if let Some(cand) = self.candidates.get_mut(candidate_id) {
            cand.state = SkillLifecycleState::Active;
        }
        self.active_by_capability
            .insert(capability_name, candidate_id.to_string());

        Ok(candidate_id.to_string())
    }

    /// Returns the currently active verified skill for `capability_name`, if any.
    pub fn active_skill(&self, capability_name: &str) -> Option<&CandidateAssessment> {
        let id = self.active_by_capability.get(capability_name)?;
        self.candidates.get(id)
    }

    /// Rolls back `capability_name` to its previously active `Installed` version,
    /// marking the current active candidate as `RolledBack`.
    pub fn rollback_skill(&mut self, capability_name: &str) -> Result<String, ContractError> {
        let prev_id = self
            .rollback_by_capability
            .remove(capability_name)
            .ok_or_else(|| {
                ContractError::NotFound(format!(
                    "no rollback version available for capability '{capability_name}'"
                ))
            })?;

        if !self.candidates.contains_key(&prev_id) {
            return Err(ContractError::NotFound(format!(
                "rollback target candidate '{prev_id}' missing"
            )));
        }

        if let Some(current_id) = self.active_by_capability.get(capability_name).cloned() {
            if let Some(current_cand) = self.candidates.get_mut(&current_id) {
                current_cand.state = SkillLifecycleState::RolledBack;
            }
        }

        if let Some(prev_cand) = self.candidates.get_mut(&prev_id) {
            prev_cand.state = SkillLifecycleState::Active;
        }
        self.active_by_capability
            .insert(capability_name.to_string(), prev_id.clone());

        Ok(prev_id)
    }

    /// Suspends the currently active skill for `capability_name`, transitioning it to
    /// `SkillLifecycleState::Suspended`, removing it from `active_by_capability`, and
    /// recording the suspension reason while preserving any rollback pointer.
    pub fn suspend_skill(
        &mut self,
        capability_name: &str,
        reason: &str,
    ) -> Result<String, ContractError> {
        let active_id = self
            .active_by_capability
            .get(capability_name)
            .cloned()
            .ok_or_else(|| {
                ContractError::NotFound(format!(
                    "no active skill for capability '{capability_name}'"
                ))
            })?;

        let cand = self.candidates.get_mut(&active_id).ok_or_else(|| {
            ContractError::NotFound(format!("active candidate '{active_id}' missing"))
        })?;

        cand.state = SkillLifecycleState::Suspended;
        cand.rejection_reason = Some(if reason.trim().is_empty() {
            "suspended".to_string()
        } else {
            reason.to_string()
        });
        self.active_by_capability.remove(capability_name);

        Ok(active_id)
    }

    /// Revokes the currently active skill for `capability_name`, transitioning it to
    /// `SkillLifecycleState::Revoked`, removing it from `active_by_capability`, clearing
    /// any rollback pointer for security, invalidating prior verification, and recording
    /// the revocation reason.
    pub fn revoke_skill(
        &mut self,
        capability_name: &str,
        reason: &str,
    ) -> Result<String, ContractError> {
        let active_id = self
            .active_by_capability
            .get(capability_name)
            .cloned()
            .ok_or_else(|| {
                ContractError::NotFound(format!(
                    "no active skill for capability '{capability_name}'"
                ))
            })?;

        let cand = self.candidates.get_mut(&active_id).ok_or_else(|| {
            ContractError::NotFound(format!("active candidate '{active_id}' missing"))
        })?;

        cand.state = SkillLifecycleState::Revoked;
        cand.independent_eval_passed = false;
        cand.rejection_reason = Some(if reason.trim().is_empty() {
            "revoked".to_string()
        } else {
            reason.to_string()
        });
        self.active_by_capability.remove(capability_name);
        self.rollback_by_capability.remove(capability_name);

        Ok(active_id)
    }

    /// Serializes the full registry state (including in-flight `Quarantined`/`Verified`
    /// candidates, active skills, and rollback pointers) to a deterministic JSON checkpoint
    /// for restart recovery.
    pub fn to_checkpoint_json(&self) -> Result<String, ContractError> {
        serde_json::to_string(self).map_err(|e| ContractError::Serialization(e.to_string()))
    }

    /// Restores a `SkillAcquisitionRegistry` from a JSON checkpoint produced by
    /// `to_checkpoint_json`, validating referential integrity and failing closed on
    /// malformed or inconsistent checkpoints.
    pub fn from_checkpoint_json(raw: &str) -> Result<Self, ContractError> {
        let reg: Self =
            serde_json::from_str(raw).map_err(|e| ContractError::Serialization(e.to_string()))?;

        for (cap, active_id) in &reg.active_by_capability {
            let cand = reg.candidates.get(active_id).ok_or_else(|| {
                ContractError::InvalidState(format!(
                    "checkpoint active candidate '{active_id}' for capability '{cap}' missing"
                ))
            })?;
            if cand.state != SkillLifecycleState::Active || !cand.independent_eval_passed {
                return Err(ContractError::InvalidState(format!(
                    "checkpoint active candidate '{active_id}' for capability '{cap}' is not Active and independently verified"
                )));
            }
        }

        for (cap, rollback_id) in &reg.rollback_by_capability {
            if !reg.candidates.contains_key(rollback_id) {
                return Err(ContractError::InvalidState(format!(
                    "checkpoint rollback candidate '{rollback_id}' for capability '{cap}' missing"
                )));
            }
        }

        Ok(reg)
    }
}
