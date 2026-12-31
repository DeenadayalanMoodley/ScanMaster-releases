//! Voices for the characters Detect Speakers found: which voice of the engine in use speaks each character's
//! language, and the report of which voice each speaker style (and the narrator) has. Nothing here knows an
//! engine: the voices come as `(id, name)` and `(id, language tag)` from `speech_manager`, the same lists
//! "switch voice by paragraph language" uses.

use std::collections::HashMap;
use std::sync::Mutex;

use scanmaster_core::voice_language::primary;

/// A voice of the engine in use. `tag` is empty when the engine does not say what language the voice speaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EngineVoice {
    pub id: String,
    pub name: String,
    pub tag: String,
}

/// The language tag a Piper voice id carries (`en_US-ryan-high` is `en-US`).
fn tag_in_piper_id(id: &str) -> Option<String> {
    let head = id.split('-').next()?;
    let (lang, region) = head.split_once('_')?;
    ((2..=3).contains(&lang.len()) && lang.chars().all(|c| c.is_ascii_lowercase()) && region.len() == 2 && region.chars().all(|c| c.is_ascii_uppercase()))
        .then(|| format!("{lang}-{region}"))
}

/// The voices of `engine` with their names and, where the engine says it, their languages.
pub(crate) fn engine_voices(engine: &str) -> Vec<EngineVoice> {
    let tags: HashMap<String, String> = crate::speech_manager::voice_languages(engine).into_iter().collect();
    crate::speech_manager::voices_for_engine(engine)
        .into_iter()
        .map(|(display, id)| {
            let tag = tags.get(&id).cloned().or_else(|| (engine == "piper").then(|| tag_in_piper_id(&id)).flatten()).unwrap_or_default();
            let name = display.strip_suffix(&format!(" ({tag})")).map(str::to_string).unwrap_or(display);
            EngineVoice { id, name, tag }
        })
        .collect()
}

/// The voices that speak `wanted`'s language, those of the same region first.
pub(crate) fn voices_of_language<'a>(voices: &'a [EngineVoice], wanted: &str) -> Vec<&'a EngineVoice> {
    let language = primary(wanted);
    if language.is_empty() {
        return Vec::new();
    }
    let region = |t: &str| t.trim().split(['-', '_']).skip(1).find(|p| p.len() == 2).unwrap_or("").to_ascii_uppercase();
    let wanted_region = region(wanted);
    let mut same: Vec<&EngineVoice> = voices.iter().filter(|v| primary(&v.tag) == language).collect();
    if !wanted_region.is_empty() {
        same.sort_by_key(|v| region(&v.tag) != wanted_region);
    }
    same
}

/// A voice for each wanted language, in order, different from each other where the engine has enough voices of
/// the language and from those in `taken` (voices already given to other styles). `None` where no language is
/// wanted or the engine has no voice for it. When the voices of a language run out, the one used least is used again.
pub(crate) fn suggest_voices(wanted: &[Option<String>], voices: &[EngineVoice], taken: &[String]) -> Vec<Option<String>> {
    let mut uses: HashMap<String, usize> = taken.iter().map(|t| (t.clone(), 1)).collect();
    wanted
        .iter()
        .map(|w| {
            let w = w.as_deref()?;
            let candidates = voices_of_language(voices, w);
            // Fewest uses first; among equals the engine's order (the wanted region first).
            let best = candidates.iter().enumerate().min_by_key(|(i, v)| (uses.get(&v.id).copied().unwrap_or(0), *i)).map(|(_, v)| v.id.clone())?;
            *uses.entry(best.clone()).or_default() += 1;
            Some(best)
        })
        .collect()
}

/// What the session knows of a speaker style: the character(s) Detect Speakers put in it and the accent it
/// suggested. Kept for this run of the program only, never in the document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Known {
    pub characters: Vec<String>,
    pub accent: Option<(String, String)>,
}

static SESSION: Mutex<Option<HashMap<String, Known>>> = Mutex::new(None);

/// Remembers who was put in each style by the last Detect Speakers apply (replacing what was there for those styles).
pub(crate) fn remember(known: Vec<(String, Known)>) {
    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let map = s.get_or_insert_with(HashMap::new);
    for (style, k) in known {
        map.insert(style, k);
    }
}

