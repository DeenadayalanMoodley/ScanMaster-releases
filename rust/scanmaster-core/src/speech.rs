//! Shared speech-engine data types - pure, OS-independent shapes used by
//! every TTS engine module in `scanmaster-app` (SAPI5, WinRT, and future
//! Piper/Kokoro/Supertonic engines), mirroring
//! `legacy/ScanMaster.Core/Speech/ISpeechEngine.cs`'s `VoiceInfo` record. Kept
//! here (not per-engine) so a future unified voice list - matching the C#
//! original's `SpeechManager.GetAllVoices()`, which merges every engine's
//! `GetVoices()` into one list - has one shape to work with rather than a
//! separate ad hoc struct per engine.

/// Mirrors `ScanMaster.Core.Speech.VoiceInfo(string Name, string Language,
/// string Gender, string Engine)` exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceInfo {
    pub name: String,
    pub language: String,
    pub gender: String,
    pub engine: String,
}
