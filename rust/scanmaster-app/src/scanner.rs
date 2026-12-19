//! Scanner abstraction layer - Rust port of `legacy/ScanMaster.Core/Scanning/IScannerDevice.cs`
//!
//! Provides a protocol-agnostic interface (WIA 1, WIA 2, TWAIN, eSCL) for scanner
//! operations. All UI code talks to `IScannerDevice`; concrete implementations handle
//! the COM/API details.
//!
//! Threading: all COM operations run on dedicated STA threads to match C# behavior.

use crate::{scan_escl, scan_twain, scan_wia};

// ============================================================================
// Public types
// ============================================================================

/// Scanner protocol for device discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScannerProtocol {
    /// Every way of reaching a scanner at once, each scanner listed once (see `enumerate_all`).
    All,
    WiaDefault,
    Wia1,
    Wia2,
    Twain,
    Escl,
}

impl ScannerProtocol {
    pub fn from_tag(tag: &str) -> Self {
        match tag {
            "all" => ScannerProtocol::All,
            "wia1" => ScannerProtocol::Wia1,
            "wia2" => ScannerProtocol::Wia2,
            "twain" => ScannerProtocol::Twain,
            "escl" => ScannerProtocol::Escl,
            _ => ScannerProtocol::WiaDefault,
        }
    }

    pub fn tag(&self) -> &'static str {
        match self {
            ScannerProtocol::All => "all",
            ScannerProtocol::WiaDefault => "wia-default",
            ScannerProtocol::Wia1 => "wia1",
            ScannerProtocol::Wia2 => "wia2",
            ScannerProtocol::Twain => "twain",
            ScannerProtocol::Escl => "escl",
        }
    }
}

/// Where the pages come from: the flat glass, or the automatic document feeder. (Two sides of a
/// sheet, `ScanOptions::duplex`, is a separate choice that only the feeder can make.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScanSource {
    #[default]
    Platen,
    Feeder,
}

/// Scan options matching C# `ScanOptions`.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub source: ScanSource,
    pub dpi: i32,
    pub color_mode: ColorMode,
    pub page_size: String,
    pub duplex: bool,
    pub brightness: i32,
    pub contrast: i32,
    pub driver: String,
    pub timeout_seconds: i32,
    pub max_adf_pages: i32,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            source: ScanSource::Platen,
            dpi: 300,
            color_mode: ColorMode::Grayscale,
            page_size: "a4".to_string(),
            duplex: false,
            brightness: 0,
            contrast: 0,
            driver: "wia-default".to_string(),
            timeout_seconds: 60,
            max_adf_pages: 50,
        }
    }
}

impl ScanOptions {
    /// Returns WIA IPA_DATATYPE value: 0=BW, 1=Gray, 2=Color
    pub fn wia_data_type(&self) -> i32 {
        // WIA_DATA_* values (see `scan_wia::wia_data_type`).
        match self.color_mode {
            ColorMode::Color => crate::scan_wia::wia_data_type::COLOR,
            ColorMode::Grayscale => crate::scan_wia::wia_data_type::GRAYSCALE,
            ColorMode::Bw => crate::scan_wia::wia_data_type::BW,
        }
    }
}

/// Color mode for scanning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    Color,
    Grayscale,
    Bw,
}

impl ColorMode {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "color" => ColorMode::Color,
            "grayscale" | "gray" => ColorMode::Grayscale,
            "bw" | "blackandwhite" | "black and white" => ColorMode::Bw,
            _ => ColorMode::Grayscale,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ColorMode::Color => "color",
            ColorMode::Grayscale => "grayscale",
            ColorMode::Bw => "bw",
        }
    }
}

/// Result of a scan operation — image bytes plus any OCR text.
#[derive(Debug, Clone)]
pub struct ScannedPage {
    pub image_bytes: Vec<u8>,
    pub ocr_text: String,
}

impl ScannedPage {
    pub fn new(image_bytes: Vec<u8>, ocr_text: &str) -> Self {
        Self {
            image_bytes,
            ocr_text: ocr_text.to_string(),
        }
    }
}

/// Default values loaded from preferences and passed to ScanDialog.
#[derive(Debug, Clone)]
pub struct ScanDefaults {
    pub driver: String,
    pub dpi: i32,
    pub color_mode: String,
    pub scan_mode: ScanMode,
    pub background: bool,
    pub show_preview: bool,
    pub max_adf_pages: i32,
    pub operation: ScanOperation,
    pub insert_pos: InsertPosition,
    pub new_document: bool,
    pub ocr_engine: OcrEngine,
    pub ocr_lang: String,
}

impl Default for ScanDefaults {
    fn default() -> Self {
        Self {
            driver: "wia-default".to_string(),
            dpi: 300,
            color_mode: "grayscale".to_string(),
            scan_mode: ScanMode::Single,
            background: false,
            show_preview: true,
            max_adf_pages: 50,
            operation: ScanOperation::ScanOcr,
            insert_pos: InsertPosition::After,
            new_document: false,
            ocr_engine: OcrEngine::Windows,
            ocr_lang: "en".to_string(),
        }
    }
}

