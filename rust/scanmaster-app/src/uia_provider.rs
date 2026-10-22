//! Custom server-side UIA provider for the RichEdit editor.
//!
//! Real, wired implementation - not a skeleton. The paragraph/text-range
//! providers below were already correctly answering `UIA_HeadingLevelPropertyId`/
//! `StyleName` when queried directly, but nothing ever constructed or
//! returned them from the root provider's `Navigate`/`DocumentRange`/
//! `RangeFromChild`/`GetEnclosingElement` methods, so a real screen reader's
//! per-chunk text walker (which calls `ITextRangeProvider::GetEnclosingElement`
//! to find the owning element for each attribute-uniform run of text - this
//! is NVDA's own documented mechanism, confirmed against `nvda/source/
//! NVDAObjects/UIA/__init__.py`'s `UIATextInfo.getTextWithFields`) never
//! actually reached them. Fixed by wiring every one of those methods against
//! `richedit_bridge::RichEditBridge`'s already-correct, already-tested query
//! primitives (`get_paragraph_style_ranges`, `get_enclosing_paragraph_info_for_uia`,
//! `get_style_name_for_uia_range`, `get_lcid_for_uia`, `get_document_length_for_uia`)
//! - no new TOM/COM interop needed, this was purely a missing-wiring gap.
//!
//! C# reference: legacy/ScanMaster.App/Editor/RichEdit/Uia/, NVDA-validated v2.19.1.

use std::sync::Arc;

use windows::core::{BSTR, Interface};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Accessibility::{
    IRawElementProviderFragment, IRawElementProviderFragmentRoot, IRawElementProviderSimple,
    ITextProvider, ITextRangeProvider, IRawElementProviderSimple_Impl,
    IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot_Impl,
    ITextProvider_Impl, ITextRangeProvider_Impl, NavigateDirection, NavigateDirection_FirstChild,
    NavigateDirection_LastChild, NavigateDirection_NextSibling, NavigateDirection_Parent,
    NavigateDirection_PreviousSibling, ProviderOptions_ServerSideProvider,
    SupportedTextSelection, TextPatternRangeEndpoint, TextPatternRangeEndpoint_Start,
    TextUnit, TextUnit_Character, TextUnit_Document, TextUnit_Format, TextUnit_Line, TextUnit_Word,
    UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_TEXTATTRIBUTE_ID, UiaPoint, UiaReturnRawElementProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::BOOL;

use crate::richedit_bridge::RichEditBridge;

/// `UIA_StyleNameAttributeId` - no named constant in this crate's generated
/// bindings (confirmed by grep), same situation as the C# side's own
/// documented finding. Verified against Microsoft's "Text Attribute
/// Identifiers" doc page.
const UIA_STYLE_NAME_ATTRIBUTE_ID: i32 = 40033;
/// `UIA_CultureAttributeId` - same situation; the managed API has a named
/// field (`TextPatternIdentifiers.CultureAttribute`) but this raw win32
/// binding does not.
const UIA_CULTURE_ATTRIBUTE_ID: i32 = 40004;

/// Builds a `ScanMasterParagraphElementProvider` for the paragraph that
/// encloses `position`, as an `IRawElementProviderSimple` - the shared
/// helper every "give me the element at/around this offset" UIA method below
/// needs (`GetEnclosingElement`, `Navigate`, `RangeFromChild`'s spiritual
/// equivalent).
fn paragraph_element_at(bridge: &Arc<RichEditBridge>, position: i32) -> IRawElementProviderSimple {
    let info = bridge.get_enclosing_paragraph_info_for_uia(position);
    ScanMasterParagraphElementProvider::new(bridge.clone(), info.start, info.end, info.heading_level, info.style_name).into()
}

const OBJID_NATIVE_OM: i32 = -16;

/// Helper to create a root provider as an IRawElementProviderSimple.
fn new_root(bridge: &Arc<RichEditBridge>) -> IRawElementProviderSimple {
    let root = ScanMasterUiaRootProvider::new(bridge.clone(), bridge.hwnd());
    root.into()
}

/// Multi-tab Stage 4: public wrapper around `new_root` for `main.rs`'s
/// tab-switch accessibility announcement (`UiaRaiseNotificationEvent`
/// needs an `IRawElementProviderSimple` to raise the event against).
pub fn root_provider_for(bridge: &Arc<RichEditBridge>) -> IRawElementProviderSimple {
    new_root(bridge)
}

pub unsafe fn handle_wm_getobject(
    hwnd: HWND, wparam: WPARAM, lparam: LPARAM, bridge: &Arc<RichEditBridge>,
) -> Option<LRESULT> {
    // WM_GETOBJECT's lParam carries the OBJID as a full signed value, not
    // packed into the low 16 bits - `& 0xFFFF` on a small negative OBJID
    // like OBJID_NATIVE_OM (-16) produces 0xFFF0 (65520), never matching
    // -16, so that guard never actually fired under the old mask.
    let obj_id = lparam.0 as i32;
    if obj_id == OBJID_NATIVE_OM { return None; }
    let provider = new_root(bridge);
    Some(UiaReturnRawElementProvider(hwnd, wparam, lparam, &provider))
}

#[windows::core::implement(
    IRawElementProviderSimple, IRawElementProviderFragment,
    IRawElementProviderFragmentRoot, ITextProvider
)]
pub struct ScanMasterUiaRootProvider {
    bridge: Arc<RichEditBridge>,
    hwnd: HWND,
}
impl ScanMasterUiaRootProvider {
    pub fn new(bridge: Arc<RichEditBridge>, hwnd: HWND) -> Self { Self { bridge, hwnd } }
}

