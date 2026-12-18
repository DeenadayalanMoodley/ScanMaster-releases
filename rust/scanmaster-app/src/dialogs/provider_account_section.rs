//! The "Account and limits" section of Preferences' Cloud OCR and AI pages:
//! what the provider reports about the account (credits, usage, prices),
//! Buy credits (the provider's billing page), the price list, and the
//! per-minute limit with a Speed slider choosing how much of it to use
//! (see `provider_rate`).
//!
//! Both pages have the same controls at fixed offsets from a base ID; the
//! Cloud OCR page has its own provider list, the AI page follows the page's
//! Provider box. Limits and speeds edited here are kept per provider until
//! OK saves them.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, PostMessageW, SendMessageW, WS_TABSTOP};

use super::framework;
use crate::provider_account::{self, Credentials, ProviderInfo};
use crate::provider_rate::{self, Setting};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Section {
    CloudOcr,
    Ai,
}

pub(crate) const CLOUD_BASE: i32 = 4974;
pub(crate) const AI_BASE: i32 = 4990;

// Offsets from the base.
const HEADING: i32 = 0;
const PROVIDER: i32 = 1;
const CHECK: i32 = 2;
const BUY: i32 = 3;
const PRICES: i32 = 4;
const INFO: i32 = 5;
const LIMIT_LABEL: i32 = 6;
const LIMIT: i32 = 7;
const UNIT: i32 = 8;
const SPEED_LABEL: i32 = 9;
const SPEED: i32 = 10;
const SPEED_VALUE: i32 = 11;
const TEST: i32 = 12;
/// The label of the account details box (IDs outside the sections' ranges, listed with each page in preferences.rs).
pub(crate) const INFO_LABEL_CLOUD: i32 = 5110;
pub(crate) const INFO_LABEL_AI: i32 = 5111;
/// Number of IDs a section uses.
pub(crate) const ID_COUNT: i32 = 13;

/// Posted when a background check or connection test finishes.
pub(crate) const WM_ACCOUNT_CHECKED: u32 = 0x8032;
/// Posted when a model's price has been looked up.
pub(crate) const WM_MODEL_PRICE: u32 = 0x8033;

const TBM_GETPOS: u32 = 0x0400;
const TBM_SETPOS: u32 = 0x0405;
const TBM_SETRANGEMIN: u32 = 0x0407;
const TBM_SETRANGEMAX: u32 = 0x0408;
const TBM_SETTICFREQ: u32 = 0x0414;
const TBM_SETPAGESIZE: u32 = 0x0415;
const TBM_SETLINESIZE: u32 = 0x0417;

static PENDING: std::sync::Mutex<Option<(Section, String, Result<Vec<String>, String>)>> = std::sync::Mutex::new(None);
/// A looked-up price: (lookup number, provider, model, line).
static PENDING_PRICE: std::sync::Mutex<Option<(u64, String, String, String)>> = std::sync::Mutex::new(None);
static PRICE_LOOKUP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

thread_local! {
    /// Limit and speed per provider id, as edited (saved on OK).
    static EDITED: RefCell<HashMap<String, Setting>> = RefCell::new(HashMap::new());
    /// The provider id each section is showing.
    static SHOWN: RefCell<[String; 2]> = RefCell::new([String::new(), String::new()]);
    /// The last check's lines per provider id, shown above the facts.
    static RESULTS: RefCell<HashMap<String, Vec<String>>> = RefCell::new(HashMap::new());
    /// The AI page's model price: (provider, model, line).
    static MODEL_PRICE: RefCell<Option<(String, String, String)>> = const { RefCell::new(None) };
}

fn base(section: Section) -> i32 {
    match section {
        Section::CloudOcr => CLOUD_BASE,
        Section::Ai => AI_BASE,
    }
}

fn slot(section: Section) -> usize {
    section as usize
}

/// The section an ID belongs to, and its offset.
fn locate(id: i32) -> Option<(Section, i32)> {
    if (CLOUD_BASE..CLOUD_BASE + ID_COUNT).contains(&id) {
        Some((Section::CloudOcr, id - CLOUD_BASE))
    } else if (AI_BASE..AI_BASE + ID_COUNT).contains(&id) {
        Some((Section::Ai, id - AI_BASE))
    } else {
        None
    }
}

