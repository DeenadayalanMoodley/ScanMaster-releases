//! Which help page and section belongs to which dialog: F1 in a dialog opens
//! that section in the manual, not just the manual's first page.
//!
//! The key is the dialog's window class name. A test finds every dialog
//! class in the source and requires an entry for it here (or a reason it
//! has none), and requires every page and section named here to exist.

/// `(window class, help page, section id)`. The section is empty for "the
/// page as a whole". Page = file name without ".html".
pub(crate) const DIALOG_HELP: &[(&str, &str, &str)] = &[
    ("ScanMasterAboutDialogClass", "getting_started", "about-license-credits-and-disclaimer"),
    ("ScanMasterAccessibilityCheckDialogClass", "comments_and_review", "check-accessibility"),
    ("ScanMasterAiAssistantDialogClass", "ai_features", "ai-assistant-ask-questions-about-your-document"),
    ("ScanMasterAiUploadDialogClass", "ai_features", "upload-a-file-to-ai-file-upload-to-ai"),
    ("ScanMasterApiKeyEditClass", "preferences", "api-keys"),
    ("ScanMasterAudioExportDialogClass", "speech_navigation", "save-your-book-as-audio"),
    ("ScanMasterAutocorrectDialogClass", "formatting", "autocorrect-fix-common-typos-automatically"),
    ("ScanMasterBatchAudioDialogClass", "speech_navigation", "save-your-book-as-audio"),
    ("ScanMasterBatchDocConvertDialogClass", "scanning_ocr", "batch-converting-many-files"),
    ("ScanMasterBordersShadingDialogClass", "tables", "table-look"),
    ("ScanMasterBugReportDialogClass", "getting_started", "report-a-bug-or-suggest-a-feature"),
    ("ScanMasterBulletsNumberingDialogClass", "formatting", "lists"),
    ("ScanMasterCameraCaptureDialogClass", "scanning_ocr", "capture-from-a-camera"),
    ("ScanMasterClipsDialogClass", "formatting", "reusable-snippets-clips"),
    ("ScanMasterCloudTtsEditClass", "speech_navigation", "cloud-voices"),
    ("ScanMasterCommentsDialogClass", "comments_and_review", "manage-comments"),
    ("ScanMasterDebugOutputClass", "troubleshooting", "report-what-you-cannot-fix"),
    ("ScanMasterDescribeAllImagesDialogClass", "ai_features", "describe-all-images-in-a-document"),
    ("ScanMasterDescribeImageDialogClass", "ai_features", "describe-an-image-with-ai"),
    ("ScanMasterDetectLanguageDialogClass", "formatting", "detect-languages-with-ai"),
    ("ScanMasterDictionaryDialogClass", "speech_navigation", "fix-how-a-word-is-pronounced"),
    ("ScanMasterDocumentPropertiesDialogClass", "ai_features", "document-properties-file-document-properties"),
    ("ScanMasterEncodingChoiceDialogClass", "file_formats", "text-that-reads-as-nonsense"),
    ("ScanMasterEngineSettingsDialogClass", "speech_navigation", "choose-a-voice-speed-and-volume"),
    ("ScanMasterEquationDialogClass", "formatting", "typing-an-equation"),
    ("ScanMasterEquationExplorerClass", "formatting", "exploring-an-equation"),
    ("ScanMasterEquationWebClass", "formatting", "equation-as-web-content"),
    ("ScanMasterFindReplaceDialogClass", "formatting", "find-and-replace"),
    ("ScanMasterFontDialogClass", "formatting", "bold-italic-underline"),
    ("ScanMasterGoToLineDialogClass", "getting_started", "learn-the-screen"),
    ("ScanMasterGrammarDialogClass", "formatting", "check-your-spelling-grammar-and-word-choice"),
    ("ScanMasterHeaderFooterDialogClass", "formatting", "headers-and-footers"),
    ("ScanMasterHeadingLintDialogClass", "comments_and_review", "check-your-heading-structure"),
    ("ScanMasterHyperlinkDialogClass", "formatting", "links"),
    ("ScanMasterHyperlinksListDialogClass", "formatting", "hyperlinks-list"),
    ("ScanMasterImageImportDialogClass", "scanning_ocr", "open-a-picture"),
    ("ScanMasterInputDialogClass", "getting_started", "learn-the-screen"),
    ("ScanMasterInsertObjectDialogClass", "formatting", "symbols-equations-and-objects"),
    ("ScanMasterKeyCaptureClass", "keyboard_manager", "reassigning-a-shortcut"),
    ("ScanMasterKeyboardManagerDialogClass", "keyboard_manager", "overview"),
    ("ScanMasterLanguageDialogClass", "preferences", "languages"),
    ("ScanMasterLanguagePacksDialogClass", "troubleshooting", "ocr-language-packs"),
    ("ScanMasterLibraryAddDialogClass", "library", "add-a-library-of-your-own"),
    ("ScanMasterLibraryDialogClass", "library", "browse-and-search"),
    ("ScanMasterManageBookmarksDialogClass", "formatting", "bookmarks"),
    ("ScanMasterNimasDetailsDialogClass", "getting_started", "make-a-nimas-book-for-the-nimac"),
    ("ScanMasterOcrCompareDialogClass", "scanning_ocr", "compare-ocr-results"),
    ("ScanMasterOcrLanguageManagerDialogClass", "troubleshooting", "ocr-language-packs"),
    ("ScanMasterPageInfoDialogClass", "page_management", "see-the-scanned-pages"),
    ("ScanMasterPageReorderDialogClass", "page_management", "reorder-pages"),
    ("ScanMasterPageSetupDialogClass", "getting_started", "print-a-document"),
    ("ScanMasterPageViewerClass", "page_management", "see-the-scanned-pages"),
    ("ScanMasterPageViewerDividerClass", "page_management", "see-the-scanned-pages"),
    ("ScanMasterParagraphDialogClass", "formatting", "headings-and-styles"),
    ("ScanMasterPdfImportDialogClass", "scanning_ocr", "open-a-pdf"),
    ("ScanMasterPdfProgressDialogClass", "scanning_ocr", "open-a-pdf"),
    ("ScanMasterPhotoFolderDialogClass", "scanning_ocr", "photos-from-your-phone"),
    ("ScanMasterPicturePropertiesDialogClass", "ai_features", "what-a-picture-is-for-picture-properties"),
    ("ScanMasterPluginManagerDialogClass", "speech_navigation", "download-extra-voices-and-speech-engines"),
    // Preferences: the section of the category that is showing (see `preferences_section`).
    ("ScanMasterPreferencesDialogClass", "preferences", ""),
    ("ScanMasterPrintPreviewDialogClass", "getting_started", "print-a-document"),
    ("ScanMasterReleaseNotesDialogClass", "whats_new", ""),
    ("ScanMasterSapiSliderDialogClass", "speech_navigation", "rate-volume-and-pitch"),
    ("ScanMasterSapiVoiceDialogClass", "speech_navigation", "choose-a-voice-speed-and-volume"),
    ("ScanMasterScanDialogClass", "scanning_ocr", "scan-a-paper-document"),
    ("ScanMasterScannerDiagnosticsDialogClass", "troubleshooting", "the-scanner-is-not-found"),
    ("ScanMasterSortLinesDialogClass", "formatting", ""),
    ("ScanMasterVoiceReportDialogClass", "ai_features", "speaker-voice-report"),
    ("ScanMasterSpeakerDetectDialogClass", "ai_features", "detect-speakers-tools-detect-speakers-with-ai"),
    ("ScanMasterSpeechSettingsDialogClass", "speech_navigation", "choose-a-voice-speed-and-volume"),
    ("ScanMasterSpellCheckDialogClass", "formatting", "check-your-spelling-grammar-and-word-choice"),
    ("ScanMasterSplitConvertDialogClass", "file_formats", ""),
    ("ScanMasterStylesDialogClass", "formatting", "headings-and-styles"),
    ("ScanMasterSymbolDialogClass", "formatting", "symbols-equations-and-objects"),
    ("ScanMasterTableDialogClass", "tables", "make-a-table"),
    ("ScanMasterTableFormClass", "tables", "table-properties"),
    ("ScanMasterTabsDialogClass", "formatting", ""),
    ("ScanMasterThesaurusDialogClass", "formatting", "check-your-spelling-grammar-and-word-choice"),
    ("ScanMasterUpdateDialogClass", "getting_started", "updating-scan-master"),
    ("ScanMasterVoiceEffectsDialogClass", "speech_navigation", "voice-effects"),
    ("ScanMasterWordCountDialogClass", "formatting", ""),
    ("ScanMasterZipPickerDialogClass", "file_formats", ""),
];

