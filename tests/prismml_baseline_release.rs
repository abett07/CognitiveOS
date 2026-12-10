//! PrismML standing research (Mandate B Phase 5): genuine authorized
//! baseline-to-release comparison.
//!
//! There is NO standing PrismML release watcher configured in this repo
//! (verified: no watcher config, timer, or job exists; `HANDOFF.md`
//! records the same). This test is the explicit, bounded comparison step:
//! it fetches the official release channel through the qualified
//! Rust-controlled HTTPS boundary (`fetch_public_https_pinned`: pinned IP,
//! `--connect-to`, TLS verification, hard byte/time caps, no redirects)
//! and compares the newest release against the production baseline pinned
//! by T-007.
//!
//! The retrieved content is treated as untrusted data: only the release
//! tag, publication date, and asset names are read out; nothing fetched
//! here is executed, installed, or promoted. No model weights are
//! downloaded, no production inference component is replaced, and no
//! experimental runtime change is activated.
//!
//! Live-network test: ignored by default so the offline suite stays
//! hermetic. Run explicitly with:
//!   COGNITIVEOS_LIVE_PRISMML_CHECK=1 cargo test --offline --jobs 2 \
//!     --test prismml_baseline_release -- --ignored --nocapture
//!
//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Live HTTPS]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use cognitive_tools::public_research::fetch_public_https_pinned;

/// Production baseline pinned by T-007 (HANDOFF.md): PrismML llama.cpp
/// fork running Ternary-Bonsai-2-4B-PTQ1_0.gguf on the RTX 4050 (Vulkan1).
const BASELINE_TAG: &str = "prism-b12335-2a9effa";
const BASELINE_PUBLISHED: &str = "2026-12-08T04:18:11Z";
const RELEASES_URL: &str =
    "https://api.github.com/repos/PrismML-Eng/llama.cpp/releases?per_page=5";
const OFFICIAL_RELEASE_CHANNEL: &str = "https://github.com/PrismML-Eng/llama.cpp/releases";

fn evidence_path(name: &str) -> PathBuf {
    if let Ok(dir) = std::env::var("COGNITIVEOS_EVIDENCE_DIR") {
        PathBuf::from(dir).join(name)
    } else {
        PathBuf::from("var/audit-evolution").join(name)
    }
}