/// Creates a section's controls with their top at `y`. Returns the bottom.
pub(crate) fn create(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, section: Section, x: i32, y: i32) -> i32 {
    let b = base(section);
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let edit_class = framework::to_wide("EDIT");
    let combo_class = framework::to_wide("COMBOBOX");
    let trackbar_class = framework::to_wide("msctls_trackbar32");
    match section {
        Section::CloudOcr => {
            framework::control(hwnd, instance, &static_class, "&Account and limits for:", 0, x, y + 2, 140, 18, b + HEADING);
            let combo = framework::control(hwnd, instance, &combo_class, "", WS_TABSTOP.0 | 0x0003, x + 145, y, 120, 200, b + PROVIDER);
            for info in &provider_account::CLOUD_OCR {
                let w = framework::to_wide(info.name);
                unsafe {
                    SendMessageW(combo, 0x0143 /* CB_ADDSTRING */, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
                    SendMessageW(combo, 0x014E /* CB_SETCURSEL */, Some(WPARAM(0)), Some(LPARAM(0)));
                }
            }
        }
        Section::Ai => {
            framework::control(hwnd, instance, &static_class, "Account and limits for the selected provider:", 0, x, y + 2, 300, 18, b + HEADING);
        }
    }
    let y = y + 26;
    framework::control(hwnd, instance, &button_class, "&Check account", framework::PUSHBUTTON_STYLE, x, y, 110, 24, b + CHECK);
    framework::control(hwnd, instance, &button_class, "&Buy credits…", framework::PUSHBUTTON_STYLE, x + 116, y, 100, 24, b + BUY);
    framework::control(hwnd, instance, &button_class, "Price l&ist…", framework::PUSHBUTTON_STYLE, x + 222, y, 90, 24, b + PRICES);
    framework::control(hwnd, instance, &button_class, "Test co&nnection", framework::PUSHBUTTON_STYLE, x + 318, y, 130, 24, b + TEST);
    let y = y + 30;
    // The label is what a screen reader names the box by; it comes just before it.
    framework::control(hwnd, instance, &static_class, "Account &details:", 0, x, y, 470, 16, if section == Section::Ai { INFO_LABEL_AI } else { INFO_LABEL_CLOUD });
    framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_READONLY_STYLE, x, y + 16, 470, 76, b + INFO);
    let y = y + 100;
    framework::control(hwnd, instance, &static_class, "Limi&t per minute:", 0, x, y + 3, 100, 18, b + LIMIT_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE | 0x2000 /* ES_NUMBER */, x + 105, y, 60, 22, b + LIMIT);
    framework::control(hwnd, instance, &static_class, "", 0, x + 172, y + 3, 290, 18, b + UNIT);
    let y = y + 30;
    framework::control(hwnd, instance, &static_class, "&Speed:", 0, x, y + 3, 50, 18, b + SPEED_LABEL);
    let slider = framework::control(hwnd, instance, &trackbar_class, "", WS_TABSTOP.0 | 0x0001 /* TBS_AUTOTICKS */, x + 55, y, 200, 26, b + SPEED);
    unsafe {
        SendMessageW(slider, TBM_SETRANGEMIN, Some(WPARAM(0)), Some(LPARAM(10)));
        SendMessageW(slider, TBM_SETRANGEMAX, Some(WPARAM(1)), Some(LPARAM(100)));
        SendMessageW(slider, TBM_SETTICFREQ, Some(WPARAM(10)), Some(LPARAM(0)));
        SendMessageW(slider, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(100)));
    }
    super::slider_keys::install(slider);
    framework::control(hwnd, instance, &static_class, "", 0, x + 262, y + 4, 230, 18, b + SPEED_VALUE);
    y + 28
}

/// Every control ID of a section (for the page lists).
pub(crate) fn ids(section: Section) -> impl Iterator<Item = i32> {
    let b = base(section);
    (0..ID_COUNT).filter(move |o| !(section == Section::Ai && *o == PROVIDER)).map(move |o| b + o)
}

fn item(hwnd: HWND, id: i32) -> Option<HWND> {
    unsafe { GetDlgItem(Some(hwnd), id).ok() }
}

fn get_text(hwnd: HWND, id: i32) -> String {
    item(hwnd, id).map(framework::get_control_text).unwrap_or_default()
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    if let Some(h) = item(hwnd, id) {
        framework::set_control_text(h, text);
    }
}

fn cloud_info(hwnd: HWND) -> &'static ProviderInfo {
    let sel = item(hwnd, CLOUD_BASE + PROVIDER).map_or(0, |c| unsafe { SendMessageW(c, 0x0147 /* CB_GETCURSEL */, None, None).0 });
    &provider_account::CLOUD_OCR[sel.clamp(0, 2) as usize]
}

fn info_for(hwnd: HWND, section: Section, ai_key: &str) -> ProviderInfo {
    match section {
        Section::CloudOcr => {
            let i = cloud_info(hwnd);
            ProviderInfo { id: i.id, name: i.name, billing_url: i.billing_url, pricing_url: i.pricing_url, prices: i.prices, reports: i.reports }
        }
        Section::Ai => provider_account::ai_info(ai_key),
    }
}