/// Scan mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMode {
    Single,
    Adf,
    Manual,
    Timed,
}

impl ScanMode {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "single" => ScanMode::Single,
            "adf" => ScanMode::Adf,
            "manual" => ScanMode::Manual,
            "timed" => ScanMode::Timed,
            _ => ScanMode::Single,
        }
    }
}

/// Scan operation type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanOperation {
    Scan,
    ScanOcr,
    Ocr,
}

impl ScanOperation {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "scan" => ScanOperation::Scan,
            "scan-ocr" | "scanocr" => ScanOperation::ScanOcr,
            "ocr" => ScanOperation::Ocr,
            _ => ScanOperation::ScanOcr,
        }
    }
}

/// Insert position for scanned pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertPosition {
    After,
    Before,
    Begin,
    End,
}

impl InsertPosition {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "after" => InsertPosition::After,
            "before" => InsertPosition::Before,
            "begin" | "beginning" => InsertPosition::Begin,
            "end" => InsertPosition::End,
            _ => InsertPosition::After,
        }
    }
}

/// OCR engine selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrEngine {
    Windows,
    Tesseract,
    Paddle,
    MistralOcr,
    Mathpix,
    Datalab,
    Doctly,
    Tensorlake,
}

impl OcrEngine {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "windows" => OcrEngine::Windows,
            "tesseract" => OcrEngine::Tesseract,
            "paddle" => OcrEngine::Paddle,
            "mistral-ocr" | "mistralocr" => OcrEngine::MistralOcr,
            "mathpix" => OcrEngine::Mathpix,
            "datalab" => OcrEngine::Datalab,
            "doctly" => OcrEngine::Doctly,
            "tensorlake" => OcrEngine::Tensorlake,
            _ => OcrEngine::Windows,
        }
    }
}

/// Saved cloud OCR credentials, read on the UI thread (the settings store
/// belongs to it) and handed to an OCR worker thread.
#[derive(Clone, Default)]
pub struct CloudOcrKeys {
    pub mistral_key: String,
    pub mistral_model: String,
    pub mathpix_app_id: String,
    pub mathpix_app_key: String,
    pub datalab_key: String,
}

impl CloudOcrKeys {
    pub fn load() -> Self {
        let get = |k: &str| crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(k)).unwrap_or_default().trim().to_string();
        CloudOcrKeys {
            mistral_key: get("prefs.ocr_mistral_key"),
            mistral_model: crate::ocr_cloud::normalize_mistral_ocr_model(&get("prefs.ocr_mistral_model")),
            mathpix_app_id: get("prefs.ocr_mathpix_app_id"),
            mathpix_app_key: get("prefs.ocr_mathpix_app_key"),
            datalab_key: get("prefs.ocr_datalab_key"),
        }
    }
}

/// Recognises one image with `engine` (blocking - call off the UI thread).
/// Cloud engines use `keys`; engines with no single-image API (Doctly,
/// Tensorlake) fall back to Windows OCR.
pub fn recognize_image(engine: OcrEngine, bytes: &[u8], lang: &str, keys: &CloudOcrKeys) -> Result<String, String> {
    recognize_image_full(engine, bytes, lang, keys).map(|r| r.text)
}

/// As `recognize_image`, with the words and their confidence.
pub fn recognize_image_full(engine: OcrEngine, bytes: &[u8], lang: &str, keys: &CloudOcrKeys) -> Result<scanmaster_core::ocr::OcrResult, String> {
    match engine {
        OcrEngine::Tesseract => crate::ocr_tesseract::recognize(bytes, lang),
        OcrEngine::Paddle => crate::ocr_paddle::recognize(bytes, lang),
        OcrEngine::MistralOcr => crate::ocr_cloud::mistral_ocr(bytes, &keys.mistral_key, &keys.mistral_model),
        OcrEngine::Mathpix => crate::ocr_cloud::mathpix_ocr(bytes, &keys.mathpix_app_id, &keys.mathpix_app_key),
        OcrEngine::Datalab => crate::ocr_cloud::datalab_ocr(bytes, &keys.datalab_key),
        _ => crate::ocr_windows::recognize_blocking(bytes, lang),
    }
}

// ============================================================================
// WIA constants
// ============================================================================

/// WIA property IDs matching the C# Wia2Scanner constants.
pub mod wia_consts {
    /// WIA_IPS_XRES - horizontal resolution property ID
    pub const IPS_X_RES: i32 = 6147;
    /// WIA_IPS_YRES - vertical resolution property ID
    pub const IPS_Y_RES: i32 = 6148;
    /// WIA_IPA_DATATYPE - data type property ID (0=BW, 1=Gray, 2=Color)
    pub const IPA_DATATYPE: i32 = 4103;
    /// WIA_IPA_ITEM_FLAGS - item flags property ID
    pub const IPA_ITEM_FLAGS: i32 = 4101;
    /// WiaItemFlag for transfer
    pub const ITEM_FLAG_TRANSFER: i32 = 0x10;

