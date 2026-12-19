//! Tools > Check AI Description: sends a sample picture with known contents to the AI set for
//! image descriptions and says how much of it the answer got right.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::HWND;

use scanmaster_core::ai_check::{self, Verdict};

const TITLE: &str = "Check AI Description";

static BUSY: AtomicBool = AtomicBool::new(false);
static RESULT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub(crate) fn start(owner: HWND) {
    let show = |text: &str| {
        let _ = crate::show_message_box(owner, text, TITLE);
    };
    let c = match crate::ai_describe::configured() {
        Ok(c) if !c.vision => return show(&format!("{} can't read pictures. Choose a model that can in Tools, Preferences, AI Tasks, for Image descriptions.", c.provider_name)),
        Ok(c) => c,
        Err(e) => return show(&e),
    };
    if !crate::send_review::confirm(owner, "a sample picture made by ScanMaster (a red circle, a blue square and a green triangle), nothing from your document", vec![crate::send_review::ai(&c)]) {
        return;
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return show("The check is still running.");
    }
    crate::announce_for_screen_reader(format!("Checking {}. Please wait.", c.provider_name));
    let owner_raw = owner.0 as usize;
    std::thread::spawn(move || {
        let name = format!("{} (model {})", c.provider_name, c.cfg.model);
        let report = match ask(&c) {
            Ok(reply) => report(&name, &reply),
            Err(e) => format!("Failed: {name} could not describe the picture.\n\n{e}"),
        };
        *RESULT.lock().unwrap() = Some(report);
        BUSY.store(false, Ordering::SeqCst);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(owner_raw as *mut _)), crate::WM_AI_CHECK_DONE, Default::default(), Default::default());
        }
    });
}

fn ask(c: &crate::ai_describe::Configured) -> Result<String, String> {
    let provider = crate::ai_providers::get(&c.provider_key).ok_or("Provider not recognised.")?;
    let request = scanmaster_core::ai::AiCompletionRequest { system_prompt: "You describe pictures accurately.".into(), user_prompt: ai_check::PROMPT.into(), temperature: 0.0, max_tokens: 600 };
    provider.complete_with_images(&request, &[ai_check::sample_picture()], &c.cfg).map(|r| r.trim().to_string()).map_err(|e| e.to_string())
}

fn report(name: &str, reply: &str) -> String {
    let (verdict, missed) = ai_check::grade(reply);
    let head = match verdict {
        Verdict::Passed => format!("Passed: {name} named all three shapes and their colours."),
        Verdict::Partly => format!("Partly passed: {name} did not get the {}.", missed.join(" or the ")),
        Verdict::Failed => format!("Failed: {name} got none of the three shapes. It may not be able to see pictures."),
    };
    format!("{head}\n\nIts answer:\n{}", if reply.is_empty() { "(nothing)" } else { reply })
}

/// Shows the result (on the UI thread).
pub(crate) fn finished(owner: HWND) {
    if let Some(text) = RESULT.lock().unwrap().take() {
        let _ = crate::show_message_box(owner, &text, TITLE);
    }
}
