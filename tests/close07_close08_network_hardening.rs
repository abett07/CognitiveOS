//! Offline Network Hardening Regression Tests for CLOSE-07 & CLOSE-08:
//! - Streaming stdout cap + child kill/reap (`read_bounded_child_stdout`)
//! - Strict non-zero exit rejection even when stdout is non-empty
//! - Fail-closed isolated Chromium default when independent egress containment is unavailable
//! - Observed peer IP verification against mismatched and forbidden IP ranges

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::process::{Command, Stdio};

use cognitive_contracts::ContractError;
use cognitive_tools::public_research::{
    fetch_isolated_chromium_dom, fetch_isolated_chromium_dom_strict, read_bounded_child_stdout,
    verify_observed_peer_ip, ChromiumNetworkContainment,
};

fn ip(s: &str) -> IpAddr {
    s.parse::<IpAddr>().expect("valid test IP literal")
}

#[test]
fn read_bounded_child_stdout_kills_and_rejects_oversized_stream() {
    // Spawn a subprocess that emits an unbounded stream of bytes so this test verifies
    // streaming Read::take capping + immediate kill()/wait() rather than buffering until EOF.
    let mut child = Command::new("/usr/bin/python3")
        .arg("-c")
        .arg("import sys\nchunk = b'A' * 4096\nwhile True:\n    sys.stdout.buffer.write(chunk)\n    sys.stdout.buffer.flush()\n")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn python3 producer");

    let err = read_bounded_child_stdout(&mut child, 1024)
        .expect_err("oversized stream must be killed and rejected");

    match err {
        ContractError::PolicyDenied { reason } => {
            assert!(
                reason.contains("subprocess_stdout_exceeds_max_bytes:1024"),
                "unexpected PolicyDenied reason: {reason}"
            );
        }
        other => panic!("expected ContractError::PolicyDenied, got {other:?}"),
    }

    // Confirm the child has already been reaped (or exited cleanly after SIGKILL).
    let try_wait = child.try_wait().expect("try_wait after reap");
    assert!(
        try_wait.is_some(),
        "oversized child process must be killed and reaped"
    );
}

#[test]
fn read_bounded_child_stdout_rejects_nonzero_exit_even_with_valid_stdout() {
    let mut child = Command::new("/usr/bin/python3")
        .arg("-c")
        .arg("import sys; sys.stdout.write('<html><body>partial dom</body></html>'); sys.stdout.flush(); sys.exit(1)")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn python3 nonzero exit");

    let err = read_bounded_child_stdout(&mut child, 4096)
        .expect_err("non-zero exit must be rejected even when stdout is non-empty");

    match err {
        ContractError::InvalidState(msg) => {
            assert!(
                msg.contains("non-zero status"),
                "unexpected InvalidState message: {msg}"
            );
        }
        other => panic!("expected ContractError::InvalidState, got {other:?}"),
    }
}

#[test]
fn read_bounded_child_stdout_accepts_bounded_zero_exit_output() {
    let mut child = Command::new("/usr/bin/python3")
        .arg("-c")
        .arg("import sys; sys.stdout.write('ok-payload'); sys.stdout.flush()")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn python3 ok producer");

    let out = read_bounded_child_stdout(&mut child, 64).expect("bounded exit 0 must succeed");
    assert_eq!(out, b"ok-payload");
}