    /// Transfer format GUIDs
    pub const FORMAT_PNG: &str = "{B96B3CAF-0728-11D3-9D7B-0000F81EF32E}";
    pub const FORMAT_BMP: &str = "{B96B3CAE-0728-11D3-9D7B-0000F81EF32E}";
    pub const FORMAT_JPEG: &str = "{B96B3CAB-0728-11D3-9D7B-0000F81EF32E}";

    /// Standard DPI values offered regardless of device step size
    pub const STANDARD_DPI: &[i32] = &[75, 100, 150, 200, 300, 400, 600, 800, 1200, 1600, 2400];

    /// Fallback DPI values when device query fails
    pub const FALLBACK_DPI: &[i32] = &[75, 150, 200, 300, 600];

    /// Connect timeout in milliseconds
    pub const CONNECT_TIMEOUT_MS: i32 = 20_000;
}

// ============================================================================
// Scanner Manager - device discovery
// ============================================================================

/// Discovers scanner devices from WIA 1, WIA 2, TWAIN, or eSCL based on protocol.
pub fn get_devices(protocol: ScannerProtocol) -> Vec<Box<dyn ScannerDevice>> {
    let mut devices = Vec::new();

    match protocol {
        ScannerProtocol::All => {
            // The list the Scan window last built, so a position in it means the same scanner later;
            // `refresh_devices` builds a new one.
            let cached = ALL_CACHE.lock().unwrap().clone();
            let specs = match cached {
                Some(specs) => specs,
                None => return enumerate_all(twain_pref()),
            };
            devices.extend(specs.iter().map(DeviceSpec::build));
        }
        ScannerProtocol::WiaDefault => {
            // Try WIA.DeviceManager first, then WIA.DeviceManager2
            let wia1 = get_wia_devices("WIA.DeviceManager");
            if wia1.is_empty() {
                devices.extend(get_wia_devices("WIA.DeviceManager2"));
            } else {
                devices.extend(wia1);
            }
        }
        ScannerProtocol::Wia1 => {
            devices.extend(get_wia_devices("WIA.DeviceManager"));
        }
        ScannerProtocol::Wia2 => {
            devices.extend(get_wia_devices("WIA.DeviceManager2"));
        }
        ScannerProtocol::Twain => {
            // DTWAIN-backed enumeration via the dedicated worker thread
            // (see scan_twain.rs for the same STA-with-message-pump
            // pattern the C# `TwainScanner.RunOnStaWithPump` uses).
            devices.extend(get_twain_devices());
        }
        ScannerProtocol::Escl => {
            devices.extend(get_escl_devices());
        }
    }

    devices
}

fn get_wia_devices(prog_id: &str) -> Vec<Box<dyn ScannerDevice>> {
    let infos = match scan_wia::get_devices(prog_id) {
        Ok(infos) => infos,
        Err(e) => {
            println!("[scanner] WIA enumeration failed for {}: {}", prog_id, e);
            return Vec::new();
        }
    };

    infos
        .into_iter()
        .map(|info| {
            Box::new(WiaScanner::new(
                info.device_id,
                info.name,
                prog_id,
            )) as Box<dyn ScannerDevice>
        })
        .collect()
}

fn get_escl_devices() -> Vec<Box<dyn ScannerDevice>> {
    let infos = match scan_escl::discover_devices() {
        Ok(infos) => infos,
        Err(e) => {
            println!("[scanner] eSCL discovery failed: {}", e);
            return Vec::new();
        }
    };

    infos
        .into_iter()
        .map(|info| {
            Box::new(EsclScanner::new(info.name, info.url)) as Box<dyn ScannerDevice>
        })
        .collect()
}

// ============================================================================
// All scanners at once
// ============================================================================

/// What is needed to make a scanner again without asking Windows or the network anything, so the list the
/// Scan window shows can be remembered and the same position means the same scanner later.
#[derive(Debug, Clone, PartialEq)]
pub enum DeviceSpec {
    Wia { device_id: String, name: String, prog_id: String },
    Escl { name: String, url: String },
    Twain { name: String },
}

impl DeviceSpec {
    pub fn name(&self) -> &str {
        match self {
            DeviceSpec::Wia { name, .. } | DeviceSpec::Escl { name, .. } | DeviceSpec::Twain { name } => name,
        }
    }

    fn build(&self) -> Box<dyn ScannerDevice> {
        match self {
            DeviceSpec::Wia { device_id, name, prog_id } => Box::new(WiaScanner::new(device_id.clone(), name.clone(), prog_id)),
            DeviceSpec::Escl { name, url } => Box::new(EsclScanner::new(name.clone(), url.clone())),
            DeviceSpec::Twain { name } => Box::new(TwainScanner::new(name.clone())),
        }
    }
}

static ALL_CACHE: std::sync::Mutex<Option<Vec<DeviceSpec>>> = std::sync::Mutex::new(None);

/// How long to wait for the slowest way of looking before showing what the others found.
const ENUMERATE_ALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// "Also list TWAIN drivers" (Preferences > Scanning); off unless the user turned it on.
pub fn twain_pref() -> bool {
    crate::preferences_db_for_dialogs().map(|db| db.get_setting_bool("prefs.list_twain", false)).unwrap_or(false)
}

