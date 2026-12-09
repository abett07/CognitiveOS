//! DEF-004 Bounded Pure-Rust PDF, DOCX & XLSX Document Ingestion Acceptance Suite (`MM-06`).
//!
//! Tests:
//! 1. Real synthetic PDF with multiple `BT ... ET` pages -> exact `page N` provenance & QA.
//! 2. Real synthetic DOCX (`word/document.xml` in ZIP) -> exact `section N` provenance & QA.
//! 3. Real synthetic XLSX (`xl/sharedStrings.xml` + `xl/worksheets/sheet1.xml` in ZIP) -> `sheet 1` provenance & QA.
//! 4. Security & resource bounds: oversized file rejected BEFORE read, invalid magic header rejected,
//!    ZIP path traversal (`../etc/passwd`) denied, and ZIP-bomb uncompressed limit denied.

use cognitive_tools::multimodal::{
    answer_from_document_sections, parse_bounded_document_file, parse_bounded_docx_bytes,
    parse_bounded_pdf_bytes,
};
use tempfile::tempdir;

fn make_stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in files {
        let nb = name.as_bytes();
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes()); // version
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method = 0 (stored)
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&0u32.to_le_bytes()); // crc32
        out.extend_from_slice(&(data.len() as u32).to_le_bytes()); // comp size
        out.extend_from_slice(&(data.len() as u32).to_le_bytes()); // uncomp size
        out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(nb);
        out.extend_from_slice(data);
    }
    out
}

#[test]
fn def004_bounded_pdf_docx_xlsx_extraction_and_security_guards() {
    let dir = tempdir().expect("tempdir");

    // 1. Real synthetic PDF with 2 pages.
    let pdf_bytes = b"%PDF-1.4\n1 0 obj\n<< /Length 64 >>\nstream\nBT /F1 12 Tf (Quarterly storage budget is 512 MiB) Tj ET\nendstream\nendobj\n2 0 obj\nstream\nBT (Pi 4B thermal limit is 80C) Tj ET\nendstream\nendobj\n%%EOF\n";
    let pdf_path = dir.path().join("architecture.pdf");
    std::fs::write(&pdf_path, pdf_bytes).unwrap();
    let pdf_secs = parse_bounded_document_file(&pdf_path, 65_536).unwrap();
    assert_eq!(pdf_secs.len(), 2);
    assert_eq!(pdf_secs[0].page_or_section, "page 1");
    assert_eq!(pdf_secs[1].page_or_section, "page 2");
    let pdf_ans = answer_from_document_sections(&pdf_secs, "storage budget 512");
    assert!(!pdf_ans.abstained);
    assert_eq!(pdf_ans.matched_sections[0].page_or_section, "page 1");

    // 2. Real synthetic DOCX (stored OOXML ZIP).
    let docx_xml = br#"<?xml version="1.0"?><w:document><w:body><w:p><w:r><w:t>CognitiveOS runs on Raspberry Pi 4B.</w:t></w:r></w:p><w:p><w:r><w:t>Backup encryption uses ChaCha20-Poly1305.</w:t></w:r></w:p></w:body></w:document>"#;
    let docx_path = dir.path().join("spec.docx");
    std::fs::write(&docx_path, make_stored_zip(&[("word/document.xml", docx_xml)])).unwrap();
    let docx_secs = parse_bounded_document_file(&docx_path, 65_536).unwrap();
    assert_eq!(docx_secs.len(), 2);
    let docx_ans = answer_from_document_sections(&docx_secs, "ChaCha20");
    assert!(!docx_ans.abstained);
    assert_eq!(docx_ans.matched_sections[0].page_or_section, "section 2");

    // 3. Real synthetic XLSX (stored OOXML ZIP with sharedStrings + sheet1).
    let sst_xml = br#"<sst><si><t>Model</t></si><si><t>Ternary-Bonsai-2-4B</t></si></sst>"#;
    let sheet_xml = br#"<worksheet><sheetData><row><c t="s"><v>0</v></c><c t="s"><v>1</v></c><c><v>92.5</v></c></row></sheetData></worksheet>"#;
    let xlsx_path = dir.path().join("metrics.xlsx");
    std::fs::write(
        &xlsx_path,
        make_stored_zip(&[
            ("xl/sharedStrings.xml", sst_xml),
            ("xl/worksheets/sheet1.xml", sheet_xml),
        ]),
    )
    .unwrap();
    let xlsx_secs = parse_bounded_document_file(&xlsx_path, 65_536).unwrap();
    assert_eq!(xlsx_secs.len(), 1);
    let xlsx_ans = answer_from_document_sections(&xlsx_secs, "Bonsai 92");
    assert!(!xlsx_ans.abstained);
    assert!(xlsx_ans.matched_sections[0]
        .page_or_section
        .starts_with("sheet 1"));

    // 4. Security & resource bounds:
    // 4a. Oversized file rejected BEFORE read.
    assert!(parse_bounded_document_file(&pdf_path, 32).is_err());

    // 4b. Bad magic header rejected.
    assert!(parse_bounded_pdf_bytes(b"NOT_A_PDF_FILE", 1024).is_err());
    assert!(parse_bounded_docx_bytes(b"NOT_A_ZIP_FILE", 1024).is_err());

    // 4c. ZIP path traversal denied.
    let evil_zip = make_stored_zip(&[("../etc/passwd", b"root:x:0:0")]);
    assert!(parse_bounded_docx_bytes(&evil_zip, 65_536)
        .unwrap_err()
        .to_string()
        .contains("zip_path_traversal_denied"));

    // 4d. ZIP bomb uncompressed-size limit denied.
    let mut bomb_zip = make_stored_zip(&[("word/document.xml", b"hi")]);
    // Tamper uncompressed size field (bytes 22..26) to 999_999_999 bytes!
    bomb_zip[22..26].copy_from_slice(&999_999_999u32.to_le_bytes());
    assert!(parse_bounded_docx_bytes(&bomb_zip, 65_536)
        .unwrap_err()
        .to_string()
        .contains("zip_bomb_uncompressed_limit_exceeded"));
}
