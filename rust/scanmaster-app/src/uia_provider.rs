//! Custom server-side UIA provider for the RichEdit editor (skeleton).
//! Full NVDA-validated attribute exposure to follow.
//! C# reference: ScanMaster.App/Editor/RichEdit/Uia/, NVDA-validated v2.19.1.

use std::sync::Arc;

use windows::core::{BSTR, Interface};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Accessibility::{
    IRawElementProviderFragment, IRawElementProviderFragmentRoot, IRawElementProviderSimple,
    ITextProvider, ITextRangeProvider, IRawElementProviderSimple_Impl,
    IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot_Impl,
    ITextProvider_Impl, ITextRangeProvider_Impl, NavigateDirection, NavigateDirection_Parent,
    ProviderOptions_ServerSideProvider, SupportedTextSelection, TextPatternRangeEndpoint,
    TextUnit, UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_TEXTATTRIBUTE_ID, UiaPoint,
    UiaReturnRawElementProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::BOOL;

use crate::richedit_bridge::RichEditBridge;

const OBJID_NATIVE_OM: i32 = -16;

/// Helper to create a root provider as an IRawElementProviderSimple.
fn new_root(bridge: &Arc<RichEditBridge>) -> IRawElementProviderSimple {
    let root = ScanMasterUiaRootProvider::new(bridge.clone(), bridge.hwnd());
    root.into()
}

pub unsafe fn handle_wm_getobject(
    hwnd: HWND, wparam: WPARAM, lparam: LPARAM, bridge: &Arc<RichEditBridge>,
) -> Option<LRESULT> {
    let obj_id = (lparam.0 & 0xFFFF) as i32;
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
        let text_pattern = windows::Win32::UI::Accessibility::Text_Pattern_GUID;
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
    fn Navigate(&self, _direction: NavigateDirection) -> windows::core::Result<IRawElementProviderFragment> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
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
    fn GetSelection(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn GetVisibleRanges(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn RangeFromChild(&self, _child: windows::core::Ref<'_, IRawElementProviderSimple>) -> windows::core::Result<ITextRangeProvider> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn RangeFromPoint(&self, _point: &UiaPoint) -> windows::core::Result<ITextRangeProvider> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn DocumentRange(&self) -> windows::core::Result<ITextRangeProvider> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn SupportedTextSelection(&self) -> windows::core::Result<SupportedTextSelection> { Ok(SupportedTextSelection(1)) }
}

// ─── Text Range Provider (skeleton) ──

#[windows::core::implement(ITextRangeProvider)]
pub struct ScanMasterTextRangeProvider {
    bridge: Arc<RichEditBridge>, start: i32, end: i32,
}
impl ScanMasterTextRangeProvider {
    pub fn new(bridge: Arc<RichEditBridge>, start: i32, end: i32) -> Self { Self { bridge, start, end } }
}
impl ITextRangeProvider_Impl for ScanMasterTextRangeProvider_Impl {
    fn Clone(&self) -> windows::core::Result<ITextRangeProvider> {
        Ok(ScanMasterTextRangeProvider::new(self.bridge.clone(), self.start, self.end).into())
    }
    fn Compare(&self, _other: windows::core::Ref<'_, ITextRangeProvider>) -> windows::core::Result<BOOL> { Ok(BOOL(0)) }
    fn CompareEndpoints(&self, _endpoint: TextPatternRangeEndpoint, _target: windows::core::Ref<'_, ITextRangeProvider>, _target_endpoint: TextPatternRangeEndpoint) -> windows::core::Result<i32> { Ok(0) }
    fn ExpandToEnclosingUnit(&self, _unit: TextUnit) -> windows::core::Result<()> { Ok(()) }
    fn FindAttribute(&self, _attribute_id: UIA_TEXTATTRIBUTE_ID, _value: &VARIANT, _backward: BOOL) -> windows::core::Result<ITextRangeProvider> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn FindText(&self, _text: &BSTR, _backward: BOOL, _ignore_case: BOOL) -> windows::core::Result<ITextRangeProvider> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn GetAttributeValue(&self, _attribute_id: UIA_TEXTATTRIBUTE_ID) -> windows::core::Result<VARIANT> { Ok(VARIANT::default()) }
    fn GetBoundingRectangles(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn GetEnclosingElement(&self) -> windows::core::Result<IRawElementProviderSimple> {
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
    }
    fn GetText(&self, _max_length: i32) -> windows::core::Result<BSTR> { Ok(BSTR::new()) }
    fn Move(&self, _unit: TextUnit, _count: i32) -> windows::core::Result<i32> { Ok(0) }
    fn MoveEndpointByUnit(&self, _endpoint: TextPatternRangeEndpoint, _unit: TextUnit, _count: i32) -> windows::core::Result<i32> { Ok(0) }
    fn MoveEndpointByRange(&self, _endpoint: TextPatternRangeEndpoint, _target: windows::core::Ref<'_, ITextRangeProvider>, _target_endpoint: TextPatternRangeEndpoint) -> windows::core::Result<()> { Ok(()) }
    fn Select(&self) -> windows::core::Result<()> { self.bridge.select(self.start, self.end); Ok(()) }
    fn AddToSelection(&self) -> windows::core::Result<()> { Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL)) }
    fn RemoveFromSelection(&self) -> windows::core::Result<()> { Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL)) }
    fn ScrollIntoView(&self, _align_to_top: BOOL) -> windows::core::Result<()> { Ok(()) }
    fn GetChildren(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> { Ok(std::ptr::null_mut()) }
}

// ─── Paragraph Element Provider (skeleton) ──

#[windows::core::implement(IRawElementProviderSimple, IRawElementProviderFragment)]
pub struct ScanMasterParagraphElementProvider {
    bridge: Arc<RichEditBridge>, para_start: i32, heading_level: i32, style_name: String,
}
impl ScanMasterParagraphElementProvider {
    pub fn new(bridge: Arc<RichEditBridge>, para_start: i32, heading_level: i32, style_name: String) -> Self {
        Self { bridge, para_start, heading_level, style_name }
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
            30005 => Ok(VARIANT::from(self.style_name.as_str())),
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
        if direction == NavigateDirection_Parent { new_root(&self.bridge).cast() } else { Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL)) }
    }
    fn SetFocus(&self) -> windows::core::Result<()> { Ok(()) }
}

// ─── Image Element Provider (skeleton) ──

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
            30025 => Ok(VARIANT::from(50018i32)),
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