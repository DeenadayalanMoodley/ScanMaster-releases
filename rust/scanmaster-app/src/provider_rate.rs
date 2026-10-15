//! How fast ScanMaster sends work to each cloud provider.
//!
//! Each provider has a per-minute limit (pages for Mistral OCR, requests for
//! the rest) and a share of it the user chooses in Preferences (10% to 100%).
//! The limit is learned from the provider's own replies when it reports one
//! (Mistral's `x-ratelimit-limit-ocr-pages-minute`, OpenAI's
//! `x-ratelimit-limit-requests`, ...) or typed in Preferences. Before each
//! request, [`reserve`] either takes its share of the allowance or says how long to wait,
//! so that, over any minute, no more than that share is sent. No limit known means no pacing.
//!
//! Settings: `prefs.rate_limit.<id>` (the per-minute limit) and
//! `prefs.rate_percent.<id>` (the share, default 100).

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Rate ids for the Cloud OCR services; the AI providers use their own
/// `provider_keys` names.
pub const MISTRAL_OCR: &str = "mistral_ocr";
pub const MATHPIX: &str = "mathpix";
pub const DATALAB: &str = "datalab";

/// What the limit counts, for labels.
pub fn unit(id: &str) -> &'static str {
    if id == MISTRAL_OCR { "pages" } else { "requests" }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Setting {
    /// The provider's per-minute limit; 0 = not known.
    pub limit: u32,
    /// Share of it to use, 10..=100.
    pub percent: u32,
}

impl Setting {
    /// The per-minute allowance, or None when no limit is known.
    pub fn allowance(&self) -> Option<u32> {
        (self.limit > 0).then(|| ((u64::from(self.limit) * u64::from(self.percent.clamp(10, 100)) + 50) / 100).max(1) as u32)
    }
}

struct State {
    settings: HashMap<String, Setting>,
    loaded: bool,
    /// Work sent in the last minute: (when, units).
    sent: HashMap<String, VecDeque<(Instant, u32)>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(|| State { settings: HashMap::new(), loaded: false, sent: HashMap::new() });
    if !state.loaded {
        state.loaded = true;
        if let Some(db) = crate::preferences_db_for_dialogs() {
            for id in all_ids() {
                state.settings.insert(id.to_string(), read_setting(&db, id));
            }
        }
    }
    f(state)
}

fn all_ids() -> Vec<&'static str> {
    use scanmaster_core::ai::provider_keys::*;
    vec![MISTRAL_OCR, MATHPIX, DATALAB, OPENAI, ANTHROPIC, GEMINI, MISTRAL, OPENROUTER, OLLAMA, OLLAMA_CLOUD, HUGGINGFACE]
}

fn read_setting(db: &crate::preferences_db::PreferencesDb, id: &str) -> Setting {
    Setting {
        limit: db.get_setting_int(&format!("prefs.rate_limit.{id}"), 0).max(0) as u32,
        percent: db.get_setting_int(&format!("prefs.rate_percent.{id}"), 100).clamp(10, 100) as u32,
    }
}

/// The setting for a provider.
pub fn get(id: &str) -> Setting {
    with_state(|s| s.settings.get(id).copied().unwrap_or(Setting { limit: 0, percent: 100 }))
}

/// Saves a setting (Preferences' OK).
pub fn set(db: &crate::preferences_db::PreferencesDb, id: &str, setting: Setting) {
    let _ = db.set_setting_int(&format!("prefs.rate_limit.{id}"), setting.limit as i32);
    let _ = db.set_setting_int(&format!("prefs.rate_percent.{id}"), setting.percent.clamp(10, 100) as i32);
    with_state(|s| {
        s.settings.insert(id.to_string(), setting);
    });
}

/// Records a limit the provider reported in a reply, saving it if it changed.
pub fn learn(id: &str, limit: u32) {
    if limit == 0 {
        return;
    }
    let changed = with_state(|s| {
        let entry = s.settings.entry(id.to_string()).or_insert(Setting { limit: 0, percent: 100 });
        let changed = entry.limit != limit;
        entry.limit = limit;
        changed
    });
    if changed {
        if let Some(db) = crate::preferences_db_for_dialogs() {
            let _ = db.set_setting_int(&format!("prefs.rate_limit.{id}"), limit as i32);
        }
        scanmaster_core::logging::log_info("ProviderRate", &format!("{id} reports a limit of {limit} {} per minute", unit(id)));
    }
}

/// Reads the per-minute request or page limit a reply's headers report.
pub fn learn_from_headers(id: &str, headers: &ureq::http::HeaderMap) {
    // Only per-minute headers: OpenRouter's `x-ratelimit-limit` counts a
    // shorter window, and Gemini sends none.
    const NAMES: [&str; 4] = [
        "x-ratelimit-limit-ocr-pages-minute",
        "x-ratelimit-limit-req-minute",
        "anthropic-ratelimit-requests-limit",
        "x-ratelimit-limit-requests",
    ];
    let names: &[&str] = if id == MISTRAL_OCR { &NAMES[..1] } else { &NAMES[1..] };
    for name in names {
        if let Some(n) = headers.get(*name).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u32>().ok()) {
            if n > 0 {
                learn(id, n);
            }
            return;
        }
    }
}

