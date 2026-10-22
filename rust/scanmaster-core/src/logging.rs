//! Thread-safe rotating file logger - Rust port of
//! `legacy/ScanMaster.Core/Logging/AppLogger.cs`. Pure/portable (plain `std::fs`
//! file I/O + a background writer thread, no Windows-specific API), so
//! unlike most of this session's OS-touching modules this one lives in
//! `scanmaster-core` directly - the same reasoning `lexicon_data.rs`'s own
//! `std::fs::read_to_string` call already established: portable file I/O
//! isn't the kind of "OS-dependent" this project's core/app split is about.
//!
//! **One real, deliberate simplification, not a silent gap**: the C#
//! original's `Log(string message, params object?[] args)` uses
//! `string.Format`'s positional `{0}`/`{1}` templating; Rust's `format!`
//! macro already does the equivalent work at the CALL SITE (no need for a
//! logger-side templating engine), so every logging function here just
//! takes an already-formatted `&str` - callers write
//! `log_info("Import", &format!("Opened {path}"))` instead of
//! `AppLogger.Info("Import", "Opened {0}", path)`. Same real behavior
//! (formatted text lands in the log), different, more idiomatic mechanism.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    IoTrace = 0,
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
    Off = 5,
}

impl Level {
    /// Maps the persisted `prefs.log_level` tag to a `Level`, defaulting to
    /// `Info` for anything unrecognised - direct port of
    /// `AppLogger.LevelFromTag`.
    pub fn from_tag(tag: Option<&str>) -> Self {
        match tag {
            Some("off") => Level::Off,
            Some("debug") => Level::Debug,
            Some("iotrace") => Level::IoTrace,
            _ => Level::Info,
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Level::Debug => "DBG",
            Level::Info => "INF",
            Level::Warn => "WRN",
            Level::Error => "ERR",
            Level::IoTrace | Level::Off => "   ",
        }
    }
}

static MIN_LEVEL: AtomicU8 = AtomicU8::new(Level::Info as u8);
static SENDER: OnceLock<Mutex<Option<Sender<String>>>> = OnceLock::new();
static WRITER_HANDLE: OnceLock<Mutex<Option<std::thread::JoinHandle<()>>>> = OnceLock::new();

pub fn min_level() -> Level {
    match MIN_LEVEL.load(Ordering::Relaxed) {
        0 => Level::IoTrace,
        1 => Level::Debug,
        2 => Level::Info,
        3 => Level::Warn,
        4 => Level::Error,
        _ => Level::Off,
    }
}

pub fn set_min_level(level: Level) {
    MIN_LEVEL.store(level as u8, Ordering::Relaxed);
}

/// Call once at application start - direct port of `AppLogger.Initialize`.
/// Rotation: an existing `scanmaster.log` becomes `scanmaster.old`
/// (overwriting any previous one), then a fresh `scanmaster.log` is opened
/// for this session.
pub fn initialize(log_directory: &Path) {
    let _ = fs::create_dir_all(log_directory);
    let log_path = log_directory.join("scanmaster.log");
    let old_path = log_directory.join("scanmaster.old");

    if log_path.exists() {
        let _ = fs::remove_file(&old_path);
        let _ = fs::rename(&log_path, &old_path);
    }

    let file: Option<File> = OpenOptions::new().create(true).write(true).truncate(true).open(&log_path).ok();

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let handle = std::thread::Builder::new()
        .name("AppLogger".to_string())
        .spawn(move || writer_loop(rx, file))
        .expect("failed to start the AppLogger writer thread");

    *SENDER.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(tx);
    *WRITER_HANDLE.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(handle);

    let now = now_string();
    log_info("Logger", &format!("---- ScanMaster started  {now}  ----"));
}