#[test]
fn fetch_isolated_chromium_dom_fails_closed_without_independent_egress_containment() {
    let mut allowed = BTreeSet::new();
    allowed.insert("example.com".to_string());

    // Default API must fail closed when independent per-request egress containment is absent.
    // Only run the default env-based assertion if the developer hasn't set lab env overrides.
    if std::env::var_os("COGOS_CHROMIUM_EGRESS_PROXY").is_none()
        && std::env::var_os("COGOS_ALLOW_UNCONTAINED_CHROMIUM_LAB").is_none()
    {
        let err = fetch_isolated_chromium_dom("https://example.com/", &allowed, 15, 64 * 1024)
            .expect_err("default isolated chromium must fail closed without egress containment");
        assert_eq!(
            err,
            ContractError::PolicyDenied {
                reason: "chromium_independent_network_egress_containment_unavailable".to_string(),
            }
        );
    }

    // Explicit strict API with Unavailable must ALWAYS fail closed regardless of env.
    let strict_err = fetch_isolated_chromium_dom_strict(
        "https://example.com/",
        &allowed,
        15,
        64 * 1024,
        ChromiumNetworkContainment::Unavailable,
    )
    .expect_err("strict isolated chromium must fail closed when containment is Unavailable");
    assert_eq!(
        strict_err,
        ContractError::PolicyDenied {
            reason: "chromium_independent_network_egress_containment_unavailable".to_string(),
        }
    );
}

#[test]
fn chromium_rejects_unverified_proxy_and_direct_lab_before_url_handling() {
    for containment in [
        ChromiumNetworkContainment::IndependentEgressProxy {
            proxy_server: "http://localhost:18080".into(),
        },
        ChromiumNetworkContainment::AuditedDirectLabOverride,
    ] {
        let error = fetch_isolated_chromium_dom_strict(
            "invalid fixture URL",
            &BTreeSet::new(),
            1,
            1024,
            containment,
        ).unwrap_err();
        assert_eq!(error, ContractError::PolicyDenied {
            reason: "chromium_egress_and_filesystem_containment_unverified".into(),
        });
    }
}

#[test]
fn verify_observed_peer_ip_rejects_mismatched_and_forbidden_ips() {
    let expected_public_v4 = ip("93.184.216.34");
    let expected_public_v6 = ip("2606:2800:220:1:248:1893:25c8:1946");

    // Matching public IPs pass (including bracketed IPv6).
    assert_eq!(
        verify_observed_peer_ip("93.184.216.34", expected_public_v4)
            .expect("matching public IPv4 should pass"),
        expected_public_v4
    );
    assert_eq!(
        verify_observed_peer_ip("[2606:2800:220:1:248:1893:25c8:1946]", expected_public_v6)
            .expect("matching bracketed public IPv6 should pass"),
        expected_public_v6
    );

    // Mismatched public peer IP fails closed with observed_peer_ip_mismatch.
    let mismatch = verify_observed_peer_ip("1.1.1.1", expected_public_v4)
        .expect_err("mismatched public peer IP must be rejected");
    assert_eq!(
        mismatch,
        ContractError::PolicyDenied {
            reason: "observed_peer_ip_mismatch".to_string(),
        }
    );

    // Unparseable peer IP fails closed.
    let invalid = verify_observed_peer_ip("not-an-ip", expected_public_v4)
        .expect_err("unparseable peer IP must be rejected");
    assert_eq!(
        invalid,
        ContractError::PolicyDenied {
            reason: "observed_peer_ip_mismatch".to_string(),
        }
    );

    // Forbidden peer IPs fail closed both against a public expected IP and even if equal to expected.
    for forbidden in [
        "127.0.0.1",
        "169.254.169.254",
        "100.122.1.1",
        "::1",
        "::ffff:127.0.0.1",
    ] {
        let err_vs_public = verify_observed_peer_ip(forbidden, expected_public_v4)
            .expect_err("forbidden peer IP vs public expected must be rejected");
        assert_eq!(
            err_vs_public,
            ContractError::PolicyDenied {
                reason: "observed_peer_ip_mismatch".to_string(),
            }
        );

        let err_vs_self = verify_observed_peer_ip(forbidden, ip(forbidden))
            .expect_err("forbidden peer IP must be rejected even if matching expected");
        assert_eq!(
            err_vs_self,
            ContractError::PolicyDenied {
                reason: "observed_peer_ip_mismatch".to_string(),
            }
        );
    }
}