/// The scanners to show for a driver choice, asking again for "All" (the others always ask again).
pub fn refresh_devices(protocol: ScannerProtocol) -> Vec<Box<dyn ScannerDevice>> {
    if protocol == ScannerProtocol::All {
        enumerate_all(twain_pref())
    } else {
        get_devices(protocol)
    }
}

/// The scanner a name belongs to, ignoring how Windows or the network spells it: case, a "[serial]" or
/// "(WSD)" tail, a "#3", the word "series" and punctuation. "Pantum M6550NW series[23E807]" and
/// "Pantum M6550NW series" give the same key.
pub fn model_key(name: &str) -> String {
    let mut plain = String::new();
    let mut depth = 0u32;
    for ch in name.chars() {
        match ch {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            c if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let plain = without_windows_number(&plain).unwrap_or(&plain).to_lowercase();
    plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && *w != "series")
        .collect::<Vec<_>>()
        .join(" ")
}

/// Puts what each way of looking found into one list with each scanner once. Windows' own scanning (WIA)
/// comes first and is never dropped; a network (eSCL) entry is dropped only when a WIA entry of the same
/// model takes its place, one for one, so a USB scanner can never be hidden behind a network copy and a
/// second scanner of one model is still listed. TWAIN entries stay: asking for them was a choice.
pub fn merge_specs(wia: Vec<DeviceSpec>, escl: Vec<DeviceSpec>, twain: Vec<DeviceSpec>) -> Vec<DeviceSpec> {
    let mut free: Vec<(String, bool)> = wia.iter().map(|d| (model_key(d.name()), false)).collect();
    let mut out = wia;
    for e in escl {
        let key = model_key(e.name());
        match free.iter_mut().find(|(k, taken)| !*taken && *k == key) {
            Some(slot) => slot.1 = true,
            None => out.push(e),
        }
    }
    out.extend(twain);
    out
}

/// Asks Windows scanning (WIA), the network (eSCL) and, if wanted, TWAIN at the same time, each on its own
/// thread, and waits at most `ENUMERATE_ALL_TIMEOUT` for the slowest. One that fails or is too slow
/// just adds nothing; the rest are still shown.
fn gather_specs(include_twain: bool) -> Vec<DeviceSpec> {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::channel::<(u8, Vec<DeviceSpec>)>();
    let mut expected = 2;

    let t = tx.clone();
    std::thread::spawn(move || {
        scan_wia::ensure_com_initialized();
        let mut found = Vec::new();
        for prog_id in ["WIA.DeviceManager", "WIA.DeviceManager2"] {
            match scan_wia::get_devices(prog_id) {
                Ok(infos) if !infos.is_empty() => {
                    found = infos.into_iter().map(|i| DeviceSpec::Wia { device_id: i.device_id, name: i.name, prog_id: prog_id.to_string() }).collect();
                    break;
                }
                Ok(_) => {}
                Err(e) => println!("[scanner] WIA enumeration failed for {prog_id}: {e}"),
            }
        }
        let _ = t.send((0, found));
    });

    let t = tx.clone();
    std::thread::spawn(move || {
        let found = match scan_escl::discover_devices() {
            Ok(infos) => infos.into_iter().map(|i| DeviceSpec::Escl { name: i.name, url: i.url }).collect(),
            Err(e) => {
                println!("[scanner] eSCL discovery failed: {e}");
                Vec::new()
            }
        };
        let _ = t.send((1, found));
    });

    if include_twain {
        expected += 1;
        let t = tx.clone();
        std::thread::spawn(move || {
            let found = match scan_twain::enumerate_sources() {
                Ok(sources) => sources.into_iter().map(|s| DeviceSpec::Twain { name: s.name }).collect(),
                Err(e) => {
                    println!("[scanner] TWAIN enumeration failed: {e}");
                    Vec::new()
                }
            };
            let _ = t.send((2, found));
        });
    }
    drop(tx);

    let deadline = std::time::Instant::now() + ENUMERATE_ALL_TIMEOUT;
    let mut lists: [Vec<DeviceSpec>; 3] = Default::default();
    for _ in 0..expected {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(left) {
            Ok((which, found)) => lists[which as usize] = found,
            Err(_) => {
                println!("[scanner] a scanner search took longer than {} s; showing what was found", ENUMERATE_ALL_TIMEOUT.as_secs());
                break;
            }
        }
    }
    let [wia, escl, twain] = lists;
    merge_specs(wia, escl, twain)
}

/// Looks for scanners every way at once and remembers the list (see `ALL_CACHE`).
pub fn enumerate_all(include_twain: bool) -> Vec<Box<dyn ScannerDevice>> {
    let specs = gather_specs(include_twain);
    let devices = specs.iter().map(DeviceSpec::build).collect();
    *ALL_CACHE.lock().unwrap() = Some(specs);
    devices
}

/// What is said when a feeder batch fails part of the way through.
pub(crate) fn stopped_after(count: usize, error: &str) -> String {
    let (pages, kept) = if count == 1 { ("1 page".to_string(), "That page is kept.") } else { (format!("{count} pages"), "Those pages are kept.") };
    format!("The scan failed after {pages}: {error} {kept}")
}

// ============================================================================
// ScannerDevice trait
// ============================================================================

/// Scanner device trait - protocol-agnostic interface matching C# IScannerDevice.
pub trait ScannerDevice: Send + Sync {
    /// Device display name.
    fn name(&self) -> &str;
    /// Protocol string: "WIA1" | "WIA2" | "TWAIN" | "eSCL"
    fn protocol_name(&self) -> &str;
    /// Whether the device is available.
    fn is_available(&self) -> bool;
    /// Test connectivity without scanning.
    fn test_connection(&self) -> Result<(bool, String), String>;
    /// Get supported DPI values.
    fn get_supported_dpi(&self) -> Result<Vec<i32>, String>;
    /// Scan a single page and return raw image bytes.
    fn scan_page(&self, options: &ScanOptions) -> Result<ScannedPage, String>;

    /// Whether an error after at least one page only means the feeder has run out. A driver whose
    /// words for that are not known (TWAIN) has every such error taken as the end.
    fn is_feeder_end(&self, _error: &str) -> bool {
        true
    }

    /// Scans pages from the feeder until it is empty, `max_pages` are done or `cancel` is set,
    /// handing each page to `on_page`; returns how many were scanned. An error before the first
    /// page is an error; after it, the feeder running out (which a device reports as an error)
    /// is the end, and anything else is a failure that says how many pages were kept.
    /// Devices that can do this in one job override it.
    fn scan_pages(&self, options: &ScanOptions, max_pages: usize, cancel: &std::sync::atomic::AtomicBool, on_page: &mut dyn FnMut(ScannedPage)) -> Result<usize, String> {
        let mut count = 0;
        while count < max_pages && !cancel.load(std::sync::atomic::Ordering::SeqCst) {
            match self.scan_page(options) {
                Ok(page) => {
                    on_page(page);
                    count += 1;
                }
                Err(e) if count == 0 => return Err(e),
                Err(e) if self.is_feeder_end(&e) => break,
                Err(e) => return Err(stopped_after(count, &e)),
            }
        }
        Ok(count)
    }
}

// ============================================================================
// WIA scanner implementation
// ============================================================================

/// WIA scanner implementation matching C# Wia2Scanner.
struct WiaScanner {
    device_id: String,
    name: String,
    prog_id: String,
}

impl WiaScanner {
    fn new(device_id: String, name: String, prog_id: &str) -> Self {
        Self {
            device_id,
            name,
            prog_id: prog_id.to_string(),
        }
    }
}

impl ScannerDevice for WiaScanner {
    fn is_feeder_end(&self, error: &str) -> bool {
        error == scan_wia::FEEDER_EMPTY
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn protocol_name(&self) -> &str {
        if self.prog_id == "WIA.DeviceManager2" {
            "WIA2"
        } else {
            "WIA1"
        }
    }

    fn is_available(&self) -> bool {
        true
    }

    fn test_connection(&self) -> Result<(bool, String), String> {
        // Real Connect()-based test - `scan_wia::test_connection` already
        // existed and did the real COM `Connect()` call, it just wasn't
        // wired to this trait method (a real, found-not-guessed gap: the
        // stub below claimed "not yet fully implemented" while the real
        // implementation sat unused one file over).
        scan_wia::test_connection(&self.prog_id, &self.device_id)
    }

    fn get_supported_dpi(&self) -> Result<Vec<i32>, String> {
        // The scanner's own list/range (WIA_IPS_XRES); the usual values if
        // it can't be asked (busy, offline, a driver without the property).
        scan_wia::ensure_com_initialized();
        match scan_wia::supported_dpi(&self.prog_id, &self.device_id) {
            Ok(dpis) => Ok(dpis),
            Err(e) => {
                scanmaster_core::logging::log_warn("Scan", &format!("WIA resolution query failed, using defaults: {e}"));
                Ok(wia_consts::FALLBACK_DPI.to_vec())
            }
        }
    }

    fn scan_page(&self, options: &ScanOptions) -> Result<ScannedPage, String> {
        // Use WIA scan via COM interop
        let result = scan_wia::scan_page(
            &self.prog_id,
            &self.device_id,
            options.dpi,
            options.wia_data_type(),
            options.brightness,
            options.contrast,
            options.source == ScanSource::Feeder,
            options.duplex,
        )?;

        Ok(ScannedPage {
            image_bytes: result.image_bytes,
            ocr_text: String::new(), // OCR done separately if needed
        })
    }
}

// ============================================================================
// eSCL scanner implementation
// ============================================================================

/// eSCL (AirPrint Scan) scanner implementation.
pub(crate) struct EsclScanner {
    name: String,
    base_url: String,
}

impl EsclScanner {
    /// `pub(crate)` so `dialogs::scanner_diagnostics` can wrap a real
    /// mDNS/subnet-discovered or saved-scanner base URL into a real
    /// `ScannerDevice` for its Test/Save actions, the same way local PnP
    /// discovery already does via `get_devices`.
    pub(crate) fn new(name: String, url: String) -> Self {
        Self { name, base_url: url }
    }
}

impl ScannerDevice for EsclScanner {
    fn name(&self) -> &str {
        &self.name
    }

    fn protocol_name(&self) -> &str {
        "eSCL"
    }

    fn is_available(&self) -> bool {
        true
    }

    fn test_connection(&self) -> Result<(bool, String), String> {
        match scan_escl::test_connection(&self.base_url) {
            Ok((ok, msg)) => Ok((ok, msg)),
            Err(e) => Err(e),
        }
    }

    fn get_supported_dpi(&self) -> Result<Vec<i32>, String> {
        match scan_escl::get_capabilities(&self.base_url) {
            Ok(caps) => Ok(caps.resolutions),
            Err(_) => Ok(vec![300, 600]), // Fallback
        }
    }

    fn scan_page(&self, options: &ScanOptions) -> Result<ScannedPage, String> {
        // Map our ColorMode to eSCL format
        let color_mode = match options.color_mode {
            ColorMode::Bw => "BlackAndWhite1",
            ColorMode::Grayscale => "Grayscale8",
            ColorMode::Color => "RGB24",
        };

        let escl_options = scan_escl::EsclScanOptions {
            dpi: options.dpi,
            color_mode: color_mode.to_string(),
            source: if options.source == ScanSource::Feeder { "Feeder".to_string() } else { "Platen".to_string() },
            duplex: options.duplex && options.source == ScanSource::Feeder,
        };

        let result = scan_escl::scan_page(&self.base_url, &escl_options)?;

        Ok(ScannedPage {
            image_bytes: result.image_bytes,
            ocr_text: String::new(), // OCR done separately if needed
        })
    }

    /// From the feeder, one job takes every sheet and hands the pages out one after another until
    /// the scanner says there are no more; a job per page would lose the sheets after the first.
    fn scan_pages(&self, options: &ScanOptions, max_pages: usize, cancel: &std::sync::atomic::AtomicBool, on_page: &mut dyn FnMut(ScannedPage)) -> Result<usize, String> {
        if options.source != ScanSource::Feeder {
            let page = self.scan_page(options)?;
            on_page(page);
            return Ok(1);
        }
        let escl_options = scan_escl::EsclScanOptions {
            dpi: options.dpi,
            color_mode: match options.color_mode {
                ColorMode::Bw => "BlackAndWhite1",
                ColorMode::Grayscale => "Grayscale8",
                ColorMode::Color => "RGB24",
            }
            .to_string(),
            source: "Feeder".to_string(),
            duplex: options.duplex,
        };
        scan_escl::scan_job_pages(&self.base_url, &escl_options, max_pages, cancel, &mut |bytes| {
            on_page(ScannedPage { image_bytes: bytes, ocr_text: String::new() })
        })
    }
}

// ============================================================================
// TWAIN scanner implementation (DTWAIN-backed)
// ============================================================================

/// Enumerates installed TWAIN Data Sources via DTWAIN. Mirrors the C#
/// `TwainScanner.GetDevices` + `EnsureDsm` + `RunOnStaWithPump` shape, but
/// routes through the dedicated STA worker thread in `scan_twain.rs` (the
/// worker is what owns the DTWAIN session + pumps Win32 messages).
fn get_twain_devices() -> Vec<Box<dyn ScannerDevice>> {
    match scan_twain::enumerate_sources() {
        Ok(sources) => sources
            .into_iter()
            .map(|info| {
                Box::new(TwainScanner::new(info.name)) as Box<dyn ScannerDevice>
            })
            .collect(),
        Err(e) => {
            println!("[scanner] TWAIN enumeration failed: {e}");
            Vec::new()
        }
    }
}

/// TWAIN scanner - DTWAIN-backed equivalent of C# `TwainScanner`.
/// Each method delegates to the worker thread in `scan_twain.rs` (per
/// C# `RunOnStaWithPump`).
struct TwainScanner {
    name: String,
}

impl TwainScanner {
    fn new(name: String) -> Self {
        Self { name }
    }
}

impl ScannerDevice for TwainScanner {
    fn name(&self) -> &str {
        &self.name
    }

    fn protocol_name(&self) -> &str {
        "TWAIN"
    }

    fn is_available(&self) -> bool {
        true
    }

    fn test_connection(&self) -> Result<(bool, String), String> {
        scan_twain::test_connection(&self.name)
    }

    fn get_supported_dpi(&self) -> Result<Vec<i32>, String> {
        scan_twain::get_supported_dpi(&self.name)
    }

    fn scan_page(&self, options: &ScanOptions) -> Result<ScannedPage, String> {
        let image_bytes = scan_twain::scan_page(&self.name, options)?;
        Ok(ScannedPage {
            image_bytes,
            ocr_text: String::new(), // OCR done separately if needed
        })
    }
}

#[cfg(test)]
mod live_scan_tests {
    use super::*;

    /// Scans one real page from the first WIA device. Needs a scanner, so it
    /// only runs on request: `cargo test --release live_wia_scan -- --ignored`.
    #[test]
    #[ignore]
    fn live_wia_scan() {
        crate::scan_wia::ensure_com_initialized();
        let devices = get_devices(ScannerProtocol::WiaDefault);
        let dev = devices.first().expect("no WIA scanner found");
        println!("scanning with {}", dev.name());
        let options = ScanOptions { dpi: 150, color_mode: ColorMode::Grayscale, ..Default::default() };
        let page = dev.scan_page(&options).expect("WIA scan failed");
        println!("got {} bytes, PNG header: {:?}", page.image_bytes.len(), &page.image_bytes[..8.min(page.image_bytes.len())]);
        assert!(page.image_bytes.starts_with(&[0x89, b'P', b'N', b'G']), "expected a PNG image");
        std::fs::write(std::env::temp_dir().join("scanmaster_live_wia.png"), &page.image_bytes).unwrap();
    }

    /// The first WIA scanner's resolutions: `cargo test --release live_wia_dpi -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_wia_dpi() {
        crate::scan_wia::ensure_com_initialized();
        let devices = get_devices(ScannerProtocol::WiaDefault);
        let dev = devices.first().expect("no WIA scanner found");
        println!("{}: {:?}", dev.name(), dev.get_supported_dpi());
    }

    /// Two pages and then an error: an empty WIA feeder is the end, anything else is a failure.
    #[test]
    fn a_batch_that_fails_part_of_the_way_is_not_called_complete() {
        struct Feeder(std::sync::atomic::AtomicUsize, &'static str);
        impl ScannerDevice for Feeder {
            fn name(&self) -> &str { "test" }
            fn protocol_name(&self) -> &str { "test" }
            fn is_available(&self) -> bool { true }
            fn test_connection(&self) -> Result<(bool, String), String> { Ok((true, String::new())) }
            fn get_supported_dpi(&self) -> Result<Vec<i32>, String> { Ok(Vec::new()) }
            fn is_feeder_end(&self, error: &str) -> bool { error == scan_wia::FEEDER_EMPTY }
            fn scan_page(&self, _: &ScanOptions) -> Result<ScannedPage, String> {
                if self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                    Ok(ScannedPage { image_bytes: vec![1], ocr_text: String::new() })
                } else {
                    Err(self.1.to_string())
                }
            }
        }
        let run = |error| Feeder(Default::default(), error).scan_pages(&ScanOptions::default(), 10, &Default::default(), &mut |_| {});
        assert_eq!(run(scan_wia::FEEDER_EMPTY), Ok(2));
        let jam = scan_wia::error_words(0x8021_0002).unwrap();
        assert_eq!(run(jam), Err(format!("The scan failed after 2 pages: {jam} Those pages are kept.")));
    }

    #[test]
    fn wia_resolution_range_offers_the_usual_values_on_it() {
        use crate::scan_wia::dpis_in_range;
        assert_eq!(dpis_in_range(75, 600, 1), vec![75, 100, 150, 200, 240, 300, 400, 600]);
        assert_eq!(dpis_in_range(100, 1200, 100), vec![100, 200, 300, 400, 600, 1200]);
        assert_eq!(dpis_in_range(150, 600, 150), vec![150, 300, 600]);
        assert_eq!(dpis_in_range(50, 90, 20), vec![50, 90], "no usual value on the range: its ends");
        assert_eq!(dpis_in_range(300, 300, 0), vec![300]);
    }
}

#[cfg(test)]
mod live_escl_tests {
    use super::*;

    /// Every way at once, with and without TWAIN: `cargo test live_all_scanners -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_all_scanners() {
        for twain in [false, true] {
            let started = std::time::Instant::now();
            let devices = enumerate_all(twain);
            let entries: Vec<(String, String)> = devices.iter().map(|d| (d.name().to_string(), d.protocol_name().to_string())).collect();
            println!("twain={twain}: {} scanner(s) in {:?}", entries.len(), started.elapsed());
            for l in display_labels(&entries) {
                println!("  {l}");
            }
        }
    }

    /// Lists eSCL scanners and their URLs (no scan). Run on request.
    #[test]
    #[ignore]
    fn live_escl_list() {
        for d in get_devices(ScannerProtocol::Escl) {
            println!("eSCL device: {} -> {:?}", d.name(), d.test_connection());
        }
    }
}