/// Window classes that are not dialogs of their own, so F1 has nothing to
/// say for them (the program's windows, and a spike left from development).
pub(crate) const NOT_DIALOGS: &[&str] = &["ScanMasterRustSpikeWindowClass"];

/// The help page and section for a dialog's window class.
pub(crate) fn help_for_class(class: &str) -> Option<(&'static str, &'static str)> {
    DIALOG_HELP.iter().find(|(c, _, _)| *c == class).map(|&(_, page, section)| (page, section))
}

/// The id of a Preferences category's section in preferences.html: the
/// category's name as a heading id ("Cloud OCR" is "cloud-ocr").
pub(crate) fn preferences_section(category: &str) -> String {
    category.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-")
}

/// The URL to open for a page and section: a plain path when there is no
/// section, and a `file:` address with the fragment when there is one.
pub(crate) fn target_for(path: &std::path::Path, section: &str) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if section.is_empty() {
        return path.to_string_lossy().into_owned();
    }
    let mut out = String::from("file:///");
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out.push('#');
    out.push_str(section);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
    }

    fn all_sources() -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for dir in [src_dir(), src_dir().join("dialogs")] {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                if e.path().extension().and_then(|x| x.to_str()) == Some("rs") {
                    out.push(e.path());
                }
            }
        }
        out
    }

    /// Every window class a dialog registers has an entry.
    #[test]
    fn every_dialog_class_has_help() {
        let re = regex::Regex::new(r#""(ScanMaster[A-Za-z0-9]*Class)""#).unwrap();
        let mut missing = std::collections::BTreeSet::new();
        for path in all_sources() {
            if path.file_name().and_then(|n| n.to_str()) == Some("help_map.rs") {
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            for c in re.captures_iter(&text) {
                let class = &c[1];
                if help_for_class(class).is_none() && !NOT_DIALOGS.contains(&class) {
                    missing.insert(class.to_string());
                }
            }
        }
        assert!(missing.is_empty(), "dialogs with no help entry in help_map.rs: {missing:?}");
    }

    /// Every entry names a page and a section that exist in the help.
    #[test]
    fn every_help_entry_exists() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../help");
        let id_re = regex::Regex::new(r#"\sid="([^"]+)""#).unwrap();
        let mut problems = Vec::new();
        for (class, page, section) in DIALOG_HELP {
            let file = dir.join(format!("{page}.html"));
            let Ok(html) = std::fs::read_to_string(&file) else {
                problems.push(format!("{class}: no page {page}"));
                continue;
            };
            if !section.is_empty() && !id_re.captures_iter(&html).any(|c| &c[1] == *section) {
                problems.push(format!("{class}: no section {section} on {page}"));
            }
        }
        // Each Preferences category has its section.
        let prefs = std::fs::read_to_string(dir.join("preferences.html")).unwrap();
        for cat in crate::dialogs::preferences::category_names() {
            let id = preferences_section(cat);
            if !id_re.captures_iter(&prefs).any(|c| c[1] == id) {
                problems.push(format!("Preferences category {cat}: no section {id}"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn no_class_is_listed_twice() {
        let mut seen = std::collections::HashSet::new();
        for (c, _, _) in DIALOG_HELP {
            assert!(seen.insert(*c), "{c} twice");
        }
    }

    #[test]
    fn an_address_with_a_section_is_a_file_url() {
        let url = target_for(std::path::Path::new(r"C:\Program Files\Scan Master\help\tables.html"), "table-look");
        assert_eq!(url, "file:///C:/Program%20Files/Scan%20Master/help/tables.html#table-look");
        assert_eq!(target_for(std::path::Path::new(r"C:\h\a.html"), ""), r"C:\h\a.html");
    }

    #[test]
    fn preferences_sections_come_from_category_names() {
        assert_eq!(preferences_section("Cloud OCR"), "cloud-ocr");
        assert_eq!(preferences_section("API Keys"), "api-keys");
        assert_eq!(preferences_section("General"), "general");
    }
}