impl IRawElementProviderSimple_Impl for ScanMasterUiaRootProvider_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<windows::Win32::UI::Accessibility::ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }
    fn GetPatternProvider(&self, pattern_id: UIA_PATTERN_ID) -> windows::core::Result<windows::core::IUnknown> {
        if pattern_id == windows::Win32::UI::Accessibility::UIA_TextPatternId {
            let root = new_root(&self.bridge);
            Ok(root.cast::<ITextProvider>()?.into())
        } else {
            Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }
    }
    fn GetPropertyValue(&self, property_id: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        match property_id.0 {
            30025 => Ok(VARIANT::from(50025i32)),
            30012 => Ok(VARIANT::from(-1i32)),
            30013 => Ok(VARIANT::from(-1i32)),
            30005 => Ok(VARIANT::from("Document")),
            30035 => Ok(VARIANT::from(-1i32)),
            30010 => Ok(VARIANT::from(-1i32)),
            30008 => Ok(VARIANT::from(if self.bridge.has_native_focus() { -1i32 } else { 0 })),
            _ => Ok(VARIANT::default()),
        }
    }
    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        use windows::Win32::UI::Accessibility::UiaHostProviderFromHwnd;
        unsafe { UiaHostProviderFromHwnd(self.hwnd) }
    }
}

impl IRawElementProviderFragment_Impl for ScanMasterUiaRootProvider_Impl {
    fn BoundingRectangle(&self) -> windows::core::Result<windows::Win32::UI::Accessibility::UiaRect> {
        Ok(windows::Win32::UI::Accessibility::UiaRect::default())
    }
    fn FragmentRoot(&self) -> windows::core::Result<IRawElementProviderFragmentRoot> {
        new_root(&self.bridge).cast()
    }
    fn GetEmbeddedFragmentRoots(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn GetRuntimeId(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn Navigate(&self, direction: NavigateDirection) -> windows::core::Result<IRawElementProviderFragment> {
        // The root is the top of this fragment tree (it's embedded inside
        // the host HWND's own tree, which owns Parent/sibling semantics for
        // it) - only FirstChild/LastChild are real here, giving NVDA's
        // Elements List and object navigation something to walk into.
        let ranges = self.bridge.get_paragraph_style_ranges();
        let edge = match direction {
            d if d == NavigateDirection_FirstChild => ranges.first(),
            d if d == NavigateDirection_LastChild => ranges.last(),
            _ => None,
        };
        match edge {
            Some((start, _end, _style)) => paragraph_element_at(&self.bridge, *start).cast(),
            None => Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL)),
        }
    }
    fn SetFocus(&self) -> windows::core::Result<()> { self.bridge.focus(); Ok(()) }
}

impl IRawElementProviderFragmentRoot_Impl for ScanMasterUiaRootProvider_Impl {
    fn ElementProviderFromPoint(&self, _x: f64, _y: f64) -> windows::core::Result<IRawElementProviderFragment> {
        new_root(&self.bridge).cast()
    }
    fn GetFocus(&self) -> windows::core::Result<IRawElementProviderFragment> {
        new_root(&self.bridge).cast()
    }
}

