//! DOT-QA-007 / DOT-QA-008: PDF page citations must name the physical page, and
//! bounded regular Flate-compressed text streams must extract (`MM-06`).
//!
//! Fixtures are the checked-in QA evidence files
//! `var/dot-qa/reproduction-steps/pdf-fixtures/*.pdf`; Poppler `pdftotext`
//! independently confirms the token is on physical page 2 in each fixture.

use cognitive_tools::multimodal::{
    answer_from_document_sections, parse_bounded_document_file, parse_bounded_pdf_bytes,
};
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("var/dot-qa/reproduction-steps/pdf-fixtures")
        .join(name)
}

#[test]
fn dotqa007_two_page_text_cites_physical_page_2_exactly_once() {
    let path = fixture("two-page-text.pdf");
    let sections = parse_bounded_document_file(&path, 1_048_576).unwrap();
    // Page 1 holds two BT blocks; they must merge into one physical page 1 section.
    assert_eq!(sections.len(), 2, "sections: {sections:?}");
    assert_eq!(sections[0].page_or_section, "page 1");
    assert_eq!(sections[1].page_or_section, "page 2");
    let ans = answer_from_document_sections(&sections, "CrimsonLedgerFixture");
    assert!(!ans.abstained);
    assert_eq!(ans.matched_sections.len(), 1);
    assert_eq!(ans.matched_sections[0].page_or_section, "page 2");
    // Unrelated query abstains.
    let none = answer_from_document_sections(&sections, "ZebraQuixoticUnrelated");
    assert!(none.abstained);
    assert!(none.matched_sections.is_empty());
}

#[test]
fn dotqa008_two_page_flate_cites_physical_page_2_exactly_once() {
    let path = fixture("two-page-flate.pdf");
    let sections = parse_bounded_document_file(&path, 1_048_576).unwrap();
    assert_eq!(sections.len(), 2, "sections: {sections:?}");
    assert_eq!(sections[0].page_or_section, "page 1");
    assert_eq!(sections[1].page_or_section, "page 2");
    let ans = answer_from_document_sections(&sections, "CrimsonLedgerFixture");
    assert!(!ans.abstained);
    assert_eq!(ans.matched_sections.len(), 1);
    assert_eq!(ans.matched_sections[0].page_or_section, "page 2");
    let none = answer_from_document_sections(&sections, "ZebraQuixoticUnrelated");
    assert!(none.abstained);
}

#[test]
fn dotqa007_reordered_page_tree_cites_physical_page_2() {
    // /Kids order [8 0 R 3 0 R]: physical page 1 lives in object 8 (two content
    // streams), physical page 2 in object 3. Object/file order must not leak
    // into the citation.
    for name in ["360e382-reordered-text.pdf", "360e382-reordered-flate.pdf"] {
        let sections = parse_bounded_document_file(&fixture(name), 1_048_576).unwrap();
        assert_eq!(sections.len(), 2, "{name}: {sections:?}");
        let ans = answer_from_document_sections(&sections, "BlueGarnet360Evidence");
        assert!(!ans.abstained, "{name}");
        assert_eq!(ans.matched_sections.len(), 1, "{name}");
        assert_eq!(ans.matched_sections[0].page_or_section, "page 2", "{name}");
    }
}

#[test]
fn dotqa_pdf_malformed_and_limits_still_hold() {
    // Malformed (no resolvable page tree, no text) still fails instead of
    // fabricating a citation.
    let err = parse_bounded_document_file(&fixture("360e382-malformed.pdf"), 1_048_576)
        .expect_err("malformed fixture must fail");
    assert!(err.to_string().contains("no extractable"), "{err}");
    // Size limit still enforced before/while parsing.
    let bytes = std::fs::read(fixture("two-page-text.pdf")).unwrap();
    assert!(parse_bounded_pdf_bytes(&bytes, 16).is_err());
    assert!(parse_bounded_pdf_bytes(b"NOT_A_PDF_FILE", 1024).is_err());
}