/// How a scanner is reached, in words ("Windows scanning, WIA"), from `ScannerDevice::protocol_name`.
pub fn interface_words(protocol: &str) -> &'static str {
    match protocol {
        "WIA1" | "WIA2" => "Windows scanning, WIA",
        "TWAIN" => "the maker's driver, TWAIN",
        "eSCL" => "over the network, eSCL",
        _ => "unknown interface",
    }
}

/// The name Windows gives a device with a number added ("EPSON ET-2800 Series #3") when it has seen the model
/// before. `None` when the name has no such number.
fn without_windows_number(name: &str) -> Option<&str> {
    let (base, tail) = name.rsplit_once(" #")?;
    (!base.trim().is_empty() && !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit())).then_some(base.trim_end())
}

/// What to show for each scanner in the list, from (name, protocol). A lone scanner loses Windows' "#3"; two
/// scanners of one model keep their numbers so they can be told apart. Every row says how it is reached.
pub fn display_labels(entries: &[(String, String)]) -> Vec<String> {
    let base = |n: &str| without_windows_number(n).unwrap_or(n).to_string();
    let is_wia = |p: &str| p == "WIA1" || p == "WIA2";
    // Only worth saying which is better when the list offers a choice of ways.
    let mixed = entries.iter().any(|(_, p)| is_wia(p)) && entries.iter().any(|(_, p)| !is_wia(p));
    entries
        .iter()
        .map(|(name, protocol)| {
            let b = base(name);
            let shared = entries.iter().filter(|(o, p)| p == protocol && base(o) == b).count() > 1;
            let shown = if shared { name.clone() } else { b };
            if mixed && is_wia(protocol) {
                format!("{shown} [recommended ({})]", interface_words(protocol))
            } else {
                format!("{shown} [{}]", interface_words(protocol))
            }
        })
        .collect()
}