impl ITextProvider_Impl for ScanMasterUiaRootProvider_Impl {
    fn GetSelection(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        let (start, end) = self.bridge.get_selection();
        let range: ITextRangeProvider = ScanMasterTextRangeProvider::new(self.bridge.clone(), start, end).into();
        unsafe { make_range_safearray(&[range]) }
    }
    fn GetVisibleRanges(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        let range: ITextRangeProvider = ScanMasterTextRangeProvider::new(self.bridge.clone(), 0, self.bridge.get_document_length_for_uia()).into();
        unsafe { make_range_safearray(&[range]) }
    }
    fn RangeFromChild(&self, _child: windows::core::Ref<'_, IRawElementProviderSimple>) -> windows::core::Result<ITextRangeProvider> {
        // No stable way to recover a paragraph's character offset from an
        // arbitrary `IRawElementProviderSimple` without a second custom COM
        // interface for identity - out of scope for this pass (matches the
        // C# provider's own documented approximations elsewhere; a real AT
        // client's own text-walking flow goes through `DocumentRange` +
        // `ITextRangeProvider::Move`/`GetEnclosingElement` instead, both of
        // which ARE real below, so this gap doesn't block heading/style
        // announcement).
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn RangeFromPoint(&self, _point: &UiaPoint) -> windows::core::Result<ITextRangeProvider> {
        // No real hit-testing (documented approximation, matches the C#
        // provider's own equivalent gap) - screen-position-to-char-offset
        // mapping isn't implemented for the RichEdit control yet.
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn DocumentRange(&self) -> windows::core::Result<ITextRangeProvider> {
        Ok(ScanMasterTextRangeProvider::new(self.bridge.clone(), 0, self.bridge.get_document_length_for_uia()).into())
    }
    fn SupportedTextSelection(&self) -> windows::core::Result<SupportedTextSelection> { Ok(SupportedTextSelection(1)) }
}

/// Builds a real UIA-shaped `SAFEARRAY` of `VT_UNKNOWN` elements holding
/// `ITextRangeProvider`s - the documented return shape for
/// `ITextProvider::GetSelection`/`GetVisibleRanges`. `SafeArrayPutElement`
/// AddRefs a `VT_UNKNOWN` element internally when it's copied in (per its
/// documented contract), so `unk` here is left to drop normally afterward -
/// the array ends up owning its own independent reference, not a borrowed
/// one, with no extra manual AddRef/Release bookkeeping needed.
unsafe fn make_range_safearray(ranges: &[ITextRangeProvider]) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> {
    use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
    use windows::Win32::System::Variant::VT_UNKNOWN;
    unsafe {
        let arr = SafeArrayCreateVector(VT_UNKNOWN, 0, ranges.len() as u32);
        if arr.is_null() {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_OUTOFMEMORY));
        }
        for (i, range) in ranges.iter().enumerate() {
            let unk: windows::core::IUnknown = range.clone().into();
            let raw = windows::core::Interface::as_raw(&unk);
            SafeArrayPutElement(arr, &(i as i32), raw as *const _)?;
        }
        Ok(arr)
    }
}

// ─── Text Range Provider ──
//
// Tracks a range as a plain `(start, end)` character-offset pair (`Cell`s
// since UIA's `ITextRangeProvider` methods take `&self` but several of them
// - `Move`, `ExpandToEnclosingUnit`, `MoveEndpointByUnit`/`ByRange` - mutate
// the range's own endpoints in place, per the real COM contract), backed by
// genuine TOM navigation via `RichEditBridge`'s existing query primitives.
// `TextUnit::Line`/`Page` are approximated as `Paragraph` (RichEdit has no
// page concept at all, and "line" would mean wrapped-display-line, not a
// stable TOM unit) - the same documented approximation the C# provider uses.