/// Flushes the queue and closes the writer thread - direct port of
/// `AppLogger.Shutdown`.
pub fn shutdown() {
    let Some(sender_lock) = SENDER.get() else { return };
    log_info("Logger", "---- ScanMaster shutting down ----");

    // Dropping the Sender closes the channel, ending the writer thread's
    // receive loop - the Rust equivalent of `BlockingCollection.CompleteAdding`.
    *sender_lock.lock().unwrap() = None;

    if let Some(handle_lock) = WRITER_HANDLE.get() {
        if let Some(handle) = handle_lock.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

pub fn log_io_trace(category: &str, message: &str) {
    log(Level::IoTrace, category, None, message);
}
pub fn log_debug(category: &str, message: &str) {
    log(Level::Debug, category, None, message);
}
pub fn log_info(category: &str, message: &str) {
    log(Level::Info, category, None, message);
}
pub fn log_warn(category: &str, message: &str) {
    log(Level::Warn, category, None, message);
}
pub fn log_error(category: &str, message: &str) {
    log(Level::Error, category, None, message);
}

/// Logs an error with a real error chain (`.source()` walked to the root),
/// formatted the same way as the C# original's `InnerException` chain
/// (indented, with a `--- caused by ---` separator between links).
pub fn log_error_with(category: &str, err: &dyn std::error::Error, message: &str) {
    log(Level::Error, category, Some(err), message);
}
pub fn log_warn_with(category: &str, err: &dyn std::error::Error, message: &str) {
    log(Level::Warn, category, Some(err), message);
}

/// RAII scope that logs its own elapsed time on drop - direct port of
/// `AppLogger.TimeScope`. Skips starting the timer at all when the level
/// wouldn't pass the current filter.
pub struct TimeScope {
    category: String,
    label: String,
    level: Level,
    start: Option<Instant>,
}

pub fn time_scope(category: &str, label: &str, level: Level) -> TimeScope {
    let start = if level >= min_level() { Some(Instant::now()) } else { None };
    TimeScope { category: category.to_string(), label: label.to_string(), level, start }
}

impl Drop for TimeScope {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            let elapsed_ms = start.elapsed().as_millis();
            log(self.level, &self.category, None, &format!("{} took {}ms", self.label, elapsed_ms));
        }
    }
}

fn log(level: Level, category: &str, err: Option<&dyn std::error::Error>, message: &str) {
    if level < min_level() {
        return;
    }
    let Some(sender_lock) = SENDER.get() else { return };
    let guard = sender_lock.lock().unwrap();
    let Some(sender) = guard.as_ref() else { return };

    let line = format!("{}  {}  [{category}]  {message}", now_string(), level.tag());

    let full_line = match err {
        None => line,
        Some(e) => {
            let mut out = line;
            out.push('\n');
            let mut cur: Option<&dyn std::error::Error> = Some(e);
            let mut first = true;
            while let Some(this_err) = cur {
                if !first {
                    out.push_str("    --- caused by ---\n");
                }
                out.push_str(&format!("    {this_err}\n"));
                first = false;
                cur = this_err.source();
            }
            out.trim_end().to_string()
        }
    };

    let _ = sender.send(full_line);
}

fn writer_loop(rx: Receiver<String>, mut file: Option<File>) {
    for line in rx {
        match &mut file {
            Some(f) => {
                let _ = writeln!(f, "{line}");
                // Flush after every line so a UI-thread freeze never
                // strands the most recent entries in the buffer, matching
                // the C# original's own per-line flush.
                let _ = f.flush();
            }
            None => println!("{line}"),
        }
    }
    if let Some(f) = &mut file {
        let _ = f.flush();
    }
}

fn now_string() -> String {
    // A plain local-clock timestamp with millisecond precision, matching
    // the C# original's own "yyyy-MM-dd HH:mm:ss.fff" format closely
    // enough for a human-readable log (no external time-formatting crate
    // dependency for this one field - same approach already used for
    // `audio_export`/preferences timestamps elsewhere in this port).
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs();
    let millis = now.subsec_millis();
    let days = secs / 86400;
    let secs_of_day = secs % 86400;
    let (h, m, s) = (secs_of_day / 3600, (secs_of_day % 3600) / 60, secs_of_day % 60);
    let (y, mo, d) = civil_from_days(days as i64);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}.{millis:03}")
}

