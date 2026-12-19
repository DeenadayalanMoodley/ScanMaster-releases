//! Watch Photo Folder (Scan menu): pictures that arrive in a folder, such as the one iCloud Photos or the
//! OneDrive Camera Roll copies phone photos into, become pages of the open document. Off by default.
//!
//! The folder is listed every few seconds (sync programs write files in pieces and fire unreliable change
//! notices, so a listing is what works). The pictures already there when watching starts are left alone. A new
//! one is taken once its size is the same two listings running, then read on the same background thread and
//! handed to the window, which adds it at the end of the document and leaves the reading position where it is.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer};

/// Posted to the main window when a photo is ready to be added.
pub(crate) const WM_PHOTO_READY: u32 = 0x80B7;
/// Tries again when a photo had to wait (a window was open, or the document is read only).
pub(crate) const TIMER_ID: usize = 0x5048_4F54; // "PHOT"

pub(crate) const KEY_WATCH: &str = "prefs.photo_folder_watch";
pub(crate) const KEY_FOLDER: &str = "prefs.photo_folder";
pub(crate) const KEY_READ: &str = "prefs.photo_folder_read";
pub(crate) const KEY_STRAIGHTEN: &str = "prefs.photo_folder_straighten";

const EVERY: Duration = Duration::from_secs(3);
const LARGEST_SIDE: u32 = 8000;
const LARGEST_FILE: u64 = 100 * 1024 * 1024;
/// How many listings a picture that cannot be read is tried on before saying so.
const TRIES: u32 = 8;

/// Which pictures are new and finished being written.
#[derive(Default)]
pub(crate) struct Tracker {
    /// Name (lower case) and size of the pictures there at the start or already taken.
    done: HashSet<(String, u64)>,
    /// Sizes at the last listing of the pictures still waiting.
    waiting: HashMap<String, u64>,
}

impl Tracker {
    pub(crate) fn new(existing: &[(String, u64)]) -> Self {
        Tracker { done: existing.iter().map(|(n, s)| (n.to_lowercase(), *s)).collect(), waiting: HashMap::new() }
    }

    /// Takes a fresh listing; returns the new pictures whose size has stopped changing, oldest name first.
    pub(crate) fn step(&mut self, listing: &[(String, u64)]) -> Vec<(String, u64)> {
        let mut ready = Vec::new();
        let mut waiting = HashMap::new();
        for (name, size) in listing {
            let key = name.to_lowercase();
            if *size == 0 || self.done.contains(&(key.clone(), *size)) {
                continue;
            }
            if self.waiting.get(&key) == Some(size) {
                ready.push((name.clone(), *size));
            }
            waiting.insert(key, *size);
        }
        self.waiting = waiting;
        ready.sort();
        ready
    }

    pub(crate) fn done(&mut self, name: &str, size: u64) {
        let key = name.to_lowercase();
        self.waiting.remove(&key);
        self.done.insert((key, size));
    }
}

fn is_heif(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("heic") || e.eq_ignore_ascii_case("heif"))
}

/// The pictures directly in `folder`, with their sizes.
fn list(folder: &Path) -> std::io::Result<Vec<(String, u64)>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        // Sync programs keep half-written files under names like these.
        if name.starts_with('.') || name.starts_with('~') || !(crate::dialogs::image_import::is_picture(&path) || is_heif(&path)) {
            continue;
        }
        match entry.metadata() {
            Ok(m) if m.is_file() => out.push((name, m.len())),
            _ => {}
        }
    }
    Ok(out)
}

/// The folder a phone's photos most likely arrive in on this computer.
pub(crate) fn likely_folder() -> String {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let one_drive = std::env::var("OneDrive").unwrap_or_else(|_| format!("{home}\\OneDrive"));
    let places = [
        format!("{home}\\Pictures\\iCloud Photos\\Photos"),
        format!("{home}\\iCloudPhotos\\Photos"),
        format!("{one_drive}\\Pictures\\Camera Roll"),
        format!("{home}\\Pictures\\Camera Roll"),
    ];
    places.into_iter().find(|p| Path::new(p).is_dir()).unwrap_or_default()
}