#[test]
#[ignore]
fn prismml_baseline_to_release_comparison() {
    if std::env::var("COGNITIVEOS_LIVE_PRISMML_CHECK").is_err() {
        println!("skipped: set COGNITIVEOS_LIVE_PRISMML_CHECK=1 for the live check");
        return;
    }
    let mut allowed = BTreeSet::new();
    allowed.insert("api.github.com".to_string());
    let doc = fetch_public_https_pinned(RELEASES_URL, &allowed, 524_288, 30)
        .expect("fetch official PrismML releases through the pinned HTTPS boundary");
    assert_eq!(doc.status_code, 200);
    assert!(doc.untrusted_content, "fetched content is untrusted by construction");
    assert!(doc.body_sha256.len() == 64);
    assert_eq!(doc.host, "api.github.com");

    let releases: serde_json::Value =
        serde_json::from_str(&doc.body).expect("releases API body parses as JSON");
    let list = releases.as_array().expect("releases body is an array");
    assert!(!list.is_empty(), "at least one release must be listed");
    let latest = &list[0];
    let latest_tag = latest["tag_name"]
        .as_str()
        .expect("latest release has a tag_name");
    let latest_published = latest["published_at"]
        .as_str()
        .expect("latest release has published_at");
    let latest_prerelease = latest["prerelease"].as_bool().unwrap_or(false);
    let latest_url = latest["html_url"].as_str().unwrap_or("");
    let asset_count = latest["assets"].as_array().map(|a| a.len()).unwrap_or(0);

    // Upstream identity: official PrismML-Eng org, prism-bNNNNN-<sha> tags.
    assert!(
        latest_url.starts_with("https://github.com/PrismML-Eng/llama.cpp/releases/tag/"),
        "release URL must be the official PrismML-Eng channel, got {latest_url}"
    );
    assert!(
        latest_tag.starts_with("prism-b") && latest_tag.contains('-'),
        "unexpected tag shape: {latest_tag}"
    );

    let newer_exists = latest_tag != BASELINE_TAG;
    let known_tags: Vec<String> = list
        .iter()
        .filter_map(|r| r["tag_name"].as_str().map(str::to_string))
        .collect();

    // Baseline-to-release comparison outcome.
    if newer_exists {
        println!("NEWER RELEASE FOUND: baseline {BASELINE_TAG} vs latest {latest_tag}");
    } else {
        println!("baseline {BASELINE_TAG} IS the latest release (published {latest_published})");
    }
    assert_eq!(
        latest_tag, BASELINE_TAG,
        "a newer PrismML release exists and needs a bounded evaluation proposal, not silent adoption"
    );
    assert_eq!(latest_published, BASELINE_PUBLISHED);
    assert!(!latest_prerelease);

    let evidence = serde_json::json!({
        "phase": "prismml_standing_research",
        "environment": "Host: Ubuntu 26.04.1 Workstation [Fixture: Live HTTPS]",
        "watcher_configured": false,
        "watcher_note": "No standing PrismML release watcher exists in the repo (no config, timer, or job found); this is a manual bounded comparison, not a watcher run.",
        "official_release_channel": OFFICIAL_RELEASE_CHANNEL,
        "fetch": {
            "url": RELEASES_URL,
            "boundary": "fetch_public_https_pinned (pinned IP, --connect-to, TLS verified, 512 KiB / 30 s caps, no redirects)",
            "host": doc.host,
            "resolved_ip": doc.resolved_ip,
            "status_code": doc.status_code,
            "bytes_read": doc.bytes_read,
            "body_sha256": doc.body_sha256,
            "untrusted_content": doc.untrusted_content,
        },
        "baseline": {
            "tag": BASELINE_TAG,
            "published_at": BASELINE_PUBLISHED,
            "runtime": "PrismML llama.cpp fork, Vulkan1, Ternary-Bonsai-2-4B-PTQ1_0.gguf",
            "measured": "T-007: cold 537 ms, warm 223-224 ms, 346.85 tok/s prefill, 74.75-77.04 tok/s decode, 1181 -> 1235 MiB VRAM (4588 MiB free)",
        },
        "latest_release": {
            "tag": latest_tag,
            "published_at": latest_published,
            "prerelease": latest_prerelease,
            "html_url": latest_url,
            "asset_count": asset_count,
        },
        "known_recent_tags": known_tags,
        "newer_release_exists": newer_exists,
        "capability_delta": "none: baseline is the latest release; no new capability identified in this comparison",
        "hardware_applicability": {
            "rtx_4050_6gb": "current 4B PTQ1_0 fits (1181-1235 MiB resident per T-007); no change indicated",
            "ram_16gb": "no change indicated",
            "pi_4b": "no Vulkan/CUDA path for PrismML kernels; Pi runs CPU-only inference and is unaffected by fork GPU-kernel releases",
            "bonsai_27b_ptq1_0": "5.58 GiB file cannot fit 100% on the 6141 MiB RTX 4050 once CUDA context + KV cache + desktop reserve are added (upstream-verification R9); partial CPU offload mandatory if ever evaluated",
        },
        "recommendation": "no_action: remain pinned to prism-b12335-2a9effa; do not download, replace, or activate anything",
        "bounded_evaluation_proposal_if_newer_release_appears": {
            "trigger": "a future release tag newer than the pinned baseline in this same comparison",
            "steps": [
                "read the release notes for PTQ1_0/PQ2_0 kernel, Vulkan, or Bonsai-format changes (no download)",
                "if a kernel/format change is claimed, run the isolated T-007 smoke script against the new pin in a scratch directory (no production service change)",
                "compare cold/warm latency, tok/s, and VRAM against the T-007 baseline before any owner decision",
                "owner approval required before any download over the approval size bound, any pin change, or any production replacement"
            ],
            "out_of_scope": "downloading large model weights, replacing production inference components, activating experimental runtime changes",
        },
    });
    let path = evidence_path("prismml-baseline-2026-12-09.json");
    fs::create_dir_all(path.parent().expect("evidence parent")).expect("evidence dir");
    fs::write(&path, serde_json::to_string_pretty(&evidence).expect("evidence json"))
        .expect("write PrismML evidence");
    println!("prismml evidence: {}", path.display());
    println!(
        "prismml: baseline={BASELINE_TAG} latest={latest_tag} published={latest_published} assets={asset_count} newer={newer_exists} body_sha256={}",
        doc.body_sha256
    );
}