/// Takes `units` of this provider's allowance if they fit now (`Ok`: send), counting them
/// as sent in the same step; otherwise says how long to wait and counts nothing (`Err`):
/// wait that long and ask again, since another caller may have used the room meanwhile.
/// Checking and counting are one step, so two tasks cannot both be told there is room.
pub fn reserve(id: &str, units: u32) -> Result<(), Duration> {
    let allowance = get(id).allowance();
    with_state(|s| {
        let sent = s.sent.entry(id.to_string()).or_default();
        let now = Instant::now();
        let wait = match allowance {
            Some(allowance) => wait_in_window(sent, allowance, units, now),
            None => Duration::ZERO,
        };
        if wait.is_zero() {
            sent.push_back((now, units));
            Ok(())
        } else {
            Err(wait)
        }
    })
}

const WINDOW: Duration = Duration::from_secs(60);

/// The sliding-window rule: drop what's over a minute old, then wait until
/// enough has aged out for `units` more to fit. Work bigger than the whole
/// allowance goes once the window is empty.
fn wait_in_window(sent: &mut VecDeque<(Instant, u32)>, allowance: u32, units: u32, now: Instant) -> Duration {
    while sent.front().is_some_and(|(t, _)| now.duration_since(*t) >= WINDOW) {
        sent.pop_front();
    }
    // Sums in 64 bits: a huge page count must not wrap around to "fits".
    let allowance = u64::from(allowance);
    let units = u64::from(units);
    let mut used: u64 = sent.iter().map(|(_, n)| u64::from(*n)).sum();
    if used + units <= allowance || sent.is_empty() {
        return Duration::ZERO;
    }
    for (t, n) in sent.iter() {
        used -= u64::from(*n);
        if used + units <= allowance || used == 0 {
            return (*t + WINDOW).saturating_duration_since(now) + Duration::from_millis(100);
        }
    }
    Duration::ZERO
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowance_is_the_chosen_share_of_the_limit() {
        assert_eq!(Setting { limit: 125, percent: 100 }.allowance(), Some(125));
        assert_eq!(Setting { limit: 125, percent: 50 }.allowance(), Some(63));
        assert_eq!(Setting { limit: 125, percent: 10 }.allowance(), Some(13));
        assert_eq!(Setting { limit: 3, percent: 10 }.allowance(), Some(1));
        assert_eq!(Setting { limit: 0, percent: 50 }.allowance(), None);
    }

    #[test]
    fn the_window_waits_until_enough_work_is_a_minute_old() {
        let start = Instant::now();
        let mut sent = VecDeque::new();
        assert_eq!(wait_in_window(&mut sent, 10, 4, start), Duration::ZERO);
        sent.push_back((start, 4));
        sent.push_back((start + Duration::from_secs(20), 4));
        let now = start + Duration::from_secs(30);
        assert_eq!(wait_in_window(&mut sent, 10, 2, now), Duration::ZERO, "8 + 2 fits in 10");
        // 8 + 4 doesn't: wait until the first 4 is a minute old (30 s more).
        let wait = wait_in_window(&mut sent, 10, 4, now);
        assert!(wait >= Duration::from_secs(30) && wait <= Duration::from_secs(31), "{wait:?}");
        // A minute after the first, it's gone.
        assert_eq!(wait_in_window(&mut sent, 10, 4, start + Duration::from_secs(61)), Duration::ZERO);
        assert_eq!(sent.len(), 1);
    }

    #[test]
    fn work_bigger_than_the_allowance_goes_when_the_window_is_empty() {
        let start = Instant::now();
        let mut sent = VecDeque::new();
        assert_eq!(wait_in_window(&mut sent, 50, 100, start), Duration::ZERO);
        sent.push_back((start, 100));
        let wait = wait_in_window(&mut sent, 50, 100, start + Duration::from_secs(10));
        assert!(wait >= Duration::from_secs(50), "{wait:?}");
    }

    /// Real bug this guards against: checking the room and counting the work were two separate
    /// steps, so several tasks could all be told there was room and send more than the allowance.
    #[test]
    fn many_tasks_asking_at_once_are_given_no_more_than_the_allowance() {
        let id = "test-concurrent-provider";
        learn(id, 10);
        let granted = std::sync::atomic::AtomicU32::new(0);
        std::thread::scope(|scope| {
            for _ in 0..40 {
                scope.spawn(|| {
                    if reserve(id, 1).is_ok() {
                        granted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                });
            }
        });
        assert_eq!(granted.load(std::sync::atomic::Ordering::SeqCst), 10);
        // The refusal says to wait, and counts nothing.
        assert!(reserve(id, 1).is_err());
    }

    #[test]
    fn a_huge_request_does_not_wrap_around_to_fit() {
        let start = Instant::now();
        let mut sent = VecDeque::new();
        sent.push_back((start, 5));
        let wait = wait_in_window(&mut sent, 10, u32::MAX, start + Duration::from_secs(1));
        assert!(!wait.is_zero(), "5 + u32::MAX units cannot fit in 10");
    }

    #[test]
    fn with_no_limit_known_everything_is_granted() {
        for _ in 0..100 {
            assert!(reserve("test-unlimited-provider", 50).is_ok());
        }
    }
}