/// The photo as a JPEG or PNG the right way up (phones note the turn in the file rather than turning the
/// pixels). HEIC, which iPhones take, is decoded by Windows.
pub(crate) fn load_photo(bytes: &[u8], heif: bool) -> Result<Vec<u8>, String> {
    if heif {
        return decode_heif(bytes).map_err(|e| {
            format!("Windows could not open this HEIC photo ({e}). Install \"HEIF Image Extensions\" from the Microsoft Store, or set the phone to take JPEG photos.")
        });
    }
    use image::ImageDecoder;
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let format = reader.format();
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let turn = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    let as_it_is = turn == image::metadata::Orientation::NoTransforms
        && img.width().max(img.height()) <= LARGEST_SIDE
        && matches!(format, Some(image::ImageFormat::Jpeg | image::ImageFormat::Png));
    if as_it_is {
        return Ok(bytes.to_vec());
    }
    img.apply_orientation(turn);
    jpeg(img)
}

fn jpeg(img: image::DynamicImage) -> Result<Vec<u8>, String> {
    let img = if img.width().max(img.height()) > LARGEST_SIDE { img.resize(LARGEST_SIDE, LARGEST_SIDE, image::imageops::FilterType::Lanczos3) } else { img };
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&rgb).map_err(|e| e.to_string())?;
    Ok(out)
}

fn decode_heif(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode};
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    let wrap = |e: windows::core::Error| e.message();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let (width, height, pixels) = rt.block_on(async {
        let stream = InMemoryRandomAccessStream::new().map_err(wrap)?;
        let writer = DataWriter::CreateDataWriter(&stream).map_err(wrap)?;
        writer.WriteBytes(bytes).map_err(wrap)?;
        writer.StoreAsync().map_err(wrap)?.await.map_err(wrap)?;
        writer.FlushAsync().map_err(wrap)?.await.map_err(wrap)?;
        writer.DetachStream().map_err(wrap)?;
        stream.Seek(0).map_err(wrap)?;
        let decoder = BitmapDecoder::CreateAsync(&stream).map_err(wrap)?.await.map_err(wrap)?;
        let data = decoder
            .GetPixelDataTransformedAsync(
                BitmapPixelFormat::Rgba8,
                BitmapAlphaMode::Ignore,
                &BitmapTransform::new().map_err(wrap)?,
                ExifOrientationMode::RespectExifOrientation,
                ColorManagementMode::DoNotColorManage,
            )
            .map_err(wrap)?
            .await
            .map_err(wrap)?;
        let width = decoder.OrientedPixelWidth().map_err(wrap)?;
        let height = decoder.OrientedPixelHeight().map_err(wrap)?;
        Ok::<_, String>((width, height, data.DetachPixelData().map_err(wrap)?.to_vec()))
    })?;
    let img = image::RgbaImage::from_raw(width, height, pixels).ok_or_else(|| "the decoded picture was incomplete".to_string())?;
    jpeg(image::DynamicImage::ImageRgba8(img))
}

#[derive(Clone, PartialEq)]
struct Settings {
    folder: String,
    read: bool,
    straighten: bool,
}

fn saved() -> Option<Settings> {
    let db = crate::preferences_db_for_dialogs()?;
    if !db.get_setting_bool(KEY_WATCH, false) {
        return None;
    }
    let folder = db.get_setting(KEY_FOLDER).filter(|f| !f.trim().is_empty())?;
    Some(Settings { folder, read: db.get_setting_bool(KEY_READ, true), straighten: db.get_setting_bool(KEY_STRAIGHTEN, true) })
}

struct Ready {
    watch: u64,
    name: String,
    /// The pages the photo made (a book spread can make two) with their text.
    pages: Vec<(Vec<u8>, String)>,
    note: Option<String>,
}

/// Raised to stop the running watcher.
static WATCH: AtomicU64 = AtomicU64::new(0);
static RUNNING: Mutex<Option<Settings>> = Mutex::new(None);
static READY: Mutex<VecDeque<Ready>> = Mutex::new(VecDeque::new());
static SAID_WAITING: AtomicUsize = AtomicUsize::new(0);

