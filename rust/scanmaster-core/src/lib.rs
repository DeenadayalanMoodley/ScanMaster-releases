//! ScanMaster Rust rewrite - business-logic core, no UI/WebView2 dependency.
//! Phase 2 step 1 of docs/plan-rust-rewrite-feasibility.md: the document
//! model port. Later phases add `smdx` (.smdx ZIP+XML), `prosemirror`
//! (the Dom<->ProseMirror-JSON mapper), and further Core subsystems here.

pub mod builtin_styles;
pub mod dom;
pub mod docx;
pub mod epub;
pub mod audio_effects;
pub mod audio_export;
pub mod addon_catalog;
pub mod addon_models;
pub mod ai;
pub mod app_paths;
pub mod audio_resample;
pub mod download_verify;
pub mod html;
pub mod kokoro;
pub mod lang_tags;
pub mod logging;
pub mod markdown;
pub mod ocr;
pub mod pdf;
pub mod piper;
pub mod prosemirror;
pub mod rtf;
pub mod smdx;
pub mod speech;
pub mod supertonic;
pub mod text;
pub mod update_swap;
pub mod wordnet;
pub mod xmltree;

pub use dom::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn default_document_has_builtin_styles_case_insensitively() {
        let doc = Document::default();
        assert!(doc.style("normal").is_some());
        assert!(doc.style("HEADING 1").is_some());
        assert!(doc.style("does not exist").is_none());
        assert_eq!(doc.styles.len(), builtin_styles::all().len());
    }

    #[test]
    fn document_json_round_trip_preserves_pages_blocks_runs() {
        let doc = Document {
            metadata: DocumentMetadata {
                title: "Test Doc".to_string(),
                ..Default::default()
            },
            pages: vec![Page {
                blocks: vec![
                    Block {
                        block_kind: BlockType::Heading,
                        level: 1,
                        runs: vec![Run {
                            text: "Title".to_string(),
                            bold: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![
                            Run {
                                text: "Plain, then ".to_string(),
                                ..Default::default()
                            },
                            Run {
                                text: "bold".to_string(),
                                bold: true,
                                colour: Some("#FF0000".to_string()),
                                ..Default::default()
                            },
                        ],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            notes: vec![Note {
                id: "fn1".to_string(),
                kind: "footnote".to_string(),
                runs: vec![Run {
                    text: "A footnote body.".to_string(),
                    ..Default::default()
                }],
            }],
            ..Default::default()
        };

        let json = serde_json::to_string(&doc).expect("serialize");
        let round_tripped: Document = serde_json::from_str(&json).expect("deserialize");

        assert_eq!(round_tripped.metadata.title, "Test Doc");
        assert_eq!(round_tripped.pages.len(), 1);
        assert_eq!(round_tripped.pages[0].blocks.len(), 2);
        assert_eq!(round_tripped.pages[0].blocks[0].block_kind, BlockType::Heading);
        assert_eq!(round_tripped.pages[0].blocks[0].runs[0].text, "Title");
        assert!(round_tripped.pages[0].blocks[0].runs[0].bold);
        assert_eq!(
            round_tripped.pages[0].blocks[1].runs[1].colour.as_deref(),
            Some("#FF0000")
        );
        assert_eq!(round_tripped.notes[0].text(), "A footnote body.");
        // image_data is #[serde(skip)] - confirm it round-trips to empty,
        // not lost data silently disguised as "preserved".
        assert!(round_tripped.image_data.is_empty());
    }

    #[test]
    fn nested_table_rows_round_trip() {
        let cell_block = Block {
            runs: vec![Run {
                text: "cell text".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![vec![vec![cell_block.clone()], vec![cell_block]]]),
            ..Default::default()
        };
        let json = serde_json::to_string(&table).expect("serialize");
        let round_tripped: Block = serde_json::from_str(&json).expect("deserialize");
        let rows = round_tripped.table_rows.expect("table_rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].len(), 2);
        assert_eq!(rows[0][0][0].runs[0].text, "cell text");
    }

    fn sample_document_for_smdx() -> Document {
        let mut styles = builtin_styles::create_default();
        styles.insert(
            "MyCustom".to_string(),
            Style {
                name: "MyCustom".to_string(),
                based_on: Some("Normal".to_string()),
                colour: Some("#123456".to_string()),
                ..Default::default()
            },
        );

        let mut ssml_attrs = HashMap::new();
        ssml_attrs.insert("speed".to_string(), "3".to_string());

        Document {
            metadata: DocumentMetadata {
                title: "Smdx Round Trip".to_string(),
                lang: "en".to_string(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                ..Default::default()
            },
            styles,
            pages: vec![Page {
                number: 1,
                header: vec![Block {
                    block_kind: BlockType::Paragraph,
                    style: "Header".to_string(),
                    runs: vec![Run {
                        text: "Page header".to_string(),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                blocks: vec![
                    Block {
                        block_kind: BlockType::Heading,
                        level: 1,
                        runs: vec![Run {
                            text: "Title".to_string(),
                            bold: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![
                            Run {
                                text: "Plain, ".to_string(),
                                ..Default::default()
                            },
                            Run {
                                text: "rate-tagged".to_string(),
                                ssml_tag: Some("rate".to_string()),
                                ssml_attrs: Some(ssml_attrs),
                                ..Default::default()
                            },
                            Run {
                                text: "1".to_string(),
                                note_ref: Some("fn1".to_string()),
                                superscript: true,
                                ..Default::default()
                            },
                        ],
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::List,
                        is_ordered: true,
                        list_style: "arabic".to_string(),
                        runs: vec![Run {
                            text: "First item".to_string(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::Image,
                        image_path: Some("images/pic1.png".to_string()),
                        image_alt: Some("A red square".to_string()),
                        image_width: Some(8),
                        image_height: Some(8),
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::Table,
                        table_rows: Some(vec![vec![
                            vec![Block {
                                runs: vec![Run {
                                    text: "R1C1".to_string(),
                                    ..Default::default()
                                }],
                                ..Default::default()
                            }],
                            vec![Block {
                                runs: vec![Run {
                                    text: "R1C2".to_string(),
                                    ..Default::default()
                                }],
                                ..Default::default()
                            }],
                        ]]),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            notes: vec![Note {
                id: "fn1".to_string(),
                kind: "footnote".to_string(),
                runs: vec![Run {
                    text: "A footnote body.".to_string(),
                    ..Default::default()
                }],
            }],
            image_data: {
                let mut m = HashMap::new();
                m.insert("images/pic1.png".to_string(), vec![1u8, 2, 3, 4, 8, 8, 8, 8]);
                m
            },
            ..Default::default()
        }
    }

    #[test]
    fn smdx_xml_round_trip_matches_original() {
        let doc = sample_document_for_smdx();
        let xml = smdx::document_to_xml_bytes(&doc).expect("write xml");
        let root = xmltree::parse(&xml).expect("parse xml");
        let mut round_tripped = smdx::parse_document(&root).expect("parse document");
        // image_data isn't part of document.xml (see smdx.rs's module doc) -
        // copy it across so the whole-Document equality check below only
        // exercises the XML layer, matching what parse_document alone is
        // responsible for.
        round_tripped.image_data = doc.image_data.clone();

        assert_eq!(round_tripped, doc);
    }

    #[test]
    fn prosemirror_json_round_trip_matches_original() {
        let mut doc = sample_document_for_smdx();
        // image_data isn't part of the ProseMirror doc JSON (images are
        // referenced by path/alt only, same as the live C# editor bridge -
        // actual bytes flow through Document.ImageData out-of-band) - zero
        // it on both sides so the comparison below only exercises what
        // to_json/from_json are actually responsible for.
        doc.image_data.clear();

        let json = prosemirror::to_json(&doc);
        let round_tripped = prosemirror::from_json(&json).expect("from_json");

        assert_eq!(round_tripped, doc);
    }

    #[test]
    fn prosemirror_empty_header_footer_does_not_panic() {
        // Phase 17's real C# bug, re-verified here: ProseMirror's own
        // Node.toJSON() omits the "content" key entirely for a zero-child
        // node (not scale-specific - just the ordinary shape of an empty
        // Header/Footer). content_array() must treat that as [], not panic.
        let doc = Document {
            pages: vec![Page::default()],
            ..Default::default()
        };
        let json = prosemirror::to_json(&doc);
        let round_tripped = prosemirror::from_json(&json).expect("from_json on empty header/footer");
        assert_eq!(round_tripped.pages.len(), 1);
        assert!(round_tripped.pages[0].header.is_empty());
        assert!(round_tripped.pages[0].footer.is_empty());
    }

    #[test]
    fn prosemirror_consecutive_lists_group_and_ungroup() {
        let doc = Document {
            pages: vec![Page {
                blocks: vec![
                    Block {
                        block_kind: BlockType::List,
                        is_ordered: true,
                        runs: vec![Run { text: "One".to_string(), ..Default::default() }],
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::List,
                        is_ordered: true,
                        runs: vec![Run { text: "Two".to_string(), ..Default::default() }],
                        ..Default::default()
                    },
                    // A different `is_ordered` breaks the group, matching
                    // the C# mapper's adjacency-only grouping rule.
                    Block {
                        block_kind: BlockType::List,
                        is_ordered: false,
                        runs: vec![Run { text: "Bullet".to_string(), ..Default::default() }],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };

        let json = prosemirror::to_json(&doc);
        let body = json["doc"]["content"][0]["content"][1].clone();
        let body_content = body["content"].as_array().expect("body content array");
        // Two wrapper nodes: one ordered_list with 2 items, one bullet_list with 1.
        assert_eq!(body_content.len(), 2);
        assert_eq!(body_content[0]["type"], "ordered_list");
        assert_eq!(body_content[0]["content"].as_array().unwrap().len(), 2);
        assert_eq!(body_content[1]["type"], "bullet_list");

        let round_tripped = prosemirror::from_json(&json).expect("from_json");
        assert_eq!(round_tripped, doc);
    }

    #[test]
    fn smdx_zip_round_trip_preserves_image_bytes() {
        let doc = sample_document_for_smdx();
        let zip_bytes = smdx::write_smdx(&doc).expect("write smdx");
        let round_tripped = smdx::read_smdx(&zip_bytes).expect("read smdx");

        assert_eq!(round_tripped, doc);
        assert_eq!(
            round_tripped.image_data.get("images/pic1.png"),
            Some(&vec![1u8, 2, 3, 4, 8, 8, 8, 8])
        );
    }
}
