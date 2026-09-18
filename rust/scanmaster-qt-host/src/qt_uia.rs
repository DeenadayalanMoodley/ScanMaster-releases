//! Minimal UIA provider for the Qt QTextEdit HWND.
//!
//! Purpose: gate-2 spike - report `ControlType = Edit` on the Qt widget
//! so NVDA's "speak characters in edit controls" hook fires. No
//! TextPattern yet; the full port of `scanmaster-app::uia_provider`
//! comes after gate-2 is proven.

use std::cell::RefCell;
use std::io::Write;

use windows::core::Interface;
use windows::Win32::Foundation::{E_NOTIMPL, HWND, LPARAM, LRESULT, WPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderFragment, IRawElementProviderFragmentRoot,
    IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot_Impl,
    IRawElementProviderSimple, IRawElementProviderSimple_Impl, NavigateDirection,
    ProviderOptions, ProviderOptions_ServerSideProvider, UIA_ControlTypePropertyId,
    UIA_EditControlTypeId, UIA_IsContentElementPropertyId, UIA_IsControlElementPropertyId,
    UIA_IsEnabledPropertyId, UIA_IsKeyboardFocusablePropertyId, UIA_NamePropertyId,
    UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_Text_TextChangedEventId, UiaHostProviderFromHwnd,
    UiaRaiseAutomationEvent, UiaRect, UiaReturnRawElementProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, SetWindowLongPtrW, GWLP_WNDPROC, WM_GETOBJECT, WNDPROC,
};

/// UIA root object id (from UIAutomationCore.h).
const UIA_ROOT_OBJECT_ID: i32 = -25;

/// Unique id for our subclass on `hwnd`. Any non-zero value works.
const SUBCLASS_ID: usize = 0x53_4d_51_48; // 'SMQH'

thread_local! {
    /// Cached provider so QueryInterface identity is stable across
    /// WM_GETOBJECT calls. Kept on the UI thread; UIA marshals its
    /// identity to callers on background threads.
    static PROVIDER: RefCell<Option<IRawElementProviderSimple>> = const { RefCell::new(None) };
}

/// Ensure the thread-local provider cache is populated for `hwnd`.
/// Call once per widget from the UI thread before installing the
/// Qt native-event filter.
pub fn seed_provider(hwnd: HWND) {
    PROVIDER.with(|p| {
        if p.borrow().is_none() {
            let provider: IRawElementProviderSimple = EditProvider { hwnd }.into();
            *p.borrow_mut() = Some(provider);
        }
    });
}

/// Qt-native-event-filter callback (`smqh_wm_getobject_cb_t`).
/// Runs on the UI thread inside Qt's dispatcher. Returns 1 (consume)
/// with the UIA-provider LRESULT written to `*out_lresult`, or 0
/// (let Qt handle) for any WM_GETOBJECT variant we do not answer.
pub extern "system" fn qt_native_uia_filter(
    hwnd: *mut std::ffi::c_void,
    wparam: usize,
    lparam: isize,
    out_lresult: *mut isize,
    _user: *mut std::ffi::c_void,
) -> i32 {
    // Only the UIA root object query is our concern; everything else
    // (OBJID_CLIENT for MSAA, OBJID_NATIVE_OM, etc.) falls through.
    if (lparam as i32) != UIA_ROOT_OBJECT_ID {
        return 0;
    }
    let cached = PROVIDER.with(|p| p.borrow().clone());
    let Some(provider) = cached else { return 0 };
    unsafe {
        let lres = UiaReturnRawElementProvider(
            HWND(hwnd),
            WPARAM(wparam),
            LPARAM(lparam),
            &provider,
        );
        if !out_lresult.is_null() {
            *out_lresult = lres.0;
        }
    }
    1
}

/// Install our wndproc on `hwnd` (Qt's QTextEdit HWND).
///
/// # Safety
/// `hwnd` must be a valid window handle on the calling thread.
pub unsafe fn install(hwnd: HWND) {
    let provider: IRawElementProviderSimple = EditProvider { hwnd }.into();
    PROVIDER.with(|p| *p.borrow_mut() = Some(provider));
    // Layer on top of Qt's own wndproc chain via comctl32's
    // SetWindowSubclass, so Qt's message handling continues to run
    // for everything we don't intercept.
    let ok = SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);
    eprintln!("[qt_uia] SetWindowSubclass -> {}", ok.as_bool());
}

thread_local! {
    static ORIGINAL_WNDPROC: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// Alternate install: direct GWLP_WNDPROC swap, matching the pattern
/// used by RichEdit's UIA subclass in scanmaster-app. Kept as an
/// A/B toggle in case SetWindowSubclass fights Qt's own chain.
pub unsafe fn install_via_gwlp(hwnd: HWND) {
    let provider: IRawElementProviderSimple = EditProvider { hwnd }.into();
    PROVIDER.with(|p| *p.borrow_mut() = Some(provider));
    let previous = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, gwlp_subclass_proc as *const () as isize);
    eprintln!("[qt_uia] GWLP_WNDPROC replaced (previous=0x{:X})", previous);
    ORIGINAL_WNDPROC.with(|c| c.set(previous));
}

