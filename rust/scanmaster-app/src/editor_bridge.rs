//! Async WebView2 host bridge - the Rust equivalent of
//! `ScanMaster.App/Editor/ProseMirror/ScanMasterProseMirrorEditor.cs`'s C#
//! `async` API surface (`SelectAsync`, `InsertTextAtCaretAsync`, etc., all
//! built over `ExecuteScriptAsync`).
//!
//! **Threading model, decided explicitly (not the default choice):**
//! WebView2's COM objects (`ICoreWebView2`, `ICoreWebView2Controller`, ...)
//! are apartment-threaded (STA) - every call, and every completion callback,
//! must happen on the one OS thread that created them. That thread is also
//! the thread that must keep pumping Win32 messages (`GetMessage`/
//! `DispatchMessage`), since WebView2's own completion handlers are
//! delivered as a side effect of this thread's message pump running, not via
//! any OS-level I/O readiness tokio's normal reactor could observe.
//!
//! So this module does NOT use `tokio::spawn` (which requires `Send`
//! futures - COM interfaces aren't `Send`) or a multi-threaded runtime.
//! `main.rs` builds a single `current_thread` `tokio::runtime::Runtime` plus
//! a `tokio::task::LocalSet`, both driven from the SAME thread that owns the
//! window and pumps messages; `main.rs`'s own message loop interleaves
//! `PeekMessageW`/`DispatchMessageW` with `.await` points so the executor
//! gets scheduling turns between messages, but everything still runs on one
//! thread - a real async *interface* (real `.await`, real non-blocking
//! callers), without the false promise of real OS-thread parallelism WebView2
//! itself doesn't allow here.
//!
//! Each async method here follows the same shape: register a `create()`-based
//! (non-blocking) completion handler from the relevant `webview2_com`
//! `*CompletedHandler`, have it forward its result through a
//! `tokio::sync::oneshot` channel, then `.await` the receiver. This
//! deliberately does NOT use `webview2_com`'s own `wait_for_async_operation`
//! helper - that helper pumps its OWN nested message loop internally
//! (`wait_with_pump`) to block synchronously, which is exactly the
//! synchronous-blocking design this module exists to replace.

