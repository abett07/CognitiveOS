//! Offline Security, Public HTTPS Validation, and Independent Python OOXML Verification Tests
//! for `cognitive_tools::public_research` (§3, §4, §7).

use std::collections::BTreeSet;
use std::net::IpAddr;

use cognitive_tools::asda_vertical_slice::build_valid_xlsx_from_rows;
use cognitive_tools::public_research::{
    is_forbidden_ip, resolve_and_validate_public_https, verify_xlsx_independently_with_python,
};

fn ip(s: &str) -> IpAddr {
    s.parse::<IpAddr>().expect("valid test IP literal")
}

#[test]
fn forbidden_ip_blocks_private_loopback_link_local_tailscale_and_ipv6_local() {
    let rejected = [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.122.1.1", // CGNAT / Tailscale
        "0.0.0.0",
        "255.255.255.255",
        "224.0.0.1",
        "::1",
        "::",
        "fc00::1",
        "fe80::1",
        "ff02::1",
        "::ffff:127.0.0.1",
        "::ffff:100.122.1.1",
    ];
    for addr in rejected {
        assert!(
            is_forbidden_ip(ip(addr)),
            "expected forbidden IP {addr} to be rejected"
        );
    }

    let accepted = ["1.1.1.1", "93.184.216.34", "2606:2800:220:1:248:1893:25c8:1946"];
    for addr in accepted {
        assert!(
            !is_forbidden_ip(ip(addr)),
            "expected public IP {addr} to be accepted"
        );
    }
}

#[test]
fn resolve_and_validate_public_https_rejects_bad_schemes_credentials_unlisted_and_private_ips() {
    let mut allowed = BTreeSet::new();
    allowed.insert("example.com".to_string());
    allowed.insert("127.0.0.1".to_string());
    allowed.insert("10.0.0.1".to_string());
    allowed.insert("100.122.1.1".to_string());
    allowed.insert("::1".to_string());

    // Reject non-https schemes.
    assert!(resolve_and_validate_public_https("http://example.com/docs", &allowed).is_err());
    assert!(resolve_and_validate_public_https("file:///etc/passwd", &allowed).is_err());
    assert!(resolve_and_validate_public_https("ftp://example.com/file", &allowed).is_err());

    // Reject embedded @ credentials.
    assert!(
        resolve_and_validate_public_https("https://user:pass@example.com/secret", &allowed)
            .is_err()
    );
    assert!(resolve_and_validate_public_https("https://token@example.com/", &allowed).is_err());

    // Reject unlisted host.
    assert!(resolve_and_validate_public_https("https://evil.invalid/payload", &allowed).is_err());

    // Reject literal private / loopback / Tailscale / IPv6 loopback IPs even if allowlisted.
    assert!(resolve_and_validate_public_https("https://127.0.0.1/admin", &allowed).is_err());
    assert!(resolve_and_validate_public_https("https://10.0.0.1/internal", &allowed).is_err());
    assert!(resolve_and_validate_public_https("https://100.122.1.1/tailnet", &allowed).is_err());
    assert!(resolve_and_validate_public_https("https://[::1]/local", &allowed).is_err());
}

#[test]
fn independent_python_ooxml_verifier_validates_unicode_numeric_and_provenance_xlsx() {
    let rows = vec![
        vec![
            "City".to_string(),
            "Units".to_string(),
            "Score".to_string(),
            "Source".to_string(),
        ],
        vec![
            "München — 東京".to_string(),
            "408".to_string(),
            "32.1".to_string(),
            "page:2:report.pdf".to_string(),
        ],
    ];

    let xlsx_bytes = build_valid_xlsx_from_rows("Global Audit", "page:2:report.pdf", &rows)
        .expect("build_valid_xlsx_from_rows should produce valid OOXML bytes");

    let expected = ["München — 東京", "408", "32.1", "page:2:report.pdf"];
    let audit = verify_xlsx_independently_with_python(&xlsx_bytes, &expected)
        .expect("independent python3 stdlib OOXML verifier should validate generated XLSX");

    assert!(audit.valid_zip);
    assert_eq!(audit.sheet_count, 1);
    assert!(audit.shared_strings_count >= 8);
    assert_eq!(audit.verifier_engine, "python3_stdlib_zipfile_xml");
    assert_eq!(
        audit.verified_substrings,
        expected.iter().map(|s| (*s).to_string()).collect::<Vec<_>>()
    );
    assert!(audit.recovered_cells.iter().any(|c| c == "München — 東京"));
    assert!(audit.recovered_cells.iter().any(|c| c == "408"));
    assert!(audit.recovered_cells.iter().any(|c| c == "32.1"));
    assert!(audit
        .recovered_cells
        .iter()
        .any(|c| c.contains("page:2:report.pdf")));

    // Negative check: verifier must fail-closed if an expected substring is absent.
    let missing_err =
        verify_xlsx_independently_with_python(&xlsx_bytes, &["NON_EXISTENT_MARKER_999"]);
    assert!(missing_err.is_err());

    // Negative check: verifier must fail-closed on corrupt ZIP bytes.
    let corrupt_err = verify_xlsx_independently_with_python(b"not a zip archive", &["408"]);
    assert!(corrupt_err.is_err());
}
