//! WIA scanner device enumeration - Rust port of the enumeration half of
//! `legacy/ScanMaster.Core/Scanning/Wia2Scanner.cs`.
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
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, CLSIDFromProgID,
    COINIT_APARTMENTTHREADED, DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET,
    DISPPARAMS, EXCEPINFO, IDispatch,
};
use windows::Win32::Foundation::DISP_E_EXCEPTION;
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
    pub prog_id: String,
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

/// Runs `work` in a COM apartment of its own, for a thread made just for one call into the scanner
/// driver (`driver_call`): the WIA objects are made, used and dropped inside `work`, never shared
/// with another thread. The apartment is left when `work` returns, if it was entered here.
pub fn in_apartment<T>(work: impl FnOnce() -> T) -> T {
    let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let result = work();
    if entered {
        unsafe { CoUninitialize() };
    }
    result
}

/// Enumerate WIA scanner devices via the given automation ProgID
/// (`"WIA.DeviceManager"` for the WIA 1.0 layer, `"WIA.DeviceManager2"` for
/// WIA 2.0) - direct port of `Wia2Scanner.GetDevices`'s enumeration loop.
pub fn get_devices(prog_id: &str) -> Result<Vec<WiaDeviceInfo>, String> {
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
        result.push(WiaDeviceInfo { device_id, name, prog_id: prog_id.to_string() });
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
    let mut thrown = EXCEPINFO::default();
    let outcome = unsafe {
        disp.Invoke(
            dispid,
            &GUID::zeroed(),
            LOCALE_USER_DEFAULT,
            flags,
            &params,
            Some(&mut result),
            Some(&mut thrown),
            None,
        )
    };
    match outcome {
        Ok(()) => Ok(result),
        // A WIA object reports its own error (paper jam, feeder empty) as an exception: the
        // call itself only says "exception occurred", and the code is in the exception.
        Err(e) if e.code() == DISP_E_EXCEPTION && thrown.scode != 0 => Err(windows::core::Error::from_hresult(windows::core::HRESULT(thrown.scode))),
        Err(e) => Err(e),
    }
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

// ============================================================================
// WIA scan transfer - port of Wia2Scanner.Connect / FindScanItem / SetProps / Transfer
// ============================================================================

/// WIA item property IDs for setting scan parameters
mod wia_props {
    pub const IPS_X_RES: i32 = 6147;
    pub const IPS_Y_RES: i32 = 6148;
    pub const IPS_BRIGHTNESS: i32 = 6149;
    pub const IPS_CONTRAST: i32 = 6150;
    /// WIA_DPS_DOCUMENT_HANDLING_SELECT: 0x01 feeder, 0x02 flatbed, 0x04 duplex.
    pub const DPS_DOCUMENT_HANDLING_SELECT: i32 = 3088;
    pub const IPA_DATATYPE: i32 = 4103;
    pub const IPA_ITEM_FLAGS: i32 = 4101;
    /// WiaItemTypeImage (0x10) or WiaItemTypeTransfer (0x2000): a scannable item.
    pub const ITEM_FLAG_TRANSFER: i32 = 0x10 | 0x2000;
}

/// WIA data type values (IPA_DATATYPE)
/// (WIA_DATA_* in wiadef.h: 0 threshold, 1 dither, 2 grayscale, 3 color.
/// This used to say 0/1/2, so "grayscale" asked for dithering and "color"
/// for grayscale.)
pub mod wia_data_type {
    pub const BW: i32 = 0;
    pub const GRAYSCALE: i32 = 2;
    pub const COLOR: i32 = 3;
}

/// Result of a WIA scan transfer - raw image bytes
pub struct WiaTransferResult {
    pub image_bytes: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

/// Sets a WIA item property by its ID, the way WIA's automation layer
/// works: find the `Property` in `Item.Properties` whose `PropertyID`
/// matches, then assign its `Value` (DISPATCH_PROPERTYPUT with the
/// DISPID_PROPERTYPUT named argument). This used to invoke the property ID
/// as if it were a method on the item, which always failed - so every scan
/// stopped at "Set IPS_X_RES failed" before reaching the transfer.
fn set_prop_by_id(item: &IDispatch, prop_id: i32, value: i32) -> windows::core::Result<()> {
    let props = get_prop_dispatch(item, "Properties")?;
    let count = get_prop_i32(&props, "Count")?;
    for i in 1..=count {
        let Ok(prop) = get_item_dispatch(&props, i) else { continue };
        if get_prop_i32(&prop, "PropertyID").ok() != Some(prop_id) {
            continue;
        }
        let value_id = dispid_for(&prop, "Value")?;
        let mut value_variant = VARIANT::from(value);
        let mut named: i32 = -3; // DISPID_PROPERTYPUT
        let params = DISPPARAMS {
            rgvarg: &mut value_variant,
            rgdispidNamedArgs: &mut named,
            cArgs: 1,
            cNamedArgs: 1,
        };
        unsafe {
            prop.Invoke(
                value_id,
                &GUID::zeroed(),
                LOCALE_USER_DEFAULT,
                DISPATCH_FLAGS(0x4), // DISPATCH_PROPERTYPUT
                &params,
                None,
                None,
                None,
            )?;
        }
        return Ok(());
    }
    Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG))
}