#[cfg(test)]
mod label_tests {
    use super::*;
    fn e(n: &str, p: &str) -> (String, String) {
        (n.to_string(), p.to_string())
    }

    #[test]
    fn a_lone_scanner_loses_the_windows_number() {
        assert_eq!(display_labels(&[e("EPSON ET-2800 Series #3", "WIA1")]), vec!["EPSON ET-2800 Series [Windows scanning, WIA]"]);
    }

    #[test]
    fn two_scanners_of_one_model_keep_their_numbers() {
        let l = display_labels(&[e("Canon LiDE 300", "WIA1"), e("Canon LiDE 300 #2", "WIA1")]);
        assert_eq!(l, vec!["Canon LiDE 300 [Windows scanning, WIA]", "Canon LiDE 300 #2 [Windows scanning, WIA]"]);
    }

    fn spec(kind: &str, name: &str) -> DeviceSpec {
        match kind {
            "wia" => DeviceSpec::Wia { device_id: format!("id-{name}"), name: name.to_string(), prog_id: "WIA.DeviceManager".to_string() },
            "escl" => DeviceSpec::Escl { name: name.to_string(), url: format!("https://x/{name}") },
            _ => DeviceSpec::Twain { name: name.to_string() },
        }
    }

    fn names(v: &[DeviceSpec]) -> Vec<String> {
        v.iter().map(|d| format!("{}:{}", d.build().protocol_name(), d.name())).collect()
    }