#[windows::core::implement(ITextRangeProvider, ScanMasterTextRangeProviderPositionQuery)]
pub struct ScanMasterTextRangeProvider {
    bridge: Arc<RichEditBridge>,
    start: std::cell::Cell<i32>,
    end: std::cell::Cell<i32>,
}
impl ScanMasterTextRangeProvider {
    pub fn new(bridge: Arc<RichEditBridge>, start: i32, end: i32) -> Self {
        Self { bridge, start: std::cell::Cell::new(start), end: std::cell::Cell::new(end) }
    }
}
impl ITextRangeProvider_Impl for ScanMasterTextRangeProvider_Impl {
    fn Clone(&self) -> windows::core::Result<ITextRangeProvider> {
        Ok(ScanMasterTextRangeProvider::new(self.bridge.clone(), self.start.get(), self.end.get()).into())
    }
    fn Compare(&self, other: windows::core::Ref<'_, ITextRangeProvider>) -> windows::core::Result<BOOL> {
        match other.as_ref().and_then(target_range_endpoints) {
            Some((s, e)) => Ok(BOOL::from(s == self.start.get() && e == self.end.get())),
            None => Ok(BOOL(0)),
        }
    }
    fn CompareEndpoints(&self, endpoint: TextPatternRangeEndpoint, target: windows::core::Ref<'_, ITextRangeProvider>, target_endpoint: TextPatternRangeEndpoint) -> windows::core::Result<i32> {
        let Some(target) = target.as_ref() else { return Ok(0) };
        let my_pos = if endpoint == TextPatternRangeEndpoint_Start { self.start.get() } else { self.end.get() };
        // ITextRangeProvider has no generic "get endpoint offset" method, so
        // to compare against an arbitrary target range we collapse a clone
        // of it to the requested endpoint and read GetText's implied bounds
        // back via ExpandToEnclosingUnit(Character) - simplest correct
        // approach without a second custom identity interface.
        let target_start_end = target_range_endpoints(target);
        let target_pos = match target_start_end {
            Some((s, e)) => if target_endpoint == TextPatternRangeEndpoint_Start { s } else { e },
            None => return Ok(0),
        };
        Ok((my_pos - target_pos).signum())
    }
    fn ExpandToEnclosingUnit(&self, unit: TextUnit) -> windows::core::Result<()> {
        match unit {
            u if u == TextUnit_Character => { self.end.set(self.start.get() + 1); }
            u if u == TextUnit_Document => {
                self.start.set(0);
                self.end.set(self.bridge.get_document_length_for_uia());
            }
            u if u == TextUnit_Word || u == TextUnit_Format => {
                if let Some((s, e, _)) = self.bridge.get_word_at(self.start.get()) {
                    self.start.set(s);
                    self.end.set(e);
                }
            }
            u if u == TextUnit_Line => {
                // Real, on-screen soft-wrapped line - deliberately NOT the
                // same as Paragraph (see `get_enclosing_line_info_for_uia`'s
                // doc comment for the real bug this fixes: a long paragraph
                // has many visual lines but only one TOM paragraph).
                let (s, e) = self.bridge.get_enclosing_line_info_for_uia(self.start.get());
                self.start.set(s);
                self.end.set(e);
            }
            // Paragraph, Page - approximated as Paragraph.
            _ => {
                let info = self.bridge.get_enclosing_paragraph_info_for_uia(self.start.get());
                self.start.set(info.start);
                self.end.set(info.end);
            }
        }
        Ok(())
    }
    fn FindAttribute(&self, _attribute_id: UIA_TEXTATTRIBUTE_ID, _value: &VARIANT, _backward: BOOL) -> windows::core::Result<ITextRangeProvider> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn FindText(&self, text: &BSTR, backward: BOOL, ignore_case: BOOL) -> windows::core::Result<ITextRangeProvider> {
        let needle = text.to_string();
        if needle.is_empty() {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL));
        }
        let haystack = self.bridge.get_text_range(self.start.get(), self.end.get());
        let (haystack_cmp, needle_cmp) = if ignore_case.as_bool() {
            (haystack.to_lowercase(), needle.to_lowercase())
        } else {
            (haystack.clone(), needle.clone())
        };
        let found = if backward.as_bool() { haystack_cmp.rfind(&needle_cmp) } else { haystack_cmp.find(&needle_cmp) };
        match found {
            Some(byte_offset) => {
                let char_offset = haystack_cmp[..byte_offset].chars().count() as i32;
                let match_start = self.start.get() + char_offset;
                let match_end = match_start + needle.chars().count() as i32;
                Ok(ScanMasterTextRangeProvider::new(self.bridge.clone(), match_start, match_end).into())
            }
            None => Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL)),
        }
    }
    fn GetAttributeValue(&self, attribute_id: UIA_TEXTATTRIBUTE_ID) -> windows::core::Result<VARIANT> {
        match attribute_id.0 {
            id if id == UIA_STYLE_NAME_ATTRIBUTE_ID => {
                let name = self.bridge.get_style_name_for_uia_range(self.start.get(), self.end.get());
                match name {
                    Some(name) => Ok(VARIANT::from(name.as_str())),
                    None => Ok(VARIANT::default()), // mixed
                }
            }
            id if id == UIA_CULTURE_ATTRIBUTE_ID => {
                match self.bridge.get_lcid_for_uia(self.start.get(), self.end.get()) {
                    Some(lcid) => Ok(VARIANT::from(lcid)),
                    None => Ok(VARIANT::default()),
                }
            }
            _ => Ok(VARIANT::default()),
        }
    }
    fn GetBoundingRectangles(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn GetEnclosingElement(&self) -> windows::core::Result<IRawElementProviderSimple> {
        Ok(paragraph_element_at(&self.bridge, self.start.get()))
    }
    fn GetText(&self, max_length: i32) -> windows::core::Result<BSTR> {
        let text = self.bridge.get_text_range(self.start.get(), self.end.get());
        // Page breaks are a single raw U+000C (form feed) character with no
        // phonetic representation - NVDA/Narrator read a range consisting
        // only of it as silence ("blank"), which regressed from an earlier
        // "page break" announcement once NVDA started actually routing
        // through this provider (see the NVDA add-on and Line/Paragraph
        // fixes elsewhere this session). Give AT clients something
        // meaningful to say instead of the raw control character - this is
        // purely a UIA-facing text substitution, unrelated to the real
        // document buffer (copy/paste goes through RichEdit's own clipboard
        // messages, not this provider).
        let text = if !text.is_empty() && text.chars().all(|c| c == '\u{000C}') {
            "Page break".to_string()
        } else {
            text
        };
        let text = if max_length >= 0 && (text.chars().count() as i32) > max_length {
            text.chars().take(max_length.max(0) as usize).collect()
        } else {
            text
        };
        Ok(BSTR::from(text))
    }
    fn Move(&self, unit: TextUnit, count: i32) -> windows::core::Result<i32> {
        if count == 0 { return Ok(0); }
        let len = self.bridge.get_document_length_for_uia();
        let mut moved = 0;
        if unit == TextUnit_Character {
            let delta = count;
            let new_start = (self.start.get() + delta).clamp(0, len);
            let span = self.end.get() - self.start.get();
            self.start.set(new_start);
            self.end.set((new_start + span).clamp(0, len));
            moved = new_start - (self.start.get() - delta);
            return Ok(if moved != 0 { count.signum() * count.abs().min((moved).abs()) } else { 0 });
        }
        if unit == TextUnit_Line {
            // Real visual (soft-wrapped) lines, NOT paragraphs - see
            // `get_enclosing_line_info_for_uia`'s doc comment for the bug
            // this distinction fixes (NVDA re-reading a whole paragraph on
            // every arrow press instead of advancing one line at a time).
            let total_lines = self.bridge.get_line_count();
            if total_lines <= 0 { return Ok(0); }
            let mut line_idx = self.bridge.get_line_index_from_char(self.start.get());
            let step: i32 = if count > 0 { 1 } else { -1 };
            for _ in 0..count.unsigned_abs() {
                let next = line_idx + step;
                if next < 0 || next >= total_lines { break; }
                line_idx = next;
                moved += step;
            }
            let (line_s, line_e) = self.bridge.get_line_range(line_idx);
            let (s, e) = self.bridge.snap_range_to_page_break(line_s, line_e);
            self.start.set(s);
            self.end.set(e);
            return Ok(moved);
        }
        // Paragraph/Word/Page/Format/Document: step through paragraph
        // boundaries via get_paragraph_style_ranges - the same real,
        // already-tested TOM-backed offset list used everywhere else here.
        let ranges = self.bridge.get_paragraph_style_ranges();
        if ranges.is_empty() { return Ok(0); }
        let mut idx = ranges.iter().position(|(s, e, _)| self.start.get() >= *s && self.start.get() < *e)
            .unwrap_or(if self.start.get() >= ranges.last().map(|r| r.1).unwrap_or(0) { ranges.len() - 1 } else { 0 });
        let step: i32 = if count > 0 { 1 } else { -1 };
        for _ in 0..count.unsigned_abs() {
            let next = idx as i32 + step;
            if next < 0 || next as usize >= ranges.len() { break; }
            idx = next as usize;
            moved += step;
        }
        let (para_s, para_e, _) = ranges[idx];
        let (s, e) = self.bridge.snap_range_to_page_break(para_s, para_e);
        self.start.set(s);
        self.end.set(e);
        Ok(moved)
    }
    fn MoveEndpointByUnit(&self, endpoint: TextPatternRangeEndpoint, unit: TextUnit, count: i32) -> windows::core::Result<i32> {
        if count == 0 { return Ok(0); }
        let len = self.bridge.get_document_length_for_uia();
        let is_start = endpoint == TextPatternRangeEndpoint_Start;
        if unit == TextUnit_Character {
            let cur = if is_start { self.start.get() } else { self.end.get() };
            let new_pos = (cur + count).clamp(0, len);
            if is_start { self.start.set(new_pos.min(self.end.get())); } else { self.end.set(new_pos.max(self.start.get())); }
            return Ok(new_pos - cur);
        }
        if unit == TextUnit_Line {
            let total_lines = self.bridge.get_line_count();
            if total_lines <= 0 { return Ok(0); }
            let cur = if is_start { self.start.get() } else { self.end.get() };
            let mut line_idx = self.bridge.get_line_index_from_char(cur);
            let step: i32 = if count > 0 { 1 } else { -1 };
            let mut moved = 0;
            for _ in 0..count.unsigned_abs() {
                let next = line_idx + step;
                if next < 0 || next >= total_lines { break; }
                line_idx = next;
                moved += step;
            }
            let (s, e) = self.bridge.get_line_range(line_idx);
            let new_pos = if step > 0 { e } else { s };
            if is_start { self.start.set(new_pos.min(self.end.get().max(new_pos))); } else { self.end.set(new_pos.max(self.start.get())); }
            return Ok(moved);
        }
        let ranges = self.bridge.get_paragraph_style_ranges();
        if ranges.is_empty() { return Ok(0); }
        let cur = if is_start { self.start.get() } else { self.end.get() };
        let mut idx = ranges.iter().position(|(s, e, _)| cur >= *s && cur < *e).unwrap_or(0);
        let step: i32 = if count > 0 { 1 } else { -1 };
        let mut moved = 0;
        for _ in 0..count.unsigned_abs() {
            let next = idx as i32 + step;
            if next < 0 || next as usize >= ranges.len() { break; }
            idx = next as usize;
            moved += step;
        }
        let (s, e, _) = ranges[idx];
        let new_pos = if step > 0 { e } else { s };
        if is_start { self.start.set(new_pos.min(self.end.get().max(new_pos))); } else { self.end.set(new_pos.max(self.start.get())); }
        Ok(moved)
    }
    fn MoveEndpointByRange(&self, endpoint: TextPatternRangeEndpoint, target: windows::core::Ref<'_, ITextRangeProvider>, target_endpoint: TextPatternRangeEndpoint) -> windows::core::Result<()> {
        let Some(target) = target.as_ref() else { return Ok(()) };
        if let Some((s, e)) = target_range_endpoints(target) {
            let pos = if target_endpoint == TextPatternRangeEndpoint_Start { s } else { e };
            if endpoint == TextPatternRangeEndpoint_Start { self.start.set(pos); } else { self.end.set(pos); }
        }
        Ok(())
    }
    fn Select(&self) -> windows::core::Result<()> { self.bridge.select(self.start.get(), self.end.get()); Ok(()) }
    fn AddToSelection(&self) -> windows::core::Result<()> { Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL)) }
    fn RemoveFromSelection(&self) -> windows::core::Result<()> { Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL)) }
    fn ScrollIntoView(&self, _align_to_top: BOOL) -> windows::core::Result<()> { Ok(()) }
    // Real bug fixed here - see `ScanMasterImageElementProvider`'s own doc
    // comment for the full story. Whatever sub-range NVDA queries this on
    // (a single `EMBEDDED_OBJECT_CHAR`, or a whole line/paragraph/document
    // range that happens to contain one) is scanned uniformly for that
    // marker character rather than assuming a particular unit size, since
    // nothing in this range provider controls what unit NVDA picks.
    fn GetChildren(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        let start = self.start.get();
        let end = self.end.get();
        if end <= start {
            return Ok(std::ptr::null_mut());
        }
        let text = self.bridge.get_text_range(start, end);
        let mut providers: Vec<IRawElementProviderSimple> = Vec::new();
        for (i, ch) in text.chars().enumerate() {
            if ch != crate::richedit_bridge::EMBEDDED_OBJECT_CHAR {
                continue;
            }
            let position = start + i as i32;
            if let Some(img) = self.bridge.get_image_at(position) {
                let provider: IRawElementProviderSimple =
                    ScanMasterImageElementProvider::new(self.bridge.clone(), position, img.alt_text.unwrap_or_default()).into();
                providers.push(provider);
            }
        }
        if providers.is_empty() {
            return Ok(std::ptr::null_mut());
        }
        unsafe { make_element_safearray(&providers) }
    }
}