/// Connect to a WIA scanner device by device_id and return the root item.
/// Port of Wia2Scanner.Connect().
fn wia_connect(prog_id: &str, device_id: &str) -> Result<IDispatch, String> {
    let clsid = prog_id_to_clsid(prog_id).map_err(|e| e.to_string())?;
    let mgr: IDispatch = unsafe { CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| format!("CoCreateInstance failed: {e}"))?;

    // Get DeviceInfos collection
    let infos = get_prop_dispatch(&mgr, "DeviceInfos")
        .map_err(|e| format!("failed to get DeviceInfos: {e}"))?;
    let count = get_prop_i32(&infos, "Count")
        .map_err(|e| format!("failed to get DeviceInfos.Count: {e}"))?;

    // Find the device with matching DeviceID
    let mut found: Option<IDispatch> = None;
    for i in 1..=count {
        if let Ok(info) = get_item_dispatch(&infos, i) {
            if let Ok(id) = get_prop_bstr(&info, "DeviceID") {
                if id == device_id {
                    found = Some(info);
                    break;
                }
            }
        }
    }
    let device = found.ok_or_else(|| "Device not found".to_string())?;

    // Call Connect() on the device info - this returns the root item
    let id = dispid_for(&device, "Connect").map_err(|e| format!("Connect not found: {e}"))?;
    let result = invoke(&device, id, DISPATCH_METHOD, &mut [])
        .map_err(|e| error_words(e.code().0 as u32).map(str::to_string).unwrap_or_else(|| format!("Connect failed: {e}")))?;
    IDispatch::try_from(&result)
        .map_err(|e| format!("Connect did not return IDispatch: {e}"))
}

/// The scan item under a connected WIA device: the first item (searching
/// the device's `Items`, then theirs) whose item-flags property has the
/// transfer flag, else the device's first item. Port of
/// Wia2Scanner.FindScanItem(). (This used to read "ItemFlags" and
/// "Children", which the WIA automation objects don't have - the flags
/// are property 4101 in `Properties` and sub-items are `Items` - so every
/// scan failed with "No scan item found".)
fn find_scan_item(device: &IDispatch) -> Result<IDispatch, String> {
    let items = get_prop_dispatch(device, "Items").map_err(|e| format!("FindScanItem failed: the scanner has no items ({e})"))?;
    let count = get_prop_i32(&items, "Count").unwrap_or(0);
    scanmaster_core::logging::log_info("Scan", &format!("WIA: device has {count} item(s)"));
    if let Some(found) = find_transfer_item(&items, 0) {
        return Ok(found);
    }
    scanmaster_core::logging::log_info("Scan", "WIA: no item has the transfer flag; using the first item");
    get_item_dispatch(&items, 1).map_err(|e| format!("FindScanItem failed: the scanner reported no scan item ({e})"))
}