/// Makes the watcher match the saved settings. Runs at start-up and after the window's OK.
pub(crate) fn sync(hwnd: HWND) {
    let wanted = saved();
    let mut running = RUNNING.lock().unwrap();
    if *running == wanted {
        return;
    }
    let watch = WATCH.fetch_add(1, Ordering::SeqCst) + 1;
    *running = wanted.clone();
    let Some(settings) = wanted else {
        READY.lock().unwrap().clear();
        return;
    };
    scanmaster_core::logging::log_info("PhotoFolder", &format!("watching {}", settings.folder));
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || watch_folder(hwnd_raw, watch, settings));
}

fn current(watch: u64) -> bool {
    WATCH.load(Ordering::SeqCst) == watch
}

fn watch_folder(hwnd_raw: usize, watch: u64, settings: Settings) {
    let folder = PathBuf::from(&settings.folder);
    // No tracker until the folder has been listed once: what is there then is left alone.
    let mut tracker: Option<Tracker> = None;
    let mut failures: HashMap<String, u32> = HashMap::new();
    let mut said_unreadable = false;
    while current(watch) {
        match list(&folder) {
            Err(e) => {
                if !said_unreadable {
                    said_unreadable = true;
                    scanmaster_core::logging::log_warn("PhotoFolder", &format!("{}: {e}", folder.display()));
                    post_note(hwnd_raw, watch, format!("The photo folder cannot be opened: {}. ScanMaster will keep trying.", folder.display()));
                }
            }
            Ok(listing) => {
                said_unreadable = false;
                match tracker.as_mut() {
                    None => {
                        scanmaster_core::logging::log_info("PhotoFolder", &format!("{} pictures already there", listing.len()));
                        tracker = Some(Tracker::new(&listing));
                    }
                    Some(t) => {
                        for (name, size) in t.step(&listing) {
                            if !current(watch) {
                                return;
                            }
                            match take(&folder.join(&name), size, &settings) {
                                Ok(mut ready) => {
                                    t.done(&name, size);
                                    failures.remove(&name);
                                    ready.watch = watch;
                                    ready.name = name;
                                    post(hwnd_raw, ready);
                                }
                                Err(e) => {
                                    let n = failures.entry(name.clone()).or_insert(0);
                                    *n += 1;
                                    if *n >= TRIES || size > LARGEST_FILE {
                                        t.done(&name, size);
                                        failures.remove(&name);
                                        post_note(hwnd_raw, watch, format!("A new photo, {name}, could not be added: {e}"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        std::thread::sleep(EVERY);
    }
}

fn post(hwnd_raw: usize, ready: Ready) {
    if !current(ready.watch) {
        return;
    }
    READY.lock().unwrap().push_back(ready);
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_PHOTO_READY, WPARAM(0), LPARAM(0));
    }
}

fn post_note(hwnd_raw: usize, watch: u64, note: String) {
    post(hwnd_raw, Ready { watch, name: String::new(), pages: Vec::new(), note: Some(note) });
}

/// On the watcher thread: the photo turned upright, cut to the page, cleaned up as scans are, and read.
fn take(path: &Path, size: u64, settings: &Settings) -> Result<Ready, String> {
    if size > LARGEST_FILE {
        return Err("the file is too large".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut bytes = load_photo(&bytes, is_heif(path))?;
    let mut notes = Vec::new();
    if settings.straighten {
        match crate::image_processing::crop_to_page(&bytes) {
            Ok(Some(cut)) => bytes = cut,
            Ok(None) => {}
            Err(e) => notes.push(format!("Page edges could not be found: {e}.")),
        }
        match crate::image_processing::turn_upright(&bytes) {
            Ok(Some((turned, _))) => bytes = turned,
            Ok(None) => {}
            Err(e) => notes.push(format!("Which way up the page is could not be found: {e}.")),
        }
    }
    let processing = crate::image_processing::ScanProcessing::load();
    let images = match processing.any().then(|| processing.process(&bytes, None)) {
        Some(Ok(images)) if !images.is_empty() => images,
        _ => vec![bytes],
    };
    let mut pages = Vec::new();
    for image in images {
        let mut text = String::new();
        if settings.read {
            crate::batch_log::begin_if_none("Photo folder");
            crate::barcodes::note_page(&image);
            let db = crate::preferences_db_for_dialogs();
            let setting = |key: &str| db.as_ref().and_then(|d| d.get_setting(key)).unwrap_or_default();
            let chosen = setting("prefs.scan_ocr_engine").to_lowercase();
            let engine = if chosen.contains("tesseract") {
                crate::scanner::OcrEngine::Tesseract
            } else if chosen.contains("paddle") {
                crate::scanner::OcrEngine::Paddle
            } else {
                crate::scanner::OcrEngine::Windows
            };
            let lang = Some(setting("prefs.scan_ocr_lang")).filter(|l| !l.is_empty()).unwrap_or_else(|| "en".to_string());
            let keys = crate::scanner::CloudOcrKeys::load();
            let (name, reports) = crate::batch_log::scan_label(engine, &keys);
            let result = crate::scanner::recognize_image_full(engine, &image, &lang, &keys);
            crate::batch_log::record_result(&name, reports, &result);
            match result {
                Ok(r) => text = r.text,
                Err(e) => notes.push(format!("Reading the text failed: {e}.")),
            }
        }
        pages.push((image, text));
    }
    Ok(Ready { watch: 0, name: String::new(), pages, note: (!notes.is_empty()).then(|| notes.join(" ")) })
}

/// On the UI thread: adds the waiting photos at the end of the open document.
pub(crate) fn on_ready(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_ID);
    }
    loop {
        if READY.lock().unwrap().is_empty() {
            return;
        }
        let watch = WATCH.load(Ordering::SeqCst);
        READY.lock().unwrap().retain(|r| r.watch == watch);
        // A window in front (a message, a file chooser) or a read-only document: the photo waits.
        let enabled = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(hwnd).as_bool() };
        let read_only = crate::read_only_active();
        if !enabled || read_only || crate::dialogs::pdf_progress::is_import_running() {
            let waiting = READY.lock().unwrap().len();
            if read_only && SAID_WAITING.swap(waiting, Ordering::SeqCst) != waiting {
                crate::announce_for_screen_reader("A new photo is waiting. This document is read only.".to_string());
            }
            unsafe {
                SetTimer(Some(hwnd), TIMER_ID, 2000, None);
            }
            return;
        }
        SAID_WAITING.store(0, Ordering::SeqCst);
        let Some(ready) = READY.lock().unwrap().pop_front() else { return };
        add(ready);
    }
}

fn add(ready: Ready) {
    use crate::scanner::InsertPosition;
    let mut numbers = Vec::new();
    let mut codes = String::new();
    for (image, text) in &ready.pages {
        let added = crate::with_active_editor(|editor| {
            let before = editor.selection();
            let had_text = !editor.text_range(crate::editor_backend::SelectionRange { start: 0, end: editor.document_length() }).trim().is_empty();
            let put = || crate::dialogs::camera_capture::put_page_content(editor, image, text);
            let index = crate::dialogs::scan::insert_page_with(editor, InsertPosition::End, &put);
            // Where the person was reading is not moved: everything before the new page is as it was.
            if had_text {
                editor.set_selection(before);
            }
            index
        });
        let Some(index) = added else { continue };
        crate::insert_scanned_page_image(index, image);
        numbers.push(index + 1);
        let found = crate::barcodes::announcement(image);
        if !found.is_empty() {
            codes = format!("{codes} {found}");
        }
    }
    let mut said = match numbers.as_slice() {
        [] => String::new(),
        [n] => format!("New photo added as page {n}."),
        [first, .., last] => format!("New photo added as pages {first} to {last}."),
    };
    if !codes.is_empty() {
        said.push_str(&codes);
    }
    if let Some(note) = ready.note {
        said = format!("{said} {note}");
    }
    let said = said.trim().to_string();
    if !said.is_empty() {
        scanmaster_core::logging::log_info("PhotoFolder", &format!("{}: {said}", ready.name));
        crate::announce_for_screen_reader(said);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[(&str, u64)]) -> Vec<(String, u64)> {
        names.iter().map(|(n, s)| (n.to_string(), *s)).collect()
    }

    #[test]
    fn pictures_already_there_are_left_alone_and_a_new_one_waits_until_it_stops_growing() {
        let mut t = Tracker::new(&files(&[("old.jpg", 10)]));
        assert!(t.step(&files(&[("old.jpg", 10)])).is_empty());
        assert!(t.step(&files(&[("old.jpg", 10), ("new.jpg", 0)])).is_empty());
        assert!(t.step(&files(&[("old.jpg", 10), ("new.jpg", 500)])).is_empty());
        assert!(t.step(&files(&[("old.jpg", 10), ("new.jpg", 900)])).is_empty(), "still being written");
        assert_eq!(t.step(&files(&[("old.jpg", 10), ("new.jpg", 900)])), files(&[("new.jpg", 900)]));
        t.done("new.jpg", 900);
        assert!(t.step(&files(&[("old.jpg", 10), ("NEW.jpg", 900)])).is_empty(), "taken once");
    }

    #[test]
    fn a_picture_that_could_not_be_taken_is_offered_again() {
        let mut t = Tracker::new(&[]);
        let l = files(&[("a.jpg", 5)]);
        assert!(t.step(&l).is_empty());
        assert_eq!(t.step(&l), l);
        assert_eq!(t.step(&l), l);
    }

    #[test]
    fn a_photo_turned_by_its_camera_note_comes_out_upright() {
        // A 40 by 20 JPEG whose EXIF says "turn 90 degrees clockwise".
        let img = image::RgbImage::from_pixel(40, 20, image::Rgb([255, 255, 255]));
        let mut plain = Vec::new();
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut plain), image::ImageFormat::Jpeg).unwrap();
        assert_eq!(load_photo(&plain, false).unwrap(), plain, "an upright JPEG is kept as it is");
        let exif: &[u8] = b"\xFF\xE1\x00\x22Exif\0\0MM\x00\x2A\x00\x00\x00\x08\x00\x01\x01\x12\x00\x03\x00\x00\x00\x01\x00\x06\x00\x00\x00\x00\x00\x00";
        let mut turned = plain[..2].to_vec();
        turned.extend_from_slice(exif);
        turned.extend_from_slice(&plain[2..]);
        let out = image::load_from_memory(&load_photo(&turned, false).unwrap()).unwrap();
        assert_eq!((out.width(), out.height()), (20, 40));
    }

    /// Writes a real HEIC file with Windows and reads it back. Ignored: needs HEIF Image Extensions.
    #[test]
    #[ignore]
    fn a_heic_photo_is_read() {
        use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapEncoder, BitmapPixelFormat};
        use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let bytes = rt.block_on(async {
            let stream = InMemoryRandomAccessStream::new().unwrap();
            let encoder = BitmapEncoder::CreateAsync(BitmapEncoder::HeifEncoderId().unwrap(), &stream).unwrap().await.expect("no HEIF encoder here");
            encoder.SetPixelData(BitmapPixelFormat::Rgba8, BitmapAlphaMode::Ignore, 64, 32, 96.0, 96.0, &[200u8; 64 * 32 * 4]).unwrap();
            encoder.FlushAsync().unwrap().await.unwrap();
            let size = stream.Size().unwrap() as u32;
            let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).unwrap()).unwrap();
            reader.LoadAsync(size).unwrap().await.unwrap();
            let mut bytes = vec![0u8; size as usize];
            reader.ReadBytes(&mut bytes).unwrap();
            bytes
        });
        let out = image::load_from_memory(&load_photo(&bytes, true).unwrap()).unwrap();
        assert_eq!((out.width(), out.height()), (64, 32));
    }

    #[test]
    fn something_that_is_not_a_picture_is_refused() {
        assert!(load_photo(b"not a picture", false).is_err());
        assert!(load_photo(b"not a picture", true).unwrap_err().contains("HEIF Image Extensions"));
    }
}