    #[test]
    fn the_same_model_spelled_differently_has_one_key() {
        assert_eq!(model_key("Pantum M6550NW series[23E807]"), model_key("Pantum M6550NW series"));
        assert_eq!(model_key("EPSON ET-2800 Series #3"), model_key("Epson ET-2800 series (WSD)"));
        assert_ne!(model_key("Canon LiDE 300"), model_key("Canon LiDE 400"));
    }

    #[test]
    fn a_network_copy_of_a_wia_scanner_is_listed_once_and_wia_wins() {
        let m = merge_specs(vec![spec("wia", "Pantum M6550NW series")], vec![spec("escl", "Pantum M6550NW series[23E807]")], vec![]);
        assert_eq!(names(&m), vec!["WIA1:Pantum M6550NW series"]);
    }

    #[test]
    fn a_usb_scanner_is_never_hidden_and_a_second_network_one_is_kept() {
        // One USB scanner and a network scanner of the same model: Windows lists the USB one; the network one
        // is a second device, so after one pairing the extra eSCL entry still shows.
        let m = merge_specs(
            vec![spec("wia", "Canon LiDE 300")],
            vec![spec("escl", "Canon LiDE 300[AA11]"), spec("escl", "Canon LiDE 300[BB22]")],
            vec![],
        );
        assert_eq!(names(&m), vec!["WIA1:Canon LiDE 300", "eSCL:Canon LiDE 300[BB22]"]);
        // Nothing found by WIA: the network entry is all there is, and it stays.
        let m = merge_specs(vec![], vec![spec("escl", "HP ScanJet")], vec![spec("twain", "HP ScanJet")]);
        assert_eq!(names(&m), vec!["eSCL:HP ScanJet", "TWAIN:HP ScanJet"]);
    }

    #[test]
    fn the_better_route_is_marked_only_when_there_is_a_choice() {
        let l = display_labels(&[e("Brother DS-640", "WIA1"), e("Brother DS-640", "TWAIN")]);
        assert_eq!(l, vec!["Brother DS-640 [recommended (Windows scanning, WIA)]", "Brother DS-640 [the maker's driver, TWAIN]"]);
        assert_eq!(display_labels(&[e("Brother DS-640", "WIA1")]), vec!["Brother DS-640 [Windows scanning, WIA]"]);
    }

    #[test]
    fn names_without_a_number_and_other_interfaces() {
        assert_eq!(display_labels(&[e("Brother DS-640", "TWAIN"), e("HP #1 Scanner", "eSCL")]), vec!["Brother DS-640 [the maker's driver, TWAIN]", "HP #1 Scanner [over the network, eSCL]"]);
    }
}