/// Depth-first search of an `Items` collection for an item with the
/// transfer flag.
fn find_transfer_item(items: &IDispatch, depth: u32) -> Option<IDispatch> {
    let count = get_prop_i32(items, "Count").ok()?;
    for i in 1..=count {
        let Ok(item) = get_item_dispatch(items, i) else { continue };
        let flags = find_property(&item, wia_props::IPA_ITEM_FLAGS).and_then(|p| get_prop_i32(&p, "Value")).unwrap_or(0);
        scanmaster_core::logging::log_info("Scan", &format!("WIA: item {i} (level {depth}) flags 0x{flags:X}"));
        if flags & wia_props::ITEM_FLAG_TRANSFER != 0 {
            return Some(item);
        }
        if depth < 3 {
            if let Some(found) = get_prop_dispatch(&item, "Items").ok().and_then(|sub| find_transfer_item(&sub, depth + 1)) {
                return Some(found);
            }
        }
    }
    None
}

pub const FEEDER_EMPTY: &str = "The document feeder is empty.";

/// Windows' scanner error codes (WIA_ERROR_* in wiadef.h) in words.
pub(crate) fn error_words(code: u32) -> Option<&'static str> {
    Some(match code {
        0x8021_0002 => "Paper is jammed in the scanner. Clear it and scan again.",
        0x8021_0003 => FEEDER_EMPTY,
        0x8021_0004 => "The scanner reported a paper problem. Check the feeder.",
        0x8021_0005 => "The scanner is offline. Check its power and connection.",
        0x8021_0006 => "The scanner is busy. Close other scanning programs and try again.",
        0x8021_0007 => "The scanner is still warming up. Wait a moment and try again.",
        0x8021_0008 => "The scanner needs attention. Check its own display.",
        0x8021_000A => "The connection to the scanner was lost.",
        0x8021_0015 => "Windows cannot find the scanner.",
        0x8021_0016 => "The scanner cover is open.",
        _ => return None,
    })
}

/// WIA automation format GUID for PNG (wiaFormatPNG).
const WIA_FORMAT_PNG: &str = "{B96B3CAF-0728-11D3-9D7B-0000F81EF32E}";

/// Scans one page: `Item.Transfer(wiaFormatPNG)` returns a WIA `ImageFile`,
/// which `SaveFile` writes to a temp file that is then read back and
/// deleted. (Reading `ImageFile.FileData` would avoid the temp file but
/// needs SAFEARRAY unpacking; the file route is simple and is what the WIA
/// automation samples use.) Port of Wia2Scanner.Transfer().
fn wia_transfer(item: &IDispatch) -> Result<Vec<u8>, String> {
    let transfer_id = dispid_for(item, "Transfer").map_err(|e| format!("WIA item has no Transfer method: {e}"))?;
    let mut args = [VARIANT::from(BSTR::from(WIA_FORMAT_PNG))];
    let image = invoke(item, transfer_id, DISPATCH_METHOD, &mut args)
        .map_err(|e| error_words(e.code().0 as u32).map(str::to_string).unwrap_or_else(|| format!("The scanner did not return a page (WIA Transfer failed: {e})")))?;
    let image = IDispatch::try_from(&image).map_err(|e| format!("WIA Transfer returned no image: {e}"))?;

    let path = std::env::temp_dir().join(format!(
        "scanmaster_wia_{}_{}.png",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
    ));
    let save_id = dispid_for(&image, "SaveFile").map_err(|e| format!("WIA image has no SaveFile method: {e}"))?;
    let mut save_args = [VARIANT::from(BSTR::from(path.to_string_lossy().as_ref()))];
    invoke(&image, save_id, DISPATCH_METHOD, &mut save_args).map_err(|e| format!("Saving the scanned page failed: {e}"))?;
    let bytes = std::fs::read(&path).map_err(|e| format!("Reading the scanned page failed: {e}"));
    let _ = std::fs::remove_file(&path);
    bytes
}