use std::time::Duration;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Environment, ICoreWebView2Settings3,
    ICoreWebView2_3, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
    COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_UP,
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, ExecuteScriptCompletedHandler,
};
use windows::core::Interface;
use windows::Win32::Foundation::{E_FAIL, E_POINTER, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, PostMessageW, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// One editor-bridge call's worth of round-trip timeout. WebView2 completion
/// handlers normally fire within milliseconds; this exists only to turn a
/// genuinely wedged bridge (WebView2 process crashed, `editor-api.js` threw
/// before posting a response) into a clean error instead of an unbounded
/// hang - the same "never hang forever on the UI thread" instinct as the C#
/// side's own defensive patterns elsewhere in this project.
const CALL_TIMEOUT: Duration = Duration::from_secs(15);

/// Thin, cloneable wrapper around the live `ICoreWebView2` (COM interfaces
/// are refcounted and `Clone` in `windows-rs` - cloning this is cheap and
/// safe to hand to multiple `spawn_local` tasks on the same thread).
#[derive(Clone)]
pub struct EditorBridge {
    webview: ICoreWebView2,
}

// Most of this ~55-member API surface is a mechanical port from
// ScanMasterProseMirrorEditor.cs, not yet all individually exercised by
// `main.rs`'s harness (`run_bridge_harness` covers a representative slice,
// not every member - see its own doc comment). Deliberate, not an oversight:
// each is `pub` and structurally complete, matching the C# Phase 14 pattern
// of "exists standalone, not wired into every call site yet."
#[allow(dead_code)]
impl EditorBridge {
    pub fn new(webview: ICoreWebView2) -> Self {
        Self { webview }
    }

    /// The one true async primitive every higher-level method is built on:
    /// run `script` in the page and return its `ExecuteScript` result
    /// (itself always a JSON-encoded string, per the WebView2 API contract -
    /// callers that expect a JSON value from a `JSON.stringify(...)` script
    /// therefore see double-encoded JSON, matching the existing synchronous
    /// demo in `main.rs` this replaces).
    pub async fn execute_script(&self, script: &str) -> windows::core::Result<String> {
        let (tx, rx) = tokio::sync::oneshot::channel::<windows::core::Result<String>>();

        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |error_code, result| {
            let _ = tx.send(error_code.map(|_| result));
            Ok(())
        }));

        unsafe {
            self.webview
                .ExecuteScript(&windows::core::HSTRING::from(script), &handler)?;
        }

        await_with_timeout(rx).await
    }

    /// Mirrors the round-trip the synchronous Phase 0 spike already proved
    /// (`JSON.stringify({ mounted: !!window.editorApi })`), now as a real
    /// `async fn` a caller can `.await` without blocking the UI thread.
    pub async fn is_mounted(&self) -> windows::core::Result<bool> {
        let outer = self
            .execute_script("JSON.stringify({ mounted: !!window.editorApi })")
            .await?;
        // ExecuteScript's own result is itself a JSON string containing the
        // page script's JSON.stringify output - one extra decode layer
        // versus a plain JS expression result.
        let inner: String = serde_json::from_str(&outer).unwrap_or_default();
        let value: serde_json::Value = serde_json::from_str(&inner).unwrap_or_default();
        Ok(value.get("mounted").and_then(|v| v.as_bool()).unwrap_or(false))
    }

    // -----------------------------------------------------------------
    // JS call helpers - Rust equivalents of ScanMasterProseMirrorEditor.cs's
    // RawAsync/InvokeJsonAsync<T>/InvokeVoidAsync/Arg. Every method below
    // mirrors one C# method by the same name (PascalCase Async suffix there,
    // snake_case here), including WHICH decode shape it uses - some JS calls
    // return a value ExecuteScript encodes directly (single decode), others
    // wrap themselves in an explicit `JSON.stringify(...)` and so need a
    // second decode of the resulting JSON-string-within-a-string. This is
    // preserved call-by-call exactly as the C# source has it, not normalized
    // to one style, since the split itself reflects a real (if unexplained
    // in the C# comments) empirical choice already made and tested there.
    // -----------------------------------------------------------------

    async fn invoke_void(&self, call: &str) -> windows::core::Result<()> {
        self.execute_script(call).await?;
        Ok(())
    }

    /// Single-decode: `call` is a plain JS expression whose value
    /// `ExecuteScript` already returns JSON-encoded directly.
    async fn invoke_json<T: serde::de::DeserializeOwned>(&self, call: &str) -> windows::core::Result<T> {
        let json = self.execute_script(call).await?;
        serde_json::from_str(&json).map_err(to_win_err)
    }

    /// Double-decode: `call` wraps itself in `JSON.stringify(...)`, so
    /// `ExecuteScript`'s own result is a JSON string literal containing that
    /// JSON text - unwrap once to get the real payload string.
    async fn invoke_json_stringify(&self, call: &str) -> windows::core::Result<String> {
        let outer = self.execute_script(call).await?;
        serde_json::from_str(&outer).map_err(to_win_err)
    }

    fn js_arg<T: serde::Serialize>(value: &T) -> String {
        serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
    }

    // -----------------------------------------------------------------
    // Document load / extract (Phase 13 mapper, scanmaster_core::prosemirror)
    // -----------------------------------------------------------------

    pub async fn load_document(&self, document: &scanmaster_core::Document) -> windows::core::Result<()> {
        let wrapper = scanmaster_core::prosemirror::to_json(document);
        let doc_value = wrapper.get("doc").cloned().unwrap_or(serde_json::Value::Null);
        let doc_json = serde_json::to_string(&doc_value).unwrap_or_else(|_| "null".to_string());
        self.invoke_void(&format!("window.editorApi.loadDocument({doc_json})")).await
    }

    /// Extracts the live editor content back into a `Document`. Metadata,
    /// page layout, styles, and notes - side data the ProseMirror doc tree
    /// itself doesn't carry - come from `metadata_source` (typically the
    /// `Document` last passed to `load_document`), combined with the
    /// freshly-edited page content.
    pub async fn extract_document(
        &self,
        metadata_source: &scanmaster_core::Document,
    ) -> windows::core::Result<scanmaster_core::Document> {
        let inner = self
            .invoke_json_stringify("JSON.stringify(window.editorApi.extractDocument())")
            .await?;
        let doc_value: serde_json::Value = serde_json::from_str(&inner).map_err(to_win_err)?;
        let mut wrapper = scanmaster_core::prosemirror::to_json(metadata_source);
        if let Some(obj) = wrapper.as_object_mut() {
            obj.insert("doc".to_string(), doc_value);
        }
        scanmaster_core::prosemirror::from_json(&wrapper).map_err(to_win_err)
    }

    // -----------------------------------------------------------------
    // Selection / focus
    // -----------------------------------------------------------------

    pub async fn focus_native(&self) -> windows::core::Result<()> {
        self.invoke_void("window.editorApi.focusNative()").await
    }

    pub async fn has_native_focus(&self) -> windows::core::Result<bool> {
        self.invoke_json("window.editorApi.hasNativeFocus()").await
    }

    pub async fn get_selection(&self) -> windows::core::Result<(i32, i32)> {
        let json = self.execute_script("window.editorApi.getSelection()").await?;
        let n: serde_json::Value = serde_json::from_str(&json).map_err(to_win_err)?;
        Ok((
            n["start"].as_i64().unwrap_or(0) as i32,
            n["end"].as_i64().unwrap_or(0) as i32,
        ))
    }

    pub async fn select(&self, start: i32, end: i32) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.select({start}, {end})")).await
    }

    pub async fn select_all(&self) -> windows::core::Result<()> {
        self.invoke_void("window.editorApi.selectAll()").await
    }

    pub async fn get_selected_text(&self) -> windows::core::Result<String> {
        self.invoke_json("window.editorApi.getSelectedText()").await
    }

    pub async fn get_word_at(&self, position: i32) -> windows::core::Result<Option<(i32, i32, String)>> {
        let json = self
            .execute_script(&format!("window.editorApi.getWordAt({position})"))
            .await?;
        let value: serde_json::Value = serde_json::from_str(&json).map_err(to_win_err)?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(Some((
            value["start"].as_i64().unwrap_or(0) as i32,
            value["end"].as_i64().unwrap_or(0) as i32,
            value["text"].as_str().unwrap_or_default().to_string(),
        )))
    }

    // -----------------------------------------------------------------
    // Text ops
    // -----------------------------------------------------------------

    pub async fn get_text_range(&self, start: i32, end: i32) -> windows::core::Result<String> {
        self.invoke_json(&format!("window.editorApi.getTextRange({start}, {end})")).await
    }

    pub async fn get_document_length(&self) -> windows::core::Result<i32> {
        self.invoke_json("window.editorApi.getDocumentLength()").await
    }

    pub async fn insert_text_at_caret(&self, text: &str) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.insertTextAtCaret({})",
            Self::js_arg(&text)
        ))
        .await
    }

    pub async fn replace_range(&self, start: i32, end: i32, text: &str) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.replaceRange({start}, {end}, {})",
            Self::js_arg(&text)
        ))
        .await
    }

    // -----------------------------------------------------------------
    // Character formatting
    // -----------------------------------------------------------------

    pub async fn set_selection_bold(&self, v: bool) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionBold({v})")).await
    }
    pub async fn set_selection_italic(&self, v: bool) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionItalic({v})")).await
    }
    pub async fn set_selection_underline(&self, v: bool) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionUnderline({v})")).await
    }
    pub async fn set_selection_strikethrough(&self, v: bool) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionStrikethrough({v})")).await
    }
    pub async fn get_selection_strikethrough(&self) -> windows::core::Result<bool> {
        self.invoke_json("window.editorApi.getSelectionStrikethrough()").await
    }
    pub async fn set_selection_superscript(&self, v: bool) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionSuperscript({v})")).await
    }
    pub async fn set_selection_subscript(&self, v: bool) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionSubscript({v})")).await
    }
    pub async fn set_selection_foreground_color(&self, rgb: i32) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionForegroundColor({rgb})")).await
    }
    pub async fn set_selection_highlight_color(&self, rgb: Option<i32>) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.setSelectionHighlightColor({})",
            Self::js_arg(&rgb)
        ))
        .await
    }
    pub async fn set_selection_font_family(&self, font_name: &str) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.setSelectionFontFamily({})",
            Self::js_arg(&font_name)
        ))
        .await
    }
    pub async fn set_selection_font_size(&self, points: f64) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionFontSize({points})")).await
    }
    pub async fn set_selection_language(&self, lcid: i32) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionLanguage({lcid})")).await
    }
    pub async fn get_selection_language(&self) -> windows::core::Result<i32> {
        self.invoke_json("window.editorApi.getSelectionLanguage()").await
    }

    pub async fn get_selection_formatting(&self) -> windows::core::Result<EditorSelectionFormatting> {
        let inner = self
            .invoke_json_stringify("JSON.stringify(window.editorApi.getSelectionFormatting())")
            .await?;
        let f: serde_json::Value = serde_json::from_str(&inner).map_err(to_win_err)?;
        Ok(EditorSelectionFormatting {
            bold: f["bold"].as_bool().unwrap_or(false),
            italic: f["italic"].as_bool().unwrap_or(false),
            underline: f["underline"].as_bool().unwrap_or(false),
            strikethrough: f["strikethrough"].as_bool().unwrap_or(false),
            superscript: f["superscript"].as_bool().unwrap_or(false),
            subscript: f["subscript"].as_bool().unwrap_or(false),
            font_face: f["fontFace"].as_str().map(str::to_string),
            font_size: f["fontSize"].as_i64().map(|v| v as i32),
            colour: f["colour"].as_str().map(str::to_string),
            highlight: f["highlight"].as_str().map(str::to_string),
            alignment: f["alignment"].as_str().unwrap_or_default().to_string(),
            style_name: f["styleName"].as_str().unwrap_or_default().to_string(),
        })
    }

    // -----------------------------------------------------------------
    // Paragraph formatting
    // -----------------------------------------------------------------

    pub async fn set_selection_alignment(&self, alignment: &str) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.setSelectionAlignment({})",
            Self::js_arg(&alignment)
        ))
        .await
    }
    pub async fn set_selection_left_indent(&self, twips: i32) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionLeftIndent({twips})")).await
    }
    pub async fn set_selection_space_before(&self, twips: i32) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionSpaceBefore({twips})")).await
    }
    pub async fn set_selection_space_after(&self, twips: i32) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionSpaceAfter({twips})")).await
    }
    pub async fn set_selection_heading_level(&self, level: i32) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setSelectionHeadingLevel({level})")).await
    }
    pub async fn set_selection_paragraph_style_name(&self, name: &str) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.setSelectionParagraphStyleName({})",
            Self::js_arg(&name)
        ))
        .await
    }
    pub async fn get_style_name_at_caret(&self) -> windows::core::Result<String> {
        self.invoke_json("window.editorApi.getStyleNameAtCaret()").await
    }

    pub async fn get_paragraph_style_ranges(&self) -> windows::core::Result<Vec<(i32, i32, String)>> {
        let inner = self
            .invoke_json_stringify("JSON.stringify(window.editorApi.getParagraphStyleRanges())")
            .await?;
        let arr: Vec<serde_json::Value> = serde_json::from_str(&inner).map_err(to_win_err)?;
        Ok(arr
            .into_iter()
            .map(|item| {
                let a = item.as_array().cloned().unwrap_or_default();
                (
                    a.first().and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    a.get(1).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    a.get(2).and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                )
            })
            .collect())
    }

    // -----------------------------------------------------------------
    // Document-level formatting / view
    // -----------------------------------------------------------------

    pub async fn set_whole_document_font_and_color(
        &self,
        font_face: Option<&str>,
        points: Option<f64>,
        fore_rgb: Option<i32>,
    ) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.setWholeDocumentFontAndColor({}, {}, {})",
            Self::js_arg(&font_face),
            Self::js_arg(&points),
            Self::js_arg(&fore_rgb)
        ))
        .await
    }
    pub async fn set_zoom(&self, numerator: i32, denominator: i32) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setZoom({numerator}, {denominator})")).await
    }
    pub async fn set_background_color(&self, rgb: Option<i32>) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setBackgroundColor({})", Self::js_arg(&rgb)))
            .await
    }

    // -----------------------------------------------------------------
    // Edit commands
    // -----------------------------------------------------------------

    pub async fn undo(&self) -> windows::core::Result<()> {
        self.invoke_void("window.editorApi.undo()").await
    }
    pub async fn redo(&self) -> windows::core::Result<()> {
        self.invoke_void("window.editorApi.redo()").await
    }
    pub async fn cut(&self) -> windows::core::Result<()> {
        self.invoke_void("window.editorApi.cut()").await
    }
    pub async fn copy(&self) -> windows::core::Result<()> {
        self.invoke_void("window.editorApi.copy()").await
    }
    pub async fn paste(&self) -> windows::core::Result<()> {
        self.invoke_void("window.editorApi.paste()").await
    }

    // -----------------------------------------------------------------
    // Images
    // -----------------------------------------------------------------

    pub async fn insert_image_at_caret(
        &self,
        image_bytes: &[u8],
        mime_type: &str,
        alt_text: Option<&str>,
        width: Option<i32>,
        height: Option<i32>,
    ) -> windows::core::Result<()> {
        let base64_bytes = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, image_bytes);
        self.invoke_void(&format!(
            "window.editorApi.insertImageAtCaret({}, {}, {}, {}, {})",
            Self::js_arg(&base64_bytes),
            Self::js_arg(&mime_type),
            Self::js_arg(&alt_text),
            Self::js_arg(&width),
            Self::js_arg(&height)
        ))
        .await
    }

    pub async fn get_image_at_caret(&self) -> windows::core::Result<Option<(i32, Option<String>, Vec<u8>)>> {
        self.parse_image_result("JSON.stringify(window.editorApi.getImageAtCaret())").await
    }

    pub async fn get_image_at(&self, position: i32) -> windows::core::Result<Option<(i32, Option<String>, Vec<u8>)>> {
        self.parse_image_result(&format!("JSON.stringify(window.editorApi.getImageAt({position}))"))
            .await
    }

    async fn parse_image_result(&self, call: &str) -> windows::core::Result<Option<(i32, Option<String>, Vec<u8>)>> {
        let outer = self.execute_script(call).await?;
        let inner: Option<String> = serde_json::from_str(&outer).map_err(to_win_err)?;
        let inner = match inner {
            Some(s) if s != "null" => s,
            _ => return Ok(None),
        };
        let node: serde_json::Value = serde_json::from_str(&inner).map_err(to_win_err)?;
        let data_uri = node["dataUri"].as_str().unwrap_or_default();
        let base64_part = data_uri.split_once(',').map(|(_, b)| b).unwrap_or_default();
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, base64_part)
            .map_err(to_win_err)?;
        Ok(Some((
            node["index"].as_i64().unwrap_or(0) as i32,
            node["altText"].as_str().map(str::to_string),
            bytes,
        )))
    }

    pub async fn set_image_alt_text_at(&self, index: i32, alt_text: &str) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.setImageAltTextAt({index}, {})",
            Self::js_arg(&alt_text)
        ))
        .await
    }

    // -----------------------------------------------------------------
    // Notes / tables / breaks
    // -----------------------------------------------------------------

    pub async fn insert_note_ref_at_caret(&self, note_id: &str, display_number: &str) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.insertNoteRefAtCaret({}, {})",
            Self::js_arg(&note_id),
            Self::js_arg(&display_number)
        ))
        .await
    }

    pub async fn insert_table_at_caret(
        &self,
        rows: i32,
        cols: i32,
        cell_text: Option<&Vec<Vec<String>>>,
    ) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.insertTableAtCaret({rows}, {cols}, {})",
            Self::js_arg(&cell_text)
        ))
        .await
    }

    pub async fn insert_page_break_at_caret(&self) -> windows::core::Result<()> {
        self.invoke_void("window.editorApi.insertPageBreakAtCaret()").await
    }

    // -----------------------------------------------------------------
    // Spell check
    // -----------------------------------------------------------------

    pub async fn set_live_spell_check(&self, enabled: bool) -> windows::core::Result<()> {
        self.invoke_void(&format!("window.editorApi.setLiveSpellCheck({enabled})")).await
    }
    pub async fn is_live_spell_check_enabled(&self) -> windows::core::Result<bool> {
        self.invoke_json("window.editorApi.isLiveSpellCheckEnabled()").await
    }

    // -----------------------------------------------------------------
    // Find / replace
    // -----------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub async fn find_next(
        &self,
        pattern: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
        from_position: i32,
        forward: bool,
    ) -> windows::core::Result<Option<(i32, i32)>> {
        let call = format!(
            "JSON.stringify(window.editorApi.findNext({}, {match_case}, {whole_word}, {use_regex}, {from_position}, {forward}))",
            Self::js_arg(&pattern)
        );
        let outer = self.execute_script(&call).await?;
        let inner: Option<String> = serde_json::from_str(&outer).map_err(to_win_err)?;
        let inner = match inner {
            Some(s) if s != "null" => s,
            _ => return Ok(None),
        };
        let n: serde_json::Value = serde_json::from_str(&inner).map_err(to_win_err)?;
        Ok(Some((
            n["start"].as_i64().unwrap_or(0) as i32,
            n["end"].as_i64().unwrap_or(0) as i32,
        )))
    }

    pub async fn replace_all(
        &self,
        pattern: &str,
        replacement: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
    ) -> windows::core::Result<i32> {
        self.invoke_json(&format!(
            "window.editorApi.replaceAll({}, {}, {match_case}, {whole_word}, {use_regex})",
            Self::js_arg(&pattern),
            Self::js_arg(&replacement)
        ))
        .await
    }

    pub async fn replace_selection_if_matches(
        &self,
        pattern: &str,
        replacement: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
    ) -> windows::core::Result<bool> {
        self.invoke_json(&format!(
            "window.editorApi.replaceSelectionIfMatches({}, {}, {match_case}, {whole_word}, {use_regex})",
            Self::js_arg(&pattern),
            Self::js_arg(&replacement)
        ))
        .await
    }

    // -----------------------------------------------------------------
    // Autocorrect / dirty tracking
    // -----------------------------------------------------------------

    pub async fn set_autocorrect_rules(
        &self,
        rules: &std::collections::HashMap<String, String>,
    ) -> windows::core::Result<()> {
        self.invoke_void(&format!(
            "window.editorApi.setAutocorrectRules({})",
            Self::js_arg(&rules)
        ))
        .await
    }
    pub async fn is_dirty(&self) -> windows::core::Result<bool> {
        self.invoke_json("window.editorApi.isDirty()").await
    }
    pub async fn clear_dirty(&self) -> windows::core::Result<()> {
        self.invoke_void("window.editorApi.clearDirty()").await
    }
}

