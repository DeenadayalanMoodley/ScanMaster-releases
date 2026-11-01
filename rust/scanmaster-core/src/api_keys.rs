//! The services ScanMaster keeps an API key for. Every key is entered in one
//! place (Preferences > API Keys); AI, Cloud OCR and Cloud TTS then use it.
//! This is the list of services and what each needs; where the app stores
//! them is in `scanmaster-app::api_keys`.

use crate::cloud_tts::Kind;

/// What a service is used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Ai,
    CloudOcr,
    CloudTts,
}

/// What has to be entered for a service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// An API key.
    Key,
    /// An application ID and a key (Mathpix).
    IdAndKey,
    /// The address of a server on this computer or network, no key (Ollama).
    Host,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    pub id: &'static str,
    pub label: &'static str,
    /// What it is used for, as shown beside the name.
    pub uses: &'static [Use],
    pub needs: Needs,
}

impl Service {
    /// "AI", "AI and Cloud OCR", ...
    pub fn uses_text(&self) -> String {
        let names: Vec<&str> = self
            .uses
            .iter()
            .map(|u| match u {
                Use::Ai => "AI",
                Use::CloudOcr => "Cloud OCR",
                Use::CloudTts => "Cloud TTS",
            })
            .collect();
        match names.as_slice() {
            [] => String::new(),
            [one] => (*one).to_string(),
            [init @ .., last] => format!("{} and {last}", init.join(", ")),
        }
    }
}

/// The default address of Ollama on this computer.
pub const OLLAMA_DEFAULT_HOST: &str = "http://localhost:11434";

/// Every service, in the order the list offers them.
pub const SERVICES: &[Service] = &[
    Service { id: "openai", label: "OpenAI", uses: &[Use::Ai, Use::CloudTts], needs: Needs::Key },
    Service { id: "anthropic", label: "Anthropic", uses: &[Use::Ai], needs: Needs::Key },
    Service { id: "gemini", label: "Google Gemini", uses: &[Use::Ai], needs: Needs::Key },
    Service { id: "mistral", label: "Mistral", uses: &[Use::Ai, Use::CloudOcr], needs: Needs::Key },
    Service { id: "openrouter", label: "OpenRouter", uses: &[Use::Ai], needs: Needs::Key },
    Service { id: "ollama_cloud", label: "Ollama Cloud", uses: &[Use::Ai], needs: Needs::Key },
    Service { id: "huggingface", label: "Hugging Face", uses: &[Use::Ai], needs: Needs::Key },
    Service { id: "ollama", label: "Ollama (on this computer or network)", uses: &[Use::Ai], needs: Needs::Host },
    Service { id: "mathpix", label: "Mathpix", uses: &[Use::CloudOcr], needs: Needs::IdAndKey },
    Service { id: "datalab", label: "Datalab", uses: &[Use::CloudOcr], needs: Needs::Key },
    Service { id: "elevenlabs", label: "ElevenLabs", uses: &[Use::CloudTts], needs: Needs::Key },
    Service { id: "azure", label: "Microsoft Azure Speech", uses: &[Use::CloudTts], needs: Needs::Key },
    Service { id: "google_tts", label: "Google Cloud Text-to-Speech", uses: &[Use::CloudTts], needs: Needs::Key },
    Service { id: "deepgram", label: "Deepgram", uses: &[Use::CloudTts], needs: Needs::Key },
    Service { id: "tts_compatible", label: "OpenAI-compatible speech server", uses: &[Use::CloudTts], needs: Needs::Key },
];

pub fn service(id: &str) -> Option<&'static Service> {
    SERVICES.iter().find(|s| s.id == id)
}

/// The service whose key a cloud speech provider of this kind uses.
pub fn service_for_tts(kind: Kind) -> &'static str {
    match kind {
        Kind::OpenAi => "openai",
        Kind::OpenAiCompatible => "tts_compatible",
        Kind::ElevenLabs => "elevenlabs",
        Kind::Azure => "azure",
        Kind::Google => "google_tts",
        Kind::Deepgram => "deepgram",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_ids_are_unique_and_every_ai_provider_and_speech_kind_has_one() {
        let mut ids: Vec<&str> = SERVICES.iter().map(|s| s.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), SERVICES.len());
        for key in crate::ai::provider_keys::ALL {
            assert!(service(key).is_some_and(|s| s.uses.contains(&Use::Ai)), "{key} has no key service");
        }
        for kind in Kind::ALL {
            assert!(service(service_for_tts(kind)).is_some_and(|s| s.uses.contains(&Use::CloudTts)), "{kind:?}");
        }
    }

    #[test]
    fn uses_are_read_out_in_words() {
        assert_eq!(service("openai").unwrap().uses_text(), "AI and Cloud TTS");
        assert_eq!(service("anthropic").unwrap().uses_text(), "AI");
        assert_eq!(service("mistral").unwrap().uses_text(), "AI and Cloud OCR");
    }
}
