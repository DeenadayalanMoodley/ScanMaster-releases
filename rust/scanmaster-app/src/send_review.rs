//! Before a picture of a page leaves this computer for an online service or AI model, say what
//! goes and to whom, and ask (No is the default). Preferences > AI Tasks can turn the question off.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO};

use crate::ai_describe::Configured;
use crate::ai_tasks::AiTask;

pub(crate) const SETTING: &str = "prefs.confirm_send_pictures";

/// The name to show for an AI model, or `None` when it runs on this computer.
pub(crate) fn ai(c: &Configured) -> Option<String> {
    let host = c.cfg.base_url.as_deref().unwrap_or_default().to_ascii_lowercase();
    let local = c.provider_key == scanmaster_core::ai::provider_keys::OLLAMA && (host.contains("//localhost") || host.contains("//127.0.0.1") || host.contains("//[::1]"));
    // A model Ollama passes on to its own cloud still leaves the computer.
    if local && !c.cfg.model.ends_with("cloud") {
        return None;
    }
    Some(if c.cfg.model.is_empty() { c.provider_name.clone() } else { format!("{} (model {})", c.provider_name, c.cfg.model) })
}

/// The AI a job is set to use, if it can be used and is not on this computer.
pub(crate) fn ai_for(task: AiTask) -> Option<String> {
    crate::ai_tasks::configured(task).ok().and_then(|c| ai(&c))
}

/// The online OCR service `engine` sends to.
pub(crate) fn ocr_service(engine: &crate::scanner::OcrEngine) -> Option<String> {
    use crate::scanner::OcrEngine;
    match engine {
        OcrEngine::MistralOcr => Some("Mistral OCR".into()),
        OcrEngine::Mathpix => Some("Mathpix".into()),
        OcrEngine::Datalab => Some("Datalab".into()),
        _ => None,
    }
}

/// The question, or `None` when nothing leaves the computer.
pub(crate) fn question(what: &str, recipients: &[String]) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for r in recipients {
        if !names.contains(&r.as_str()) {
            names.push(r);
        }
    }
    (!names.is_empty()).then(|| format!("To be sent: {what}, with the instructions for the job.\n\nSent to: {}.\n\nSend it?", names.join(" and ")))
}

/// `true` to go ahead: nothing is sent online, the question is turned off, or the answer is Yes.
pub(crate) fn confirm(owner: HWND, what: &str, recipients: Vec<Option<String>>) -> bool {
    let recipients: Vec<String> = recipients.into_iter().flatten().collect();
    let Some(text) = question(what, &recipients) else { return true };
    if !crate::preferences_db_for_dialogs().map_or(true, |db| db.get_setting_bool(SETTING, true)) {
        return true;
    }
    let text = crate::dialogs::framework::to_wide(&text);
    let title = crate::dialogs::framework::to_wide("Send to an online service?");
    let yes = unsafe { MessageBoxW(Some(owner), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) } == IDYES;
    if !yes {
        crate::announce_for_screen_reader("Nothing was sent.".to_string());
    }
    yes
}

#[cfg(test)]
mod tests {
    use super::question;

    #[test]
    fn the_question_names_what_and_who_once_and_is_not_asked_for_local_work() {
        assert_eq!(question("a picture", &[]), None);
        let q = question("the picture at the cursor", &["Mistral OCR".into(), "OpenAI (model x)".into(), "OpenAI (model x)".into()]).unwrap();
        assert!(q.starts_with("To be sent: the picture at the cursor, with") && q.contains("Sent to: Mistral OCR and OpenAI (model x)."), "{q}");
    }
}