/// Fills the edited limits and speeds from the saved settings (dialog open).
pub(crate) fn load(hwnd: HWND, ai_key: &str) {
    EDITED.with(|e| e.borrow_mut().clear());
    SHOWN.with(|s| *s.borrow_mut() = [String::new(), String::new()]);
    show(hwnd, Section::CloudOcr, ai_key);
    show(hwnd, Section::Ai, ai_key);
}

fn setting(id: &str) -> Setting {
    EDITED.with(|e| e.borrow().get(id).copied()).unwrap_or_else(|| provider_rate::get(id))
}

/// Keeps what's in the section's fields for the provider it shows.
fn stash(hwnd: HWND, section: Section) {
    let id = SHOWN.with(|s| s.borrow()[slot(section)].clone());
    if id.is_empty() {
        return;
    }
    let b = base(section);
    let limit = get_text(hwnd, b + LIMIT).trim().parse::<u32>().unwrap_or(0);
    let percent = item(hwnd, b + SPEED).map_or(100, |s| unsafe { SendMessageW(s, TBM_GETPOS, None, None).0 as u32 });
    EDITED.with(|e| e.borrow_mut().insert(id, Setting { limit, percent }));
}

/// Shows the provider now selected (after a provider change, or on open).
pub(crate) fn show(hwnd: HWND, section: Section, ai_key: &str) {
    stash(hwnd, section);
    let info = info_for(hwnd, section, ai_key);
    SHOWN.with(|s| s.borrow_mut()[slot(section)] = info.id.to_string());
    let b = base(section);
    let local = info.billing_url.is_empty();
    for o in [BUY, PRICES, LIMIT, SPEED] {
        if let Some(h) = item(hwnd, b + o) {
            framework::enable_control(h, !local);
        }
    }
    let s = setting(info.id);
    set_text(hwnd, b + LIMIT, &if s.limit > 0 { s.limit.to_string() } else { String::new() });
    if let Some(slider) = item(hwnd, b + SPEED) {
        unsafe {
            SendMessageW(slider, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(s.percent.clamp(10, 100) as isize)));
        }
    }
    show_info(hwnd, section, &info);
    update_speed_label(hwnd, section);
}

fn show_info(hwnd: HWND, section: Section, info: &ProviderInfo) {
    let mut lines = RESULTS.with(|r| r.borrow().get(info.id).cloned()).unwrap_or_default();
    if section == Section::Ai {
        if let Some((_, _, line)) = MODEL_PRICE.with(|m| m.borrow().clone()).filter(|(p, _, _)| p == info.id) {
            lines.push(format!("Price: {line}"));
        }
    }
    lines.push(info.reports.to_string());
    lines.push(format!("Prices: {}", info.prices));
    set_text(hwnd, base(section) + INFO, &lines.join("\r\n"));
}

/// "Pages a minute" line beside the limit, and the speed's meaning.
fn update_speed_label(hwnd: HWND, section: Section) {
    let b = base(section);
    let id = SHOWN.with(|s| s.borrow()[slot(section)].clone());
    let unit = provider_rate::unit(&id);
    let limit = get_text(hwnd, b + LIMIT).trim().parse::<u32>().unwrap_or(0);
    let percent = item(hwnd, b + SPEED).map_or(100, |s| unsafe { SendMessageW(s, TBM_GETPOS, None, None).0 as u32 });
    set_text(
        hwnd,
        b + UNIT,
        &if limit > 0 { format!("{unit} a minute") } else { format!("{unit} a minute (not known yet: no pacing)") },
    );
    let text = match (Setting { limit, percent }).allowance() {
        Some(n) => format!("{percent}%: up to {n} of {limit} {unit} a minute"),
        None => format!("{percent}% of the limit"),
    };
    set_text(hwnd, b + SPEED_VALUE, &text);
}

/// Saves every provider's limit and speed (OK).
pub(crate) fn save(hwnd: HWND, db: &crate::preferences_db::PreferencesDb) {
    stash(hwnd, Section::CloudOcr);
    stash(hwnd, Section::Ai);
    for (id, s) in EDITED.with(|e| e.borrow().clone()) {
        provider_rate::set(db, &id, s);
    }
}

/// The credentials a check uses, read from the page's fields.
pub(crate) type CredentialsFn = dyn Fn(HWND, Section, &str) -> Credentials;