/// Rust equivalent of the C# `EditorSelectionFormatting` sealed record.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorSelectionFormatting {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub font_face: Option<String>,
    pub font_size: Option<i32>,
    pub colour: Option<String>,
    pub highlight: Option<String>,
    pub alignment: String,
    pub style_name: String,
}

fn to_win_err<E: std::fmt::Display>(e: E) -> windows::core::Error {
    windows::core::Error::new(E_FAIL, e.to_string())
}

async fn await_with_timeout<T>(
    rx: tokio::sync::oneshot::Receiver<windows::core::Result<T>>,
) -> windows::core::Result<T> {
    match tokio::time::timeout(CALL_TIMEOUT, rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(windows::core::Error::new(E_FAIL, "editor bridge call sender dropped")),
        Err(_) => Err(windows::core::Error::new(E_FAIL, "editor bridge call timed out")),
    }
}

async fn create_environment_async() -> windows::core::Result<ICoreWebView2Environment> {
    let (tx, rx) = tokio::sync::oneshot::channel();

    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, environment| {
            let result = error_code
                .and_then(|_| environment.ok_or_else(|| windows::core::Error::from(E_POINTER)));
            let _ = tx.send(result);
            Ok(())
        },
    ));

    unsafe {
        webview2_com::Microsoft::Web::WebView2::Win32::CreateCoreWebView2Environment(&handler)?;
    }

    await_with_timeout(rx).await
}