/// Perform a complete WIA scan: connect, set properties, transfer image.
/// This is the main entry point for WIA scanning, matching Wia2Scanner.ScanSync().
pub fn scan_page(
    prog_id: &str,
    device_id: &str,
    dpi: i32,
    color_mode: i32, // 0=BW, 1=Grayscale, 2=Color
    brightness: i32,
    contrast: i32,
    feeder: bool,
    duplex: bool,
    // Called just before the page is transferred: from there on the call may take minutes.
    before_transfer: &dyn Fn(),
) -> Result<WiaTransferResult, String> {
    // Connect to the device
    let root = wia_connect(prog_id, device_id)?;

    // Which source to scan from is a property of the device itself (WIA_DPS_DOCUMENT_HANDLING_SELECT):
    // the feeder, or the flatbed. Without it a scanner uses its own default, so asking for the feeder
    // used to scan the glass. Best-effort: a device without a feeder keeps what it has.
    let handling = if feeder { 0x01 | if duplex { 0x04 } else { 0 } } else { 0x02 };
    if let Err(e) = set_prop_by_id(&root, wia_props::DPS_DOCUMENT_HANDLING_SELECT, handling) {
        scanmaster_core::logging::log_warn("Scan", &format!("WIA: could not select the {} ({e})", if feeder { "feeder" } else { "flatbed" }));
    }

    // Find the scan item
    let item = find_scan_item(&root)?;

    // Scan settings, best-effort like the C# original's per-property
    // try/catch: a scanner that rejects one (unsupported DPI, a brightness
    // outside its range) keeps its own default and the scan still runs.
    for (name, id, value) in [
        ("resolution", wia_props::IPS_X_RES, dpi),
        ("resolution", wia_props::IPS_Y_RES, dpi),
        ("colour mode", wia_props::IPA_DATATYPE, color_mode),
        ("brightness", wia_props::IPS_BRIGHTNESS, brightness),
        ("contrast", wia_props::IPS_CONTRAST, contrast),
    ] {
        if let Err(e) = set_prop_by_id(&item, id, value) {
            scanmaster_core::logging::log_warn("Scan", &format!("WIA: could not set {name} ({id}) to {value}: {e}"));
        }
    }

    // Transfer the image
    before_transfer();
    let image_bytes = wia_transfer(&item)?;

    Ok(WiaTransferResult {
        image_bytes,
        width: 0, // Would need to parse image header to get dimensions
        height: 0,
    })
}

/// The resolutions the scanner offers, from its scan item's horizontal
/// resolution property (WIA_IPS_XRES): WIA describes it as a list of
/// values or as a min/max/step range. A range is offered as the usual
/// resolutions that fall on it.
pub fn supported_dpi(prog_id: &str, device_id: &str) -> Result<Vec<i32>, String> {
    let root = wia_connect(prog_id, device_id)?;
    let item = find_scan_item(&root)?;
    let prop = find_property(&item, wia_props::IPS_X_RES).map_err(|e| format!("no resolution property: {e}"))?;
    // WiaSubType: 1 range, 2 list.
    let sub_type = get_prop_i32(&prop, "SubType").unwrap_or(0);
    let mut dpis = match sub_type {
        2 => {
            let values = get_prop_dispatch(&prop, "SubTypeValues").map_err(|e| format!("SubTypeValues: {e}"))?;
            let count = get_prop_i32(&values, "Count").unwrap_or(0);
            (1..=count)
                .filter_map(|i| {
                    let mut args = [VARIANT::from(i)];
                    let v = invoke(&values, DISPID_VALUE, DISPATCH_METHOD | DISPATCH_PROPERTYGET, &mut args).ok()?;
                    i32::try_from(&v).ok()
                })
                .collect::<Vec<i32>>()
        }
        1 => {
            let min = get_prop_i32(&prop, "SubTypeMin").map_err(|e| format!("SubTypeMin: {e}"))?;
            let max = get_prop_i32(&prop, "SubTypeMax").map_err(|e| format!("SubTypeMax: {e}"))?;
            let step = get_prop_i32(&prop, "SubTypeStep").unwrap_or(1);
            dpis_in_range(min, max, step)
        }
        _ => vec![get_prop_i32(&prop, "Value").map_err(|e| format!("resolution value: {e}"))?],
    };
    dpis.retain(|d| *d > 0);
    dpis.sort_unstable();
    dpis.dedup();
    if dpis.is_empty() {
        return Err("the scanner reported no resolutions".to_string());
    }
    Ok(dpis)
}