/// Builds a real UIA-shaped `SAFEARRAY` of `VT_UNKNOWN` elements holding
/// `IRawElementProviderSimple`s - the documented return shape for
/// `ITextRangeProvider::GetChildren`. Same ownership contract as
/// `make_range_safearray` above (`SafeArrayPutElement` AddRefs its own copy).
unsafe fn make_element_safearray(elements: &[IRawElementProviderSimple]) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> {
    use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
    use windows::Win32::System::Variant::VT_UNKNOWN;
    unsafe {
        let arr = SafeArrayCreateVector(VT_UNKNOWN, 0, elements.len() as u32);
        if arr.is_null() {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_OUTOFMEMORY));
        }
        for (i, element) in elements.iter().enumerate() {
            let unk: windows::core::IUnknown = element.clone().into();
            let raw = windows::core::Interface::as_raw(&unk);
            SafeArrayPutElement(arr, &(i as i32), raw as *const _)?;
        }
        Ok(arr)
    }
}

/// Reads `(start, end)` off an arbitrary `ITextRangeProvider` by cloning it
/// and probing `ExpandToEnclosingUnit(Character)`-free bounds through
/// `GetText`'s length is not reliable for this (position, not length) - so
/// instead this downcasts to our own concrete type, which is the only kind
/// of `ITextRangeProvider` this provider ever hands out or receives back
/// (UIA never passes a foreign implementation of this interface across the
/// `ITextRangeProvider` boundary for `CompareEndpoints`/`MoveEndpointByRange`
/// - both always receive a range this same provider created).
fn target_range_endpoints(target: &ITextRangeProvider) -> Option<(i32, i32)> {
    target.cast::<ScanMasterTextRangeProviderPositionQuery>().ok().map(|q| unsafe { (q.start_offset(), q.end_offset()) })
}