/// Handles a WM_COMMAND for a section's control; true if it was one.
pub(crate) fn on_command(hwnd: HWND, id: i32, code: u16, ai_key: &str, credentials: &CredentialsFn) -> bool {
    let Some((section, offset)) = locate(id) else { return false };
    let info = info_for(hwnd, section, ai_key);
    match offset {
        PROVIDER if code == 1 /* CBN_SELCHANGE */ => show(hwnd, section, ai_key),
        LIMIT if code == 0x0300 /* EN_CHANGE */ => update_speed_label(hwnd, section),
        BUY => provider_account::open_page(hwnd, info.billing_url),
        PRICES => provider_account::open_page(hwnd, info.pricing_url),
        CHECK | TEST => {
            let b = base(section);
            for o in [CHECK, TEST] {
                if let Some(button) = item(hwnd, b + o) {
                    framework::enable_control(button, false);
                }
            }
            let test = offset == TEST;
            set_text(
                hwnd,
                b + INFO,
                &if test { format!("Testing the connection to {}…", info.name) } else { format!("Checking the {} account…", info.name) },
            );
            let creds = credentials(hwnd, section, info.id);
            let provider = info.id.to_string();
            let hwnd_raw = hwnd.0 as usize;
            std::thread::spawn(move || {
                let result = match (section, test) {
                    (_, true) => provider_account::test_connection(section == Section::CloudOcr, &provider, &creds),
                    (Section::CloudOcr, false) => provider_account::check_cloud_ocr(&provider, &creds),
                    (Section::Ai, false) => provider_account::check_ai(&provider, &creds),
                };
                *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some((section, provider, result));
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_ACCOUNT_CHECKED, WPARAM(0), LPARAM(0));
                }
            });
        }
        _ => {}
    }
    true
}

/// The Speed slider moved (WM_HSCROLL from `slider`).
pub(crate) fn on_scroll(hwnd: HWND, slider: HWND) {
    for section in [Section::CloudOcr, Section::Ai] {
        if item(hwnd, base(section) + SPEED) == Some(slider) {
            // Keep to steps of 5 when dragged.
            let pos = unsafe { SendMessageW(slider, TBM_GETPOS, None, None).0 as i32 };
            let snapped = ((pos + 2) / 5 * 5).clamp(10, 100);
            if snapped != pos {
                unsafe {
                    SendMessageW(slider, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(snapped as isize)));
                }
            }
            update_speed_label(hwnd, section);
        }
    }
}

/// A background check finished: show its result above the facts.
pub(crate) fn on_checked(hwnd: HWND, ai_key: &str) {
    let Some((section, provider, result)) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let lines = match result {
        Ok(lines) => lines,
        Err(e) => vec![e],
    };
    RESULTS.with(|r| r.borrow_mut().insert(provider.clone(), lines));
    let b = base(section);
    for o in [CHECK, TEST] {
        if let Some(button) = item(hwnd, b + o) {
            framework::enable_control(button, true);
        }
    }
    // Only if the section still shows that provider.
    if SHOWN.with(|s| s.borrow()[slot(section)] == provider) {
        let info = info_for(hwnd, section, ai_key);
        show_info(hwnd, section, &info);
        framework::focus_control(hwnd, b + INFO);
    }
}

/// Looks up the price of the AI page's model (in the background) unless
/// it's the one already shown.
pub(crate) fn refresh_price(hwnd: HWND, ai_key: &str, model: &str) {
    let model = model.trim().to_string();
    if MODEL_PRICE.with(|m| m.borrow().as_ref().is_some_and(|(p, md, _)| p == ai_key && *md == model)) {
        return;
    }
    let lookup = PRICE_LOOKUP.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let line = if model.is_empty() { "Choose a model to see its price.".to_string() } else { format!("looking up the price of {model}…") };
    MODEL_PRICE.with(|m| *m.borrow_mut() = Some((ai_key.to_string(), model.clone(), line)));
    show_info(hwnd, Section::Ai, &provider_account::ai_info(ai_key));
    if model.is_empty() {
        return;
    }
    let provider = ai_key.to_string();
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let line = provider_account::model_price(&provider, &model);
        *PENDING_PRICE.lock().unwrap_or_else(|e| e.into_inner()) = Some((lookup, provider, model, line));
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_MODEL_PRICE, WPARAM(0), LPARAM(0));
        }
    });
}

/// A price lookup finished: show it if it's still the latest.
pub(crate) fn on_price(hwnd: HWND, ai_key: &str) {
    let Some((lookup, provider, model, line)) = PENDING_PRICE.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if lookup != PRICE_LOOKUP.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    MODEL_PRICE.with(|m| *m.borrow_mut() = Some((provider, model, line)));
    show_info(hwnd, Section::Ai, &provider_account::ai_info(ai_key));
}