/// The usual scanning resolutions that lie on a WIA min/max/step range
/// (plus the range's ends when none do).
pub(crate) fn dpis_in_range(min: i32, max: i32, step: i32) -> Vec<i32> {
    const COMMON: [i32; 10] = [75, 100, 150, 200, 240, 300, 400, 600, 1200, 2400];
    let on_range = |d: i32| d >= min && d <= max && (step <= 1 || (d - min) % step == 0);
    let mut out: Vec<i32> = COMMON.into_iter().filter(|d| on_range(*d)).collect();
    if out.is_empty() && min > 0 && max >= min {
        out = if min == max { vec![min] } else { vec![min, max] };
    }
    out
}

/// A scan item property by its WIA property ID.
fn find_property(item: &IDispatch, prop_id: i32) -> windows::core::Result<IDispatch> {
    let props = get_prop_dispatch(item, "Properties")?;
    let count = get_prop_i32(&props, "Count")?;
    for i in 1..=count {
        let Ok(prop) = get_item_dispatch(&props, i) else { continue };
        if get_prop_i32(&prop, "PropertyID").ok() == Some(prop_id) {
            return Ok(prop);
        }
    }
    Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG))
}

/// Test connection to a WIA device - tries to connect and get device info.
pub fn test_connection(prog_id: &str, device_id: &str) -> Result<(bool, String), String> {
    match wia_connect(prog_id, device_id) {
        Ok(_root) => Ok((true, "Connected successfully".to_string())),
        Err(e) => Ok((false, format!("Connection failed: {}", e))),
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn a_busy_scanner_is_known_by_its_words() {
        assert!(crate::scanner::is_busy(error_words(0x8021_0006).unwrap()));
        assert!(!crate::scanner::is_busy(error_words(0x8021_0002).unwrap()));
    }

    /// The WIA objects made on a thread of its own, as `driver_call` runs them (no scanner needed).
    #[test]
    fn wia_works_in_an_apartment_of_its_own() {
        let found = std::thread::spawn(|| in_apartment(|| get_devices("WIA.DeviceManager").map(|d| d.len()))).join().unwrap();
        assert!(found.is_ok(), "{found:?}");
    }

    #[test]
    fn scanner_error_codes_are_put_into_words() {
        assert_eq!(error_words(0x8021_0003), Some(FEEDER_EMPTY));
        assert!(error_words(0x8021_0002).unwrap().contains("jammed"));
        assert!(error_words(0x8021_0016).unwrap().contains("cover"));
        assert_eq!(error_words(0x8000_4005), None);
    }

    /// WIA's own exceptions must come back as their own code, not as "exception occurred".
    /// Uses the WIA objects Windows ships with; no scanner is needed.
    #[test]
    fn a_wia_exception_keeps_its_own_code() {
        ensure_com_initialized();
        let clsid = prog_id_to_clsid("WIA.DeviceManager").expect("WIA is part of Windows");
        let manager: IDispatch = unsafe { CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let infos = get_prop_dispatch(&manager, "DeviceInfos").unwrap();
        let error = get_item_dispatch(&infos, 999).expect_err("there is no 999th scanner");
        assert_ne!(error.code(), DISP_E_EXCEPTION, "{error}");
    }

    /// Needs a WIA scanner: finds each one's scan item and reads its
    /// resolutions (no page is scanned). `cargo test -- --ignored live_wia`
    #[test]
    #[ignore]
    fn live_wia_finds_scan_item() {
        ensure_com_initialized();
        for prog_id in ["WIA.DeviceManager"] {
            let devices = get_devices(prog_id).expect("enumerate");
            println!("{prog_id}: {} scanner(s)", devices.len());
            for d in devices {
                println!("  {} -> {:?}", d.name, supported_dpi(prog_id, &d.device_id));
            }
        }
    }
}