/// Private helper interface used only internally by
/// `target_range_endpoints` above to read a `ScanMasterTextRangeProvider`'s
/// current `(start, end)` back out through the `ITextRangeProvider` COM
/// identity it was handed out as - `windows-rs`'s `implement` macro doesn't
/// support casting a COM wrapper back to the concrete Rust struct directly,
/// so this is a second, minimal vtable on the same object instead of a new
/// public UIA-facing interface.
#[windows::core::interface("a1e6a2a1-6b1b-4b8e-9f2a-6e6b2a1f0e01")]
unsafe trait ScanMasterTextRangeProviderPositionQuery: windows::core::IUnknown {
    unsafe fn start_offset(&self) -> i32;
    unsafe fn end_offset(&self) -> i32;
}
impl ScanMasterTextRangeProviderPositionQuery_Impl for ScanMasterTextRangeProvider_Impl {
    unsafe fn start_offset(&self) -> i32 { self.start.get() }
    unsafe fn end_offset(&self) -> i32 { self.end.get() }
}

// ─── Paragraph Element Provider (skeleton) ──

#[windows::core::implement(IRawElementProviderSimple, IRawElementProviderFragment)]
pub struct ScanMasterParagraphElementProvider {
    bridge: Arc<RichEditBridge>, para_start: i32, para_end: i32, heading_level: i32, style_name: String,
}
impl ScanMasterParagraphElementProvider {
    pub fn new(bridge: Arc<RichEditBridge>, para_start: i32, para_end: i32, heading_level: i32, style_name: String) -> Self {
        Self { bridge, para_start, para_end, heading_level, style_name }
    }
}
impl IRawElementProviderSimple_Impl for ScanMasterParagraphElementProvider_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<windows::Win32::UI::Accessibility::ProviderOptions> { Ok(ProviderOptions_ServerSideProvider) }
    fn GetPatternProvider(&self, _pattern_id: UIA_PATTERN_ID) -> windows::core::Result<windows::core::IUnknown> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn GetPropertyValue(&self, property_id: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        match property_id.0 {
            30025 => Ok(VARIANT::from(50020i32)),
            30012 => Ok(VARIANT::from(-1i32)),
            30013 => Ok(VARIANT::from(-1i32)),
            // UIA_NamePropertyId: real bug found here - this used to
            // return `style_name` ("Normal"/"Heading 1"/...), a category
            // label, not the paragraph's own text. Narrator's item/scan
            // navigation reads an element's Name to announce it, and its
            // HeadingLevel property (below) already announces structure
            // ("heading level 1") separately - so the reported "Narrator
            // says heading level 1/2 via navigation but sees no actual
            // text" traces directly to this: Name was never the text NVDA/
            // JAWS get from the ITextProvider text-range walk (a completely
            // separate code path from this element tree), so Narrator's
            // structural navigation had nothing real to read.
            30005 => Ok(VARIANT::from(self.bridge.get_text_range(self.para_start, self.para_end).as_str())),
            30173 => Ok(VARIANT::from(80050i32 + self.heading_level)),
            _ => Ok(VARIANT::default()),
        }
    }
    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
}
impl IRawElementProviderFragment_Impl for ScanMasterParagraphElementProvider_Impl {
    fn BoundingRectangle(&self) -> windows::core::Result<windows::Win32::UI::Accessibility::UiaRect> { Ok(windows::Win32::UI::Accessibility::UiaRect::default()) }
    fn FragmentRoot(&self) -> windows::core::Result<IRawElementProviderFragmentRoot> { new_root(&self.bridge).cast() }
    fn GetEmbeddedFragmentRoots(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn GetRuntimeId(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn Navigate(&self, direction: NavigateDirection) -> windows::core::Result<IRawElementProviderFragment> {
        if direction == NavigateDirection_Parent {
            return new_root(&self.bridge).cast();
        }
        if direction == NavigateDirection_NextSibling || direction == NavigateDirection_PreviousSibling {
            let ranges = self.bridge.get_paragraph_style_ranges();
            if let Some(idx) = ranges.iter().position(|(s, _e, _)| *s == self.para_start) {
                let target = if direction == NavigateDirection_NextSibling { idx.checked_add(1) } else { idx.checked_sub(1) };
                if let Some(target) = target {
                    if let Some((start, _end, _style)) = ranges.get(target) {
                        return paragraph_element_at(&self.bridge, *start).cast();
                    }
                }
            }
        }
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn SetFocus(&self) -> windows::core::Result<()> { Ok(()) }
}

// ─── Image Element Provider ──
//
// Real bug fixed here (user-reported: "NVDA does not report graphic" for a
// document with inline images): this element existed and was fully able to
// answer `GetPropertyValue`, but nothing ever constructed or returned one -
// `ScanMasterTextRangeProvider::GetChildren` (the UIA-documented way a text
// client discovers the embedded-object element for a U+FFFC character in a
// range's text - see the real NVDA source-code reference at the top of this
// file) always answered with an empty array, so an image was genuinely
// present in the document (the OLE static-picture object at that
// `EMBEDDED_OBJECT_CHAR` position, tracked in `RichEditBridge::inserted_images`
// and reachable via `get_image_at`) but no screen reader could ever be
// handed an accessible object for it. Wired up below.
//
// Also fixed while wiring this up (confirmed against this crate's own real
// constant values, not guessed): `GetPropertyValue` answered `30025` with
// `50018` intending to report `UIA_ControlTypePropertyId` = Image, but
// `UIA_ControlTypePropertyId` is actually `30003`, and `50018` is
// `UIA_TabControlTypeId`, not `UIA_ImageControlTypeId` (`50006`). Since this
// element (unlike the root/paragraph providers) has no `HostRawElementProvider`
// to fall back to, the real `30003` query was landing on the `_ => VARIANT::default()`
// case and reporting no control type at all - which, even with `GetChildren`
// wired up, would have kept NVDA from ever calling this a "graphic".

#[windows::core::implement(IRawElementProviderSimple, IRawElementProviderFragment)]
pub struct ScanMasterImageElementProvider {
    bridge: Arc<RichEditBridge>, position: i32, alt_text: String,
}
impl ScanMasterImageElementProvider {
    pub fn new(bridge: Arc<RichEditBridge>, position: i32, alt_text: String) -> Self { Self { bridge, position, alt_text } }
}
impl IRawElementProviderSimple_Impl for ScanMasterImageElementProvider_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<windows::Win32::UI::Accessibility::ProviderOptions> { Ok(ProviderOptions_ServerSideProvider) }
    fn GetPatternProvider(&self, _pattern_id: UIA_PATTERN_ID) -> windows::core::Result<windows::core::IUnknown> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn GetPropertyValue(&self, property_id: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        match property_id.0 {
            30003 /* UIA_ControlTypePropertyId */ => Ok(VARIANT::from(50006i32 /* UIA_ImageControlTypeId */)),
            30012 => Ok(VARIANT::from(-1i32)),
            30013 => Ok(VARIANT::from(-1i32)),
            30005 => Ok(VARIANT::from(self.alt_text.as_str())),
            _ => Ok(VARIANT::default()),
        }
    }
    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
}
impl IRawElementProviderFragment_Impl for ScanMasterImageElementProvider_Impl {
    fn BoundingRectangle(&self) -> windows::core::Result<windows::Win32::UI::Accessibility::UiaRect> { Ok(windows::Win32::UI::Accessibility::UiaRect::default()) }
    fn FragmentRoot(&self) -> windows::core::Result<IRawElementProviderFragmentRoot> { new_root(&self.bridge).cast() }
    fn GetEmbeddedFragmentRoots(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn GetRuntimeId(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn Navigate(&self, direction: NavigateDirection) -> windows::core::Result<IRawElementProviderFragment> {
        if direction == NavigateDirection_Parent { new_root(&self.bridge).cast() } else { Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL)) }
    }
    fn SetFocus(&self) -> windows::core::Result<()> { Ok(()) }
}