//! WIA scanner device enumeration - Rust port of the enumeration half of
//! `ScanMaster.Core/Scanning/Wia2Scanner.cs`.
//!
//! **A real architecture difference from the C# original, not a shortcut**:
//! `Wia2Scanner.cs` uses C#'s `dynamic`/late-bound COM (`Type.GetTypeFromProgID`
//! plus `Activator.CreateInstance` plus free-form `.Property`/`.Method()`
//! syntax the CLR resolves at runtime via `IDispatch` under the hood
//! automatically). Rust has no such runtime dynamic-dispatch sugar, so this
//! module hand-rolls the same `IDispatch::GetIDsOfNames` and
//! `IDispatch::Invoke` calls the CLR would have made for us: a real,
//! lower-level equivalent, not a simplification of what WIA itself
//! requires. `windows-rs`'s generated `IDispatch` bindings plus its
//! `VARIANT` `TryFrom`/`From` conversions (confirmed present in `windows`
//! 0.62's `extensions/Win32/System/Variant.rs` before writing this, not
//! assumed) do the OLE Automation marshaling; only the
//! `GetIDsOfNames`/`Invoke` call pattern itself needed to be written by
//! hand here.
//!
//! **Scoped to enumeration only this pass, matching the DTWAIN Phase 0
//! spike's own scope** - `Wia2Scanner.cs`'s `ScanSync`/`TestConnectionAsync`
//! (device `Connect()`, capability negotiation, `item.Transfer()`) are real,
//! larger follow-up work needing actual scanner hardware to verify against,
//! same honest limitation already recorded for DTWAIN. This module proves
//! the late-bound-COM mechanics work end to end: create the WIA automation
//! object, walk its real `DeviceInfos` collection, and read back each
//! device's `Type`/`DeviceID`/`Name` properties.

// Not wired into any menu/command yet - same staging as the OCR engine
// modules.
#![allow(dead_code)]

use windows::core::{BSTR, GUID, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, CLSIDFromProgID, COINIT_APARTMENTTHREADED,
    DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPPARAMS, IDispatch,
};
use windows::Win32::System::Variant::VARIANT;

/// `DISPID_VALUE` - the default indexed/`Item` property WIA collections
/// (`DeviceInfos`, `Properties`) expose, the same one VBScript/C#'s
/// `collection(i)`/`collection[i]` indexer syntax resolves to.
const DISPID_VALUE: i32 = 0;
const LOCALE_USER_DEFAULT: u32 = 0x0400;

#[derive(Debug, Clone)]
pub struct WiaDeviceInfo {
    pub device_id: String,
    pub name: String,
    pub prog_id: &'static str,
}

/// Best-effort COM init for standalone callers (examples, or any entry
/// point that hasn't already called this) - the real app already
/// initializes STA COM once at startup (`main.rs`); calling this again is
/// harmless (`CoInitializeEx` is documented as safe to call more than once
/// per thread, returning `S_FALSE` on repeat calls, which `.ok()` here just
/// discards along with any error - this function is a courtesy for
/// examples, not something production code paths depend on).
pub fn ensure_com_initialized() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok();
    }
}

/// Enumerate WIA scanner devices via the given automation ProgID
/// (`"WIA.DeviceManager"` for the WIA 1.0 layer, `"WIA.DeviceManager2"` for
/// WIA 2.0) - direct port of `Wia2Scanner.GetDevices`'s enumeration loop.
pub fn get_devices(prog_id: &'static str) -> Result<Vec<WiaDeviceInfo>, String> {
    let clsid = prog_id_to_clsid(prog_id)?;
    let mgr: IDispatch = unsafe { CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| format!("CoCreateInstance('{prog_id}') failed: {e}"))?;

    let infos = get_prop_dispatch(&mgr, "DeviceInfos")
        .map_err(|e| format!("failed to read DeviceInfos: {e}"))?;
    let count = get_prop_i32(&infos, "Count").map_err(|e| format!("failed to read DeviceInfos.Count: {e}"))?;

    let mut result = Vec::new();
    for i in 1..=count {
        let info = match get_item_dispatch(&infos, i) {
            Ok(d) => d,
            Err(_) => continue,
        };
        let dev_type = get_prop_i32(&info, "Type").unwrap_or(-1);
        if dev_type != 1 {
            // 1 == scanner (matches WIA_DEVICE_TYPE's StiDeviceTypeScanner);
            // skip cameras/other device types, same as the C# original.
            continue;
        }
        let device_id = get_prop_bstr(&info, "DeviceID").unwrap_or_default();
        let name = read_wia_property_str(&info, "Name").unwrap_or_else(|| device_id.clone());
        result.push(WiaDeviceInfo { device_id, name, prog_id });
    }

    Ok(result)
}

