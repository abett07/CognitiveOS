# Synthetic PDF provenance cases

These five small project QA fixtures cover DOT-QA-007 and DOT-QA-008. The plain and Flate variants contain synthetic marker text on physical page 2. The reordered variants put the first physical page later in object order. The malformed file has no extractable text. Poppler independently confirmed the page placement in the four readable files. The fixtures contain no metadata streams, forms, JavaScript, or attachments.

See the [fixture checksums](SHA256SUMS) and [the regression tests](../../tests/dotqa_pdf_provenance.rs).