async fn create_controller_async(
    environment: &ICoreWebView2Environment,
    hwnd: HWND,
) -> windows::core::Result<ICoreWebView2Controller> {
    let (tx, rx) = tokio::sync::oneshot::channel();

    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            let result = error_code
                .and_then(|_| controller.ok_or_else(|| windows::core::Error::from(E_POINTER)));
            let _ = tx.send(result);
            Ok(())
        },
    ));

    unsafe {
        environment.CreateCoreWebView2Controller(hwnd, &handler)?;
    }

    await_with_timeout(rx).await
}

/// Full async replacement for the old synchronous `init_webview`'s
/// environment/controller/virtual-host-mapping setup. Does NOT navigate or
/// wire `WebMessageReceived` - `main.rs` still owns that, since it's
/// specific to this particular host page, not the general bridge.
pub async fn create_webview(
    hwnd: HWND,
    web_root: &std::path::Path,
    virtual_host: &str,
) -> windows::core::Result<(ICoreWebView2Controller, ICoreWebView2)> {
    let environment = create_environment_async().await?;
    let controller = create_controller_async(&environment, hwnd).await?;

    let mut client_rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client_rect);
        controller.SetBounds(client_rect)?;
        controller.SetIsVisible(true)?;
    }

    let webview: ICoreWebView2 = unsafe { controller.CoreWebView2()? };

    // Real, confirmed bug (reported by real testing, not caught by any
    // automated check this project has run so far): Ctrl+O/Ctrl+P/Ctrl+F/
    // Ctrl+S and friends never reached this app's own accelerator table at
    // all while focus was inside the WebView2 content. Root cause:
    // Chromium's browser-chrome keyboard shortcuts (WebView2's
    // `AreBrowserAcceleratorKeysEnabled`, true by default) intercept and
    // fully consume these combinations itself - as real "open/print/find/
    // save the current page" browser commands - before they ever generate
    // the WM_KEYDOWN/WM_SYSKEYDOWN this app's own `TranslateAcceleratorW`
    // loop (`main.rs::message_pump_loop`) or the `AcceleratorKeyPressed`
    // Alt/F10/F6 forwarding above needs to see. This is the SAME class of
    // problem the Alt/F10/F6 fix already documents (WebView2 swallowing a
    // key before the host ever sees it), just for a much larger set of
    // keys that don't route through `AcceleratorKeyPressed` at all -
    // disabling this setting is the documented Microsoft fix (the WebView2
    // sample apps that host their own menu/accelerator system do the same)
    // rather than trying to special-case every affected combination
    // through the SYSTEM_KEY forwarding path above.
    unsafe {
        let settings3: ICoreWebView2Settings3 = webview.Settings()?.cast()?;
        settings3.SetAreBrowserAcceleratorKeysEnabled(false)?;
        {
            let mut check = Default::default();
            let _ = settings3.AreBrowserAcceleratorKeysEnabled(&mut check);
            println!("[kbdiag] AreBrowserAcceleratorKeysEnabled after disable = {check:?}");
        }
    }

    let web_root_str = web_root.to_string_lossy().to_string();
    unsafe {
        webview
            .cast::<ICoreWebView2_3>()?
            .SetVirtualHostNameToFolderMapping(
                &windows::core::HSTRING::from(virtual_host),
                &windows::core::HSTRING::from(web_root_str.as_str()),
                webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
            )?;
    }

    // Real, confirmed keyboard-accessibility bug, found via actual synthetic
    // SendInput testing (not assumed): with real focus inside the WebView2
    // content (the normal state, since `move_focus_into_webview` puts it
    // there), pressing Alt does NOT reliably open the menu bar. Root cause,
    // matching a well-documented WebView2 gap (see MicrosoftEdge/
    // WebView2Feedback issue reports of the same symptom): "system" keys
    // (Alt, F10) are consumed by WebView2's own internal input handling
    // while its content has focus, so the WM_SYSKEYDOWN/WM_SYSKEYUP(VK_MENU)
    // pair that would normally reach this frame's DefWindowProcW - the
    // thing that actually enters Win32's native menu-mnemonic tracking mode
    // - never arrives at all. Fixed the Microsoft-documented way (the same
    // pattern WebView2's own WPF sample app uses): handle
    // `AcceleratorKeyPressed`, and for Alt/F10 system-key events, mark the
    // event `Handled` (so WebView2 does not ALSO process it) and re-post
    // the identical WM_SYSKEYDOWN/WM_SYSKEYUP (same virtual key, same
    // original LPARAM) to the frame window.
    //
    // Real bug in the FIRST version of this fix, found by adding temporary
    // `println!` diagnostics rather than assuming the fix worked just
    // because it compiled and the event visibly fired: only
    // COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN was forwarded (as
    // WM_SYSKEYDOWN), not COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_UP (as
    // WM_SYSKEYUP) - but Win32's classic "tap Alt alone to enter menu
    // mnemonic mode" behavior triggers on the Alt KEY-UP transition, not
    // key-down (this mirrors how a real physical Alt tap works in any
    // standard Win32 app: holding Alt alone does nothing until it's
    // released). The diagnostic log confirmed both SYSTEM_KEY_DOWN and
    // SYSTEM_KEY_UP events for vk=0x12 (VK_MENU) were genuinely firing, but
    // only the DOWN half was ever being forwarded - DefWindowProcW never
    // saw the matching UP to complete the transition into menu mode. Fixed
    // by forwarding both kinds to their matching WM_SYSKEYDOWN/WM_SYSKEYUP.
    let mut _accel_token = Default::default();
    unsafe {
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = Default::default();
                let mut vk: u32 = 0;
                let mut lparam_raw: i32 = 0;
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut vk)?;
                args.KeyEventLParam(&mut lparam_raw)?;
                {
                    println!("[kbdiag] AcceleratorKeyPressed kind={kind:?} vk=0x{vk:X}");
                }
                const VK_MENU: u32 = 0x12;

                // Real root cause, found via the user's own real keyboard
                // testing after two earlier attempts at this handler both
                // still failed for them: the PREVIOUS version of this fix
                // forwarded a synthesized WM_KEYDOWN/WM_SYSKEYDOWN straight
                // to `wndproc` via `SendMessageW` - but `SendMessageW` calls
                // the window procedure DIRECTLY, bypassing this thread's real
                // message QUEUE entirely. `TranslateAcceleratorW` (the only
                // thing that knows about `main.rs`'s accelerator table) ONLY
                // ever sees messages retrieved from that real queue via
                // `PeekMessageW`/`GetMessage` - a `SendMessageW`-delivered
                // message never reaches it, no matter which key is
                // forwarded. That's why F6 (which `wndproc` hand-special-
                // cases for itself, independent of the accelerator table)
                // appeared to work in earlier testing while every other real
                // shortcut (Ctrl+O and the rest) silently did nothing -
                // confirmed by adding temporary diagnostic logging and
                // having the user run it with a real keyboard, not assumed
                // or re-guessed a third time.
                //
                // Real fix: skip message synthesis entirely for anything
                // that maps to a real app command. Look the current
                // modifier+key combination up directly against
                // `main::accelerator_specs()` (the exact same source of
                // truth `build_accelerators()`'s real `ACCEL` table uses)
                // and invoke `handle_command` immediately - no dependency on
                // which Win32 pipeline a given message happens to flow
                // through.
                let ctrl_held = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL.0 as i32) < 0;
                let shift_held = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT.0 as i32) < 0;
                let alt_held = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(VK_MENU as i32) < 0;
                let is_key_down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
                if is_key_down {
                    if let Some(cmd) = crate::accelerator_command_for(vk, ctrl_held, shift_held, alt_held) {
                        args.SetHandled(true)?;
                        crate::handle_command(cmd, hwnd);
                        return Ok(());
                    }
                }

                // Real, second-round gap found via the user's own real
                // testing (Alt+F - a menu MNEMONIC, not an accelerator - did
                // nothing even after the direct-dispatch fix above): bare Alt
                // and F10 aren't the only system-key events with no
                // corresponding command id. Menu-mnemonic letters (Alt+F for
                // File, Alt+E for Edit, ...) are NOT accelerator-table
                // entries at all in Win32 - the underlined-letter mnemonic
                // system is separate machinery, triggered by DefWindowProcW
                // receiving a genuine WM_SYSCHAR for the letter while Alt is
                // held. The previous version only forwarded vk==VK_MENU/F10
                // specifically, so every OTHER system-key event (any real
                // Alt+<letter> mnemonic) fell through both branches and was
                // silently dropped - args.SetHandled was never even called,
                // so WebView2 was free to swallow it some other way too.
                //
                // A second attempt at this same fallback (broadening the vk
                // filter and manually calling `TranslateMessage`+
                // `DispatchMessageW` on a hand-built `MSG`) was STILL wrong,
                // confirmed via the user's own real testing + diagnostic
                // logging: it worked when real focus was on `StatusBar` (an
                // ordinary Win32 control, whose Alt keys travel through this
                // thread's genuine message queue and `message_pump_loop`'s
                // own `PeekMessageW` retrieval), but NOT when focus was in
                // WebView2, using this exact same `TranslateMessage`/
                // `DispatchMessageW` fallback. The difference: Win32's
                // "tap Alt alone to enter/highlight the menu bar" behavior is
                // tracked by an OS-level mechanism tied to messages actually
                // being retrieved from the thread's real queue via
                // `PeekMessageW`/`GetMessage` - calling `TranslateMessage`/
                // `DispatchMessageW` directly on a hand-built `MSG`, without
                // ever putting it through that retrieval step, does not
                // participate in that tracking, even though it reaches the
                // exact same `wndproc`/`DefWindowProcW` code. This is the
                // same class of "which Win32 pipeline stage a message
                // actually flows through matters, not just which function
                // eventually sees it" lesson as the original
                // `SendMessageW`-bypasses-`TranslateAcceleratorW` bug above,
                // just one stage further down.
                //
                // Real fix: use `PostMessageW`, which genuinely enqueues onto
                // this thread's real message queue - `message_pump_loop`'s
                // own `PeekMessageW` loop then retrieves it exactly like a
                // real hardware keystroke, running it through the same
                // `TranslateAcceleratorW` -> `TranslateMessage` ->
                // `DispatchMessageW` sequence already proven (via the
                // `StatusBar` case in this same log) to make bare-Alt/
                // mnemonic tracking work correctly.
                let sys_msg = match kind {
                    k if k == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN => Some(WM_SYSKEYDOWN),
                    k if k == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_UP => Some(WM_SYSKEYUP),
                    _ => None,
                };
                if let Some(message) = sys_msg {
                    args.SetHandled(true)?;
                    let _ = PostMessageW(Some(hwnd), message, WPARAM(vk as usize), LPARAM(lparam_raw as isize));
                }
                Ok(())
            })),
            &mut _accel_token,
        )?;
    }

    Ok((controller, webview))
}