pub(crate) fn recall() -> HashMap<String, Known> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// How a style's voice stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VoiceState {
    /// The profile gives this style a voice the engine has.
    Assigned { id: String, name: String, language: String },
    /// The profile gives it no voice, so the narrator's voice is used.
    Narrator,
    /// The profile gives it a voice the engine in use does not have.
    Missing { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// "Narrator" or the style's name.
    pub style: String,
    pub character: Option<String>,
    pub accent: Option<(String, String)>,
    pub voice: VoiceState,
}

/// How the voice with `id` stands for the engine whose voices are `voices` (`voices_known`: the engine could be asked).
pub(crate) fn state_of(id: &str, voices: &[EngineVoice]) -> VoiceState {
    if id.is_empty() {
        return VoiceState::Narrator;
    }
    match voices.iter().find(|v| v.id == id) {
        Some(v) => VoiceState::Assigned { id: v.id.clone(), name: v.name.clone(), language: v.tag.clone() },
        None => VoiceState::Missing { id: id.to_string() },
    }
}

/// The report's entries: the narrator, then each style `in_document` (in the order given), with the voice the
/// profile gives it (`profile_voices`: style -> voice id), and what the session knows of it.
pub(crate) fn entries(
    in_document: &[String],
    profile_voices: &HashMap<String, String>,
    narrator_voice: &str,
    voices: &[EngineVoice],
    known: &HashMap<String, Known>,
) -> Vec<Entry> {
    let mut out = vec![Entry { style: "Narrator".into(), character: None, accent: None, voice: narrator_state(narrator_voice, voices) }];
    for style in in_document {
        let k = known.get(style);
        out.push(Entry {
            style: style.clone(),
            character: k.filter(|k| !k.characters.is_empty()).map(|k| k.characters.join(" and ")),
            accent: k.and_then(|k| k.accent.clone()),
            voice: state_of(profile_voices.get(style).map_or("", String::as_str), voices),
        });
    }
    out
}

/// The narrator's voice: the one chosen, else the engine's own default (which this report cannot name).
fn narrator_state(id: &str, voices: &[EngineVoice]) -> VoiceState {
    match state_of(id, voices) {
        VoiceState::Narrator => VoiceState::Narrator,
        other => other,
    }
}

fn describe_language(tag: &str) -> String {
    if tag.is_empty() {
        "language not stated by the engine".to_string()
    } else {
        format!("{} ({tag})", crate::speaker_detect::language_name(tag))
    }
}