/// Howard Hinnant's `civil_from_days` algorithm - same small, dependency-
/// free closed-form conversion already used by `preferences_db.rs`'s
/// timestamp helper (duplicated rather than shared across the core/app
/// boundary for one five-line pure function).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    // `initialize`/`shutdown` mutate process-global static state
    // (`SENDER`/`WRITER_HANDLE`/`MIN_LEVEL`), so tests in this module must
    // run serialized - `cargo test`'s default multi-threaded runner would
    // otherwise let two tests' `initialize()` calls race each other's
    // writer thread/channel, a real correctness hazard for the test suite
    // itself, not just a style concern.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn unique_temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_logging_test_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn level_from_tag_matches_c_sharp_mapping() {
        assert_eq!(Level::from_tag(Some("off")), Level::Off);
        assert_eq!(Level::from_tag(Some("debug")), Level::Debug);
        assert_eq!(Level::from_tag(Some("iotrace")), Level::IoTrace);
        assert_eq!(Level::from_tag(Some("bogus")), Level::Info);
        assert_eq!(Level::from_tag(None), Level::Info);
    }

    #[test]
    fn level_ordering_matches_the_documented_verbosity_ladder() {
        assert!(Level::IoTrace < Level::Debug);
        assert!(Level::Debug < Level::Info);
        assert!(Level::Info < Level::Warn);
        assert!(Level::Warn < Level::Error);
        assert!(Level::Error < Level::Off);
    }

    #[test]
    fn initialize_rotates_an_existing_log_to_old_and_writes_real_entries() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = unique_temp_dir("rotate");
        set_min_level(Level::Info);

        initialize(&dir);
        log_info("Test", "first session message");
        shutdown();

        let log_path = dir.join("scanmaster.log");
        assert!(log_path.exists());
        let mut contents = String::new();
        File::open(&log_path).unwrap().read_to_string(&mut contents).unwrap();
        assert!(contents.contains("first session message"), "got: {contents}");
        assert!(contents.contains("[Test]"));
        assert!(contents.contains("INF"));

        // Second Initialize should rotate the first log to .old.
        initialize(&dir);
        log_info("Test", "second session message");
        shutdown();

        let old_path = dir.join("scanmaster.old");
        assert!(old_path.exists());
        let mut old_contents = String::new();
        File::open(&old_path).unwrap().read_to_string(&mut old_contents).unwrap();
        assert!(old_contents.contains("first session message"));

        let mut new_contents = String::new();
        File::open(&log_path).unwrap().read_to_string(&mut new_contents).unwrap();
        assert!(new_contents.contains("second session message"));
        assert!(!new_contents.contains("first session message"), "rotation should not leak old entries into the new file");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn entries_below_min_level_are_filtered_out() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = unique_temp_dir("filter");
        initialize(&dir);
        set_min_level(Level::Warn);
        log_info("Test", "should be filtered");
        log_warn("Test", "should appear");
        shutdown();
        set_min_level(Level::Info); // restore for other tests

        let mut contents = String::new();
        File::open(dir.join("scanmaster.log")).unwrap().read_to_string(&mut contents).unwrap();
        assert!(!contents.contains("should be filtered"));
        assert!(contents.contains("should appear"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[derive(Debug)]
    struct InnerErr;
    impl std::fmt::Display for InnerErr {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "root cause")
        }
    }
    impl std::error::Error for InnerErr {}

    #[derive(Debug)]
    struct OuterErr(InnerErr);
    impl std::fmt::Display for OuterErr {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "outer failure")
        }
    }
    impl std::error::Error for OuterErr {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }

    #[test]
    fn log_error_with_walks_the_real_error_source_chain() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = unique_temp_dir("errchain");
        initialize(&dir);
        let err = OuterErr(InnerErr);
        log_error_with("Test", &err, "operation failed");
        shutdown();

        let mut contents = String::new();
        File::open(dir.join("scanmaster.log")).unwrap().read_to_string(&mut contents).unwrap();
        assert!(contents.contains("operation failed"));
        assert!(contents.contains("outer failure"));
        assert!(contents.contains("root cause"));
        assert!(contents.contains("--- caused by ---"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn time_scope_logs_a_real_elapsed_duration_on_drop() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = unique_temp_dir("timescope");
        initialize(&dir);
        {
            let _scope = time_scope("Test", "slow operation", Level::Info);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        shutdown();

        let mut contents = String::new();
        File::open(dir.join("scanmaster.log")).unwrap().read_to_string(&mut contents).unwrap();
        assert!(contents.contains("slow operation took"), "got: {contents}");
        assert!(contents.contains("ms"));

        let _ = fs::remove_dir_all(&dir);
    }
}