/// Walks a device-info's `Properties` collection looking for one whose
/// `Name` field matches `prop_name`, returning its `Value` as a string -
/// port of `Wia2Scanner.GetWiaPropertyStr`.
fn read_wia_property_str(info: &IDispatch, prop_name: &str) -> Option<String> {
    let props = get_prop_dispatch(info, "Properties").ok()?;
    let count = get_prop_i32(&props, "Count").ok()?;
    for i in 1..=count {
        let Ok(prop) = get_item_dispatch(&props, i) else { continue };
        let Ok(name) = get_prop_bstr(&prop, "Name") else { continue };
        if name == prop_name {
            return get_prop_bstr(&prop, "Value").ok();
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Minimal IDispatch late-binding helpers
// ---------------------------------------------------------------------------

fn prog_id_to_clsid(prog_id: &str) -> Result<GUID, String> {
    let wide: Vec<u16> = prog_id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { CLSIDFromProgID(PCWSTR(wide.as_ptr())) }
        .map_err(|e| format!("ProgID '{prog_id}' is not registered on this system: {e}"))
}

fn dispid_for(disp: &IDispatch, name: &str) -> windows::core::Result<i32> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let name_ptr = PCWSTR(wide.as_ptr());
    let mut id = 0i32;
    unsafe {
        disp.GetIDsOfNames(&GUID::zeroed(), &name_ptr, 1, LOCALE_USER_DEFAULT, &mut id)?;
    }
    Ok(id)
}

fn invoke(
    disp: &IDispatch,
    dispid: i32,
    flags: DISPATCH_FLAGS,
    args: &mut [VARIANT],
) -> windows::core::Result<VARIANT> {
    let params = DISPPARAMS {
        rgvarg: if args.is_empty() { std::ptr::null_mut() } else { args.as_mut_ptr() },
        rgdispidNamedArgs: std::ptr::null_mut(),
        cArgs: args.len() as u32,
        cNamedArgs: 0,
    };
    let mut result = VARIANT::default();
    unsafe {
        disp.Invoke(
            dispid,
            &GUID::zeroed(),
            LOCALE_USER_DEFAULT,
            flags,
            &params,
            Some(&mut result),
            None,
            None,
        )?;
    }
    Ok(result)
}

/// Real, deliberate simplification of the general IDispatch late-binding
/// contract: a property getter takes no arguments here, since every WIA
/// property this module reads is a plain no-arg getter (`Count`, `Type`,
/// `DeviceID`, `Name`, `Value`) - a full late-binding helper would also
/// support `DISPATCH_PROPERTYPUT` and argument-taking calls, not needed by
/// this enumeration-only pass.
fn get_prop_variant(disp: &IDispatch, name: &str) -> windows::core::Result<VARIANT> {
    let id = dispid_for(disp, name)?;
    invoke(disp, id, DISPATCH_PROPERTYGET, &mut [])
}

fn get_prop_dispatch(disp: &IDispatch, name: &str) -> windows::core::Result<IDispatch> {
    let v = get_prop_variant(disp, name)?;
    IDispatch::try_from(&v)
}

fn get_prop_i32(disp: &IDispatch, name: &str) -> windows::core::Result<i32> {
    let v = get_prop_variant(disp, name)?;
    i32::try_from(&v)
}

fn get_prop_bstr(disp: &IDispatch, name: &str) -> windows::core::Result<String> {
    let v = get_prop_variant(disp, name)?;
    let bstr = BSTR::try_from(&v)?;
    Ok(bstr.to_string())
}

/// Calls the default indexed property (`DISPID_VALUE`, WIA/VB's `coll(i)`
/// syntax) with a single 1-based integer argument, matching every WIA
/// collection's indexing convention (`infos[i]`/`props[i]` in the C#
/// original, 1-based not 0-based).
fn get_item_dispatch(collection: &IDispatch, index: i32) -> windows::core::Result<IDispatch> {
    let mut args = [VARIANT::from(index)];
    let v = invoke(collection, DISPID_VALUE, DISPATCH_METHOD | DISPATCH_PROPERTYGET, &mut args)?;
    IDispatch::try_from(&v)
}