unsafe extern "system" fn gwlp_subclass_proc(
    hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM,
) -> LRESULT {
    if msg == WM_GETOBJECT && (lparam.0 as i32) == UIA_ROOT_OBJECT_ID {
        let cached = PROVIDER.with(|p| p.borrow().clone());
        if let Some(provider) = cached {
            return UiaReturnRawElementProvider(hwnd, wparam, lparam, &provider);
        }
    }
    let previous = ORIGINAL_WNDPROC.with(|c| c.get());
    if previous != 0 {
        let f: WNDPROC = std::mem::transmute(previous);
        return CallWindowProcW(f, hwnd, msg, wparam, lparam);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Raise UIA_Text_TextChangedEventId on the installed provider.
pub fn raise_text_changed() {
    PROVIDER.with(|p| {
        if let Some(provider) = p.borrow().as_ref() {
            unsafe {
                let _ = UiaRaiseAutomationEvent(provider, UIA_Text_TextChangedEventId);
            }
        }
    });
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM,
    _id_subclass: usize, _ref_data: usize,
) -> LRESULT {
    if msg == WM_GETOBJECT && (lparam.0 as i32) == UIA_ROOT_OBJECT_ID {
        let cached = PROVIDER.with(|p| p.borrow().clone());
        if let Some(provider) = cached {
            return UiaReturnRawElementProvider(hwnd, wparam, lparam, &provider);
        }
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

#[windows::core::implement(
    IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot
)]
pub struct EditProvider {
    hwnd: HWND,
}

// UIA queries land on a background thread; we only serve static edit
// facts and pass the HWND to the OS host provider.
unsafe impl Send for EditProvider {}
unsafe impl Sync for EditProvider {}

fn diag(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true).append(true)
        .open(std::env::temp_dir().join("smqh_provider.log"))
    {
        let _ = writeln!(f, "{msg}");
    }
}

impl IRawElementProviderSimple_Impl for EditProvider_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<ProviderOptions> {
        diag("ProviderOptions");
        Ok(ProviderOptions_ServerSideProvider)
    }
    fn GetPatternProvider(&self, pattern_id: UIA_PATTERN_ID) -> windows::core::Result<windows::core::IUnknown> {
        diag(&format!("GetPatternProvider id={}", pattern_id.0));
        // No TextPattern yet - NVDA edit-character hook only needs
        // ControlType=Edit at this stage.
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }
    fn GetPropertyValue(&self, property_id: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        let id = property_id.0;
        diag(&format!("GetPropertyValue id={}", id));
        if id == UIA_ControlTypePropertyId.0 {
            return Ok(VARIANT::from(UIA_EditControlTypeId.0));
        }
        if id == UIA_IsKeyboardFocusablePropertyId.0
            || id == UIA_IsEnabledPropertyId.0
            || id == UIA_IsControlElementPropertyId.0
            || id == UIA_IsContentElementPropertyId.0
        {
            return Ok(VARIANT::from(-1i32));
        }
        if id == UIA_NamePropertyId.0 {
            return Ok(VARIANT::from("Document"));
        }
        Ok(VARIANT::default())
    }
    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        diag("HostRawElementProvider");
        unsafe { UiaHostProviderFromHwnd(self.this.hwnd) }
    }
}

impl IRawElementProviderFragment_Impl for EditProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> windows::core::Result<IRawElementProviderFragment> {
        diag(&format!("Navigate dir={}", direction.0));
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }
    fn GetRuntimeId(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        diag("GetRuntimeId");
        // Real runtime id: UiaAppendRuntimeId (3) + our HWND.
        // Two-element SAFEARRAY of i32.
        use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
        use windows::Win32::System::Variant::VT_I4;
        unsafe {
            let arr = SafeArrayCreateVector(VT_I4, 0, 2);
            if arr.is_null() {
                return Ok(std::ptr::null_mut());
            }
            let ids: [i32; 2] = [3, self.this.hwnd.0 as i32]; // UiaAppendRuntimeId=3
            for (i, v) in ids.iter().enumerate() {
                let _ = SafeArrayPutElement(arr, &(i as i32), v as *const _ as *const _);
            }
            Ok(arr)
        }
    }
    fn BoundingRectangle(&self) -> windows::core::Result<UiaRect> {
        diag("BoundingRectangle");
        unsafe {
            let mut r = RECT::default();
            if GetWindowRect(self.this.hwnd, &mut r).is_ok() {
                return Ok(UiaRect {
                    left: r.left as f64,
                    top: r.top as f64,
                    width: (r.right - r.left) as f64,
                    height: (r.bottom - r.top) as f64,
                });
            }
        }
        Ok(UiaRect::default())
    }
    fn GetEmbeddedFragmentRoots(&self) -> windows::core::Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        diag("GetEmbeddedFragmentRoots");
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> windows::core::Result<()> {
        diag("SetFocus");
        Ok(())
    }
    fn FragmentRoot(&self) -> windows::core::Result<IRawElementProviderFragmentRoot> {
        diag("FragmentRoot");
        let simple = PROVIDER
            .with(|p| p.borrow().clone())
            .ok_or_else(|| windows::core::Error::from_hresult(E_NOTIMPL))?;
        simple.cast()
    }
}

impl IRawElementProviderFragmentRoot_Impl for EditProvider_Impl {
    fn ElementProviderFromPoint(
        &self, _x: f64, _y: f64,
    ) -> windows::core::Result<IRawElementProviderFragment> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }
    fn GetFocus(&self) -> windows::core::Result<IRawElementProviderFragment> {
        let simple = PROVIDER
            .with(|p| p.borrow().clone())
            .ok_or_else(|| windows::core::Error::from_hresult(E_NOTIMPL))?;
        simple.cast()
    }
}