/// The report as text: a heading for the document, then one section for the narrator and one for each style, so a
/// screen reader can move by heading or by line. `engine`, `profile`: what is active now.
pub(crate) fn report_text(entries: &[Entry], engine: &str, profile: &str) -> String {
    let mut out = String::new();
    out.push_str("Speaker voices\r\n");
    out.push_str("==============\r\n");
    out.push_str(&format!("Speech engine: {engine}\r\nSpeech profile: {profile}\r\n"));
    let styles = entries.len().saturating_sub(1);
    out.push_str(&format!("{styles} speaker style(s) used in the document, and the narrator.\r\n"));
    out.push_str("Character names are known only for speakers found by Detect Speakers in this session; the document does not keep them.\r\n");
    for e in entries {
        out.push_str("\r\n");
        let title = match &e.character {
            Some(c) => format!("{}: {c}", e.style),
            None => e.style.clone(),
        };
        out.push_str(&format!("{title}\r\n{}\r\n", "-".repeat(title.chars().count().max(3))));
        if let Some(c) = &e.character {
            out.push_str(&format!("Character: {c}\r\n"));
        }
        out.push_str(&format!("Style: {}\r\n", e.style));
        match &e.voice {
            VoiceState::Assigned { name, language, .. } => out.push_str(&format!("Voice: {name}\r\nVoice language: {}\r\n", describe_language(language))),
            VoiceState::Narrator if e.style == "Narrator" => out.push_str("Voice: the voice chosen for the engine (no particular voice is set, so its default voice is used)\r\n"),
            VoiceState::Narrator => out.push_str("Voice: none assigned; the narrator's voice is used\r\n"),
            VoiceState::Missing { id } => out.push_str(&format!("Voice: {id} is saved for this style, but the engine in use does not have it; the narrator's voice is used\r\n")),
        }
        if let Some((lang, evidence)) = &e.accent {
            out.push_str(&format!("Suggested accent: {} (from the text: {evidence})\r\n", describe_language(lang)));
        } else if e.character.is_some() {
            out.push_str("Suggested accent: none (the text gave no evidence)\r\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voices() -> Vec<EngineVoice> {
        [("Maeve", "en-GB"), ("Freya", "en-US"), ("Nele", "de-DE"), ("Hans", "de-DE"), ("Anke", "de-AT"), ("Coralie", "fr-FR"), ("Plain", "")]
            .iter()
            .map(|(n, t)| EngineVoice { id: n.to_lowercase(), name: (*n).into(), tag: (*t).into() })
            .collect()
    }

    #[test]
    fn a_voice_of_each_wanted_language_different_from_each_other() {
        let want = vec![Some("de".to_string()), Some("de".into()), Some("de-AT".into()), None, Some("fr".into()), Some("sw".into())];
        let got = suggest_voices(&want, &voices(), &[]);
        assert_eq!(got[0].as_deref(), Some("nele"));
        assert_eq!(got[1].as_deref(), Some("hans"));
        assert_eq!(got[2].as_deref(), Some("anke"), "the same region first, and not one already given");
        assert_eq!(got[3], None, "no accent, no voice");
        assert_eq!(got[4].as_deref(), Some("coralie"));
        assert_eq!(got[5], None, "the engine has no voice for the language");
    }

    #[test]
    fn voices_already_given_to_other_styles_are_not_taken_while_others_are_left() {
        let got = suggest_voices(&[Some("de".into())], &voices(), &["nele".to_string()]);
        assert_eq!(got[0].as_deref(), Some("hans"));
    }

    #[test]
    fn when_the_voices_run_out_the_one_used_least_is_used_again() {
        let got = suggest_voices(&vec![Some("fr".to_string()); 3], &voices(), &[]);
        assert_eq!(got, vec![Some("coralie".to_string()); 3]);
        let got = suggest_voices(&vec![Some("de".to_string()); 5], &voices(), &[]);
        let ids: Vec<&str> = got.iter().map(|g| g.as_deref().unwrap()).collect();
        assert_eq!(ids[..3], ["nele", "hans", "anke"]);
        assert_eq!(ids[3..], ["nele", "hans"]);
    }

    #[test]
    fn piper_voice_ids_say_their_language() {
        assert_eq!(tag_in_piper_id("en_US-ryan-high").as_deref(), Some("en-US"));
        assert_eq!(tag_in_piper_id("de_DE-thorsten-medium").as_deref(), Some("de-DE"));
        assert_eq!(tag_in_piper_id("Freya"), None);
    }

    #[test]
    fn the_report_says_each_styles_voice_and_what_is_missing() {
        let profile: HashMap<String, String> =
            [("Speaker 1", "nele"), ("Speaker 2", "gone"), ("Speaker 3", "")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let known: HashMap<String, Known> = [(
            "Speaker 1".to_string(),
            Known { characters: vec!["Hans Meier".into()], accent: Some(("de".into(), "the German banker".into())) },
        )]
        .into_iter()
        .collect();
        let styles: Vec<String> = ["Speaker 1", "Speaker 2", "Speaker 3", "Speaker 4"].iter().map(|s| s.to_string()).collect();
        let list = entries(&styles, &profile, "maeve", &voices(), &known);
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].style, "Narrator");
        assert!(matches!(&list[0].voice, VoiceState::Assigned { name, .. } if name == "Maeve"));
        assert!(matches!(&list[1].voice, VoiceState::Assigned { name, language, .. } if name == "Nele" && language == "de-DE"));
        assert_eq!(list[1].character.as_deref(), Some("Hans Meier"));
        assert!(matches!(&list[2].voice, VoiceState::Missing { id } if id == "gone"));
        assert_eq!(list[3].voice, VoiceState::Narrator);
        assert_eq!(list[4].voice, VoiceState::Narrator, "a style the profile has no entry for");
        let text = report_text(&list, "Phonon", "Default");
        assert!(text.contains("Speaker 1: Hans Meier\r\n"), "{text}");
        assert!(text.contains("Voice: Nele\r\nVoice language: German (de-DE)"), "{text}");
        assert!(text.contains("Suggested accent: German (de) (from the text: the German banker)"), "{text}");
        assert!(text.contains("saved for this style, but the engine in use does not have it"), "{text}");
        assert!(text.contains("Voice: none assigned; the narrator's voice is used"), "{text}");
        assert!(text.contains("the document does not keep them"), "{text}");
        // Without names the styles and voices are still listed.
        let bare = entries(&styles, &profile, "", &voices(), &HashMap::new());
        let text = report_text(&bare, "Phonon", "Default");
        assert!(text.contains("Speaker 1\r\n---------\r\nStyle: Speaker 1\r\nVoice: Nele"), "{text}");
        assert!(!text.contains("Character:"));
    }
}
