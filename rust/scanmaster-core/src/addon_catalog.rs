//! Static catalog of known addons for the Plugin Manager - direct port of
//! `legacy/ScanMaster.Core/Addons/AddonCatalog.cs`. Pure declarative data (real
//! URLs/pinned SHA-256 hashes, transcribed verbatim from the C# source,
//! not re-derived), so this lives in `scanmaster-core` alongside
//! `addon_models`; the actual download/verify/install logic that consumes
//! it lives in `scanmaster-app::addon_manager`.

use crate::addon_models::{AddonCategory, AddonDescriptor, AddonFile};

// Mirrored via DeenadayalanMoodley/ScanMaster-releases (GitHub) instead of the
// canonical https://huggingface.co/Supertone/supertonic-3 - some networks
// block huggingface.co outright, so GitHub Releases is used as a reachable
// host instead. Byte-identical to the original (all 16 files verified
// against the hashes below before upload); OpenRAIL-M licensed, see the
// mirror release notes for attribution.
const SUPERTONIC_BASE_URL: &str = "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases/download/supertonic-assets-v1/";

// All Piper assets (espeak-ng runtime + voice models) are mirrored here for
// the same reason as Supertonic - see the mirror release notes for
// provenance/license attribution.
const PIPER_BASE_URL: &str = "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases/download/piper-assets-v1/";

// Docling (docling-project/docling.rs v1.69.1, built for Windows x64) with its
// int8 layout/TableFormer models, PP-OCR models and pdfium.dll, zipped with
// the files at the zip root. Hosted with the other mirrors so no
// huggingface.co access is needed.
const DOCLING_BASE_URL: &str = "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases/download/docling-assets-v1/";

// Neural Voices: our own speech host (nv-host.exe) and its import tool (nv-manage.exe), built from the
// NeuralVoices SAPI project. Only this program is hosted; the Microsoft voices and Speech SDK are not
// redistributed - they are imported from the user's own NVDA voice add-ons (Plugin Manager, Import voices).
const NEURALVOICES_BASE_URL: &str = "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases/download/neuralvoices-assets-v2/";

// The engine programs of Kokoro, Piper and Supertonic (crate `scanmaster-speech-hosts`), hosted with the other
// mirrors. The speech engines are not part of ScanMaster itself: each add-on is its model files plus this
// program, which ScanMaster starts and talks to over a pipe (see `catalog/ENGINE-HOSTS.md`).
const SPEECH_HOSTS_BASE_URL: &str = "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases/download/speech-hosts-v1/";

/// Phonon's program is released on its own.
const PHONON_HOST_BASE_URL: &str = "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases/download/phonon-host-v2/";

/// `(add-on id, program, SHA-256, bytes, arguments)`; `{dir}` is the add-on's folder.
const ENGINE_HOSTS: &[(&str, &str, &str, u64, &[&str])] = &[
    ("kokoro", "kokoro-host.exe", "cfaf67b93363f5d0a91dc77432f2d4144506850fd304ddc471f97f9f39d8a50f", 52837888, &["--models", "{dir}", "--espeak", "{dir}\\..\\piper"]),
    ("piper", "piper-host.exe", "053dc7f774c4069998539313fcde02dfa33cf993f5b855b820cb5e62915cdaae", 22899200, &["--models", "{dir}"]),
    ("supertonic", "supertonic-host.exe", "76d3dba8d5c2e43f33acd40776e337724d630fa955053ec2ef21b16db08daecc", 23333888, &["--models", "{dir}"]),
    ("phonon", "phonon-host.exe", "03a8c3a351c602d4d3d6e9b53c3b26e5e1ccc59035c8dec7708c89b6c6ba9937", 20693504, &["--models", "{dir}"]),
];

/// The engine program of a built-in speech engine add-on (`kokoro`, `piper`, `supertonic`).
pub fn builtin_engine(id: &str) -> Option<crate::addon_remote::EngineHost> {
    ENGINE_HOSTS.iter().find(|h| h.0 == id).map(|h| crate::addon_remote::EngineHost {
        protocol: crate::addon_remote::ENGINE_PROTOCOL,
        exe: h.1.to_string(),
        args: h.4.iter().map(|a| a.to_string()).collect(),
    })
}

/// The engine program of `id` as a file of its add-on.
pub fn engine_host_file(id: &str) -> Option<AddonFile> {
    let base = if id == "phonon" { PHONON_HOST_BASE_URL } else { SPEECH_HOSTS_BASE_URL };
    ENGINE_HOSTS.iter().find(|h| h.0 == id).map(|h| AddonFile::new(h.1, format!("{base}{}", h.1), h.2))
}

fn with_engine_host(mut addon: AddonDescriptor) -> AddonDescriptor {
    if let (Some(file), Some(host)) = (engine_host_file(&addon.id), ENGINE_HOSTS.iter().find(|h| h.0 == addon.id)) {
        addon.files.push(file);
        addon.estimated_bytes += host.3 as i64;
    }
    addon
}

pub fn all() -> Vec<AddonDescriptor> {
    let mut catalog = vec![
        with_engine_host(build_supertonic()),
        with_engine_host(build_kokoro()),
        with_engine_host(build_piper()),
        build_docling(),
        build_neuralvoices(),
        build_lfm3audio(),
        build_lfm3_accelerator(), with_engine_host(build_phonon()),
    ];
    catalog.extend(PIPER_VOICES.iter().map(|v| build_piper_voice(v.0, v.1, v.2, v.3)));
    catalog.extend(crate::piper_voice_table::PIPER_LANGUAGE_VOICES.iter().map(build_piper_language_voice));
    catalog
}

pub fn find(id: &str) -> Option<AddonDescriptor> {
    all().into_iter().find(|d| d.id.eq_ignore_ascii_case(id))
}

/// `(voice_id, onnx_sha256, json_sha256, onnx_bytes)` - the remaining
/// single-speaker English voices from rhasspy/piper-voices' official
/// voices.json manifest (huggingface.co), downloaded and hash-verified
/// (both size and MD5 against the manifest) before mirroring. Multi-speaker
/// models are intentionally excluded - they need a per-speaker picker UI
/// ScanMaster doesn't have yet.
const PIPER_VOICES: &[(&str, &str, &str, u64)] = &[
    ("en_GB-alan-low", "a1f60584620a2bed203de823d08f5abb336fb15f3d6f33f8c341e3e2cabf5dde", "c8164cc04b6ce102c651ce4a1e788e8429fa638501fca0723860718d4b44637e", 63_104_526),
    ("en_US-amy-low", "a5a91abb7de0f104358a25aded480ddacf1ff0762886325886ec406a2e86aab3", "2250a9a605b8dc35a116717fadc5056695dd809e34a15d02f72a0f52d53d3ebb", 63_104_526),
    ("en_US-amy-medium", "b3a6e47b57b8c7fbe6a0ce2518161a50f59a9cdd8a50835c02cb02bdd6206c18", "95a23eb4d42909d38df73bb9ac7f45f597dbfcde2d1bf9526fdeaf5466977d77", 63_201_294),
    ("en_US-joe-medium", "58afce0321b8d9c46d7cdf9c16500cc55a793b4220212dba6b70fb788b3baf06", "3d6d5410b3795cb1950595247ef8f06190719e6fdbfa3a2356d8ec368e1aad33", 63_201_294),
    ("en_US-kathleen-low", "87adf17f5326bc0782282147a8b9788406236245f0f9b0e68dacb651bc1de8b6", "39ebab88416edce0f63781754651788620cb97b9bb73ddf3c01f28e29a648feb", 63_104_526),
    ("en_US-ryan-high", "b3990d7606e183ec8dbfba70a4607074f162de1a0c412e0180d1ff60bb154eca", "c6d3b98f08315cb4bebf0d49d50fc4ff491b503c64b940cd3d5ca28543b48011", 120_786_792),
    ("en_US-ryan-medium", "abf4c274862564ed647ba0d2c47f8ee7c9b717d27bdad9219100eb310db4047a", "44034c056cb15681b2ad494307c7f3f2e4499d1253c700c711fa0a4607ffe78d", 63_201_294),
    ("en_GB-alan-medium", "0a309668932205e762801f1efc2736cd4b0120329622adf62be09e56339d3330", "c0f0d124e5895c00e7c03b35dcc8287f319a6998a365b182deb5c8e752ee8c1e", 63_201_294),
    ("en_GB-alba-medium", "401369c4a81d09fdd86c32c5c864440811dbdcc66466cde2d64f7133a66ad03b", "aa965a2f02ecced632c2694e1fc72bbff6d65f265fab567ca945918c73dd89f4", 63_201_294),
    ("en_GB-cori-high", "470b4dd634c98f8a4850d7626ffc3dfc90774628eeef6605a6dd8f88f30a5903", "9e7fb5b5671612c22f3c81cbe46c1ae87b031a4632bcb509e499dad6f1e2adec", 114_219_352),
    ("en_GB-cori-medium", "1899f98e5fb8310154f3c2973f4b8a929ba7245e722b3d3a85680b833d95f10d", "e262c16d7f192f69d4edd6b4ef8a5915379e67495fcc402f1ab15eeb33da3d36", 63_531_379),
    ("en_GB-jenny_dioco-medium", "469c630d209e139dd392a66bf4abde4ab86390a0269c1e47b4e5d7ce81526b01", "a9a7a93a317c9a3cb6563e37eb057df9ef09c06188a8a4341b0fcb58cba54dd4", 63_201_294),
    ("en_GB-northern_english_male-medium", "57a219ae8e638873db7d18893304be5069c42868f392bb95c3ff17f0690d0689", "69557ed3d974463453e9b0c09dd99a7ed0e52b8b87b64b357dbeeb2540a97d47", 63_201_294),
    ("en_GB-southern_english_female-low", "f2f37aed1b3a093476f719d1379ba0c0b1b1cf6f1ef99288e2ebf502971a07c3", "a1af43310f8756161506e849a2863d342a98b0853af9e2437581d39e9922d0e5", 63_104_526),
    ("en_US-bryce-medium", "dc9caa6c313199ffb5ac698b6e542fa6cba388aeaf2731e25262e33b9810aef1", "7ceb1bc4af6d4e41b6d1edbb86c67e91e01eaa71f66db4cd0ae92ac704d415be", 63_531_379),
    ("en_US-danny-low", "56a9ae9499e961514f060aac2866cb323a21e5989592fc4f208e56fdc323ab64", "191dea1ba9863199d8ca2e9048f83b219219fb450f62767ee02f1bc4568ce4f4", 63_104_526),
    ("en_US-hfc_female-medium", "914c473788fc1fa8b63ace1cdcdb44588f4ae523d3ab37df1536616835a140b7", "03f1fa0622b80463283592d97aca9f6e89aec345a5c56b7257723e0093c58b6c", 63_201_294),
    ("en_US-hfc_male-medium", "d11e403a02bdf5a670c877b3dc56e0e1c8cece6fb30289586314dffdc0a78cb0", "f66847424aed0bf99ecbb5d7cfde47c0a906f426a0daf7c46f305e7d21afd886", 63_201_294),
    ("en_US-john-medium", "789c6c875726e627ddee93d51d8727859abe9c091c3d141591f4b83c2072e988", "af60f177b6b550f3d7a302720c0fb89e7f94a82b5dca464775ef63b1c69ba09a", 63_531_379),
    ("en_US-kristin-medium", "5849957f929cbf720c258f8458692d6103fff2f0e3d3b19c8259474bb06a18d4", "5681426d4aead22195de70531eeeeddb46493cfaffc5764b2ea3db73428b651c", 63_531_379),
    ("en_US-kusal-medium", "438ae25bb305b2a7f6d632327d6102df25011f793e8222fa9db876e7321df8f3", "ddd3c4dfd8b4f568150c934fb94912dd788d44db87f4f0a328c469d7a6761f41", 63_201_294),
    ("en_US-lessac-low", "f7d01dde371555732c4c314111ac79672b1a5ce2fc19266ab42178fd8df7f375", "45754dfdebb3b8661c3fc564713772deec6e064feeb5b4e9594857dc7305193a", 63_201_294),
    ("en_US-lessac-medium", "5efe09e69902187827af646e1a6e9d269dee769f9877d17b16b1b46eeaaf019f", "efe19c417bed055f2d69908248c6ba650fa135bc868b0e6abb3da181dab690a0", 63_201_294),
    ("en_US-ljspeech-high", "5d4f08ba6a2a48c44592eed3ce56bf85e9de3dd4e20df90541ae68a8310c029a", "7e1f4634af596d83cca997fb7a931ba80b70f8a316a2655ee69c55365e0ace14", 114_199_011),
    ("en_US-ljspeech-medium", "6f52a751e2349abe7a76735eb09dc1875298c77ea2342ffd2fef79ff81b87f22", "141d612cc0a95ed7efc1ca936b845c2364967f2e9217c5dbfcf69fc4d6c65860", 63_531_379),
    ("en_US-norman-medium", "b9739443232a80a59c7d18810dd856899bf16a7964725f5ab81ea49b1351cb71", "6c2db7f558a4a8deb9fe822583c1c5105f6c4e834dd0f9de8ad17a888ee9fe1d", 63_531_379),
    ("en_US-reza_ibrahim-medium", "99f0c31464a2120831ca87d079e10a9a2b3e426cc1ee662d80ff9042df15cd3c", "465ddf1702917fe617b7d69ed81301d6a2f39f083a754bd1cf6db8955d09a381", 63_511_038),
    ("en_US-ryan-low", "8d21a085cc4c0010f1f3e91d5008c8691277ccfa744eb0d747becd33a3444baf", "b27147e56b0525962609f82f58171f4618cbf17c6fb043d7d724ff28cc4aed60", 63_104_526),
    ("en_US-sam-medium", "56417b3b4afe8ec6bb4cabf06e17d67261fdd5bf334592abcfc80052fba11163", "8c7fb47f19683b0b81037c5564f9a5ad4699a9da685e0e5da0a72fd3c3f5c1c4", 62_950_044),
];

fn build_supertonic() -> AddonDescriptor {
    // repo_path keeps the original onnx/ and voice_styles/ subfolder layout
    // for the LOCAL on-disk location (matches SupertonicEngine's expected
    // ModelsRoot layout); the mirror release stores all 16 files flat
    // (GitHub release assets have no subfolder support), so the URL uses
    // just the file name. All 16 hashes were computed directly from the
    // same files that were uploaded to the mirror (not guessed).
    let files: &[(&str, &str)] = &[
        ("onnx/duration_predictor.onnx", "c3eb91414d5ff8a7a239b7fe9e34e7e2bf8a8140d8375ffb14718b1c639325db"),
        ("onnx/text_encoder.onnx", "c7befd5ea8c3119769e8a6c1486c4edc6a3bc8365c67621c881bbb774b9902ff"),
        ("onnx/vector_estimator.onnx", "883ac868ea0275ef0e991524dc64f16b3c0376efd7c320af6b53f5b780d7c61c"),
        ("onnx/vocoder.onnx", "085de76dd8e8d5836d6ca66826601f615939218f90e519f70ee8a36ed2a4c4ba"),
        ("onnx/tts.json", "42078d3aef1cd43ab43021f3c54f47d2d75ceb4e75f627f118890128b06a0d09"),
        ("onnx/unicode_indexer.json", "9bf7346e43883a81f8645c81224f786d43c5b57f3641f6e7671a7d6c493cb24f"),
        ("voice_styles/M1.json", "e35604687f5d23694b8e91593a93eec0e4eca6c0b02bb8ed69139ab2ea6b0a5b"),
        ("voice_styles/M2.json", "b76cbf62bac707c710cf0ae5aba5e31eea1a6339a9734bfae33ab98499534a50"),
        ("voice_styles/M3.json", "ea1ac35ccb91b0d7ecad533a2fbd0eec10c91513d8951e3b25fbba99954e159b"),
        ("voice_styles/M4.json", "ca8eefad4fcd989c9379032ff3e50738adc547eeb5e221b82593a6d7b3bac303"),
        ("voice_styles/M5.json", "dd22b92740314321f8ae11c5e87f8dd60d060f15dd3a632b5adf77f471f77af2"),
        ("voice_styles/F1.json", "bbdec6ee00231c2c742ad05483df5334cab3b52fda3ba38e6a07059c4563dbc2"),
        ("voice_styles/F2.json", "7c722c6a72707b1a77f035d67f0d1351ba187738e06f7683e8c72b1df3477fc6"),
        ("voice_styles/F3.json", "12f6ef2573baa2defa1128069cb59f203e3ab67c92af77b42df8a0e3a2f7c6ab"),
        ("voice_styles/F4.json", "c2fa764c1225a76dfc3e2c73e8aa4f70d9ee48793860eb34c295fff01c2e032b"),
        ("voice_styles/F5.json", "45966e73316415626cf41a7d1c6f3b4c70dbc1ba2bee5c1978ef0ce33244fc8d"),
    ];

    let addon_files = files
        .iter()
        .map(|(repo_path, sha256)| {
            let file_name = repo_path.rsplit('/').next().unwrap_or(repo_path);
            AddonFile::new(*repo_path, format!("{SUPERTONIC_BASE_URL}{file_name}"), *sha256)
        })
        .collect();

    AddonDescriptor {
        id: "supertonic".to_string(),
        display_name: "Supertonic Neural TTS".to_string(),
        category: AddonCategory::SpeechEngine,
        description: "Offline neural voices (5 female + 5 male). Downloads on demand instead of shipping in the installer.".to_string(),
        root_dir: "speech/supertonic".to_string(),
        files: addon_files,
        estimated_bytes: 415 * 1024 * 1024,
        license_note: None,
    }
}

fn build_kokoro() -> AddonDescriptor {
    // Mirrored via thewh1teagle/kokoro-onnx's GitHub releases (MIT wrapper
    // redistributing hexgrad's Apache-2.0 Kokoro-82M weights) -
    // huggingface.co itself wasn't reachable from the machine this was
    // authored on, so this mirror was used instead. Both files were
    // downloaded and hashed directly to pin these values (not guessed).
    const BASE_URL: &str = "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/";

    AddonDescriptor {
        id: "kokoro".to_string(),
        display_name: "Kokoro Neural TTS".to_string(),
        category: AddonCategory::SpeechEngine,
        description: "Offline neural voices in American and British English, Spanish, French, Hindi, Italian and Brazilian Portuguese (plus Japanese, Chinese and approximate isiZulu, isiXhosa and Setswana). Spanish, French, Hindi, Italian and Portuguese need the Piper add-on, which brings espeak-ng. Downloads on demand instead of shipping in the installer.".to_string(),
        root_dir: "speech/kokoro".to_string(),
        files: vec![
            AddonFile::new("kokoro-v1.0.onnx", format!("{BASE_URL}kokoro-v1.0.onnx"), "7d5df8ecf7d4b1878015a32686053fd0eebe2bc377234608764cc0ef3636a6c5"),
            AddonFile::new("voices-v1.0.bin", format!("{BASE_URL}voices-v1.0.bin"), "bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d"),
        ],
        estimated_bytes: 325_532_387 + 28_214_398,
        license_note: None,
    }
}

fn build_piper() -> AddonDescriptor {
    // espeak-ng 1.52.0 Windows runtime, extracted from the official MSI
    // (github.com/espeak-ng/espeak-ng releases). espeak-ng-data.zip is the
    // msi's ~24 MB espeak-ng-data folder, re-zipped for extract-on-install
    // support. Both hashed directly from the files that were uploaded.
    let mut files = vec![
        AddonFile::new("libespeak-ng.dll", format!("{PIPER_BASE_URL}libespeak-ng.dll"), "e737572df0a35a32b7bd444537c661c1c916b13b0b91351030c7f1d531307beb"),
        AddonFile::new("voices/en_US-lessac-high.onnx", format!("{PIPER_BASE_URL}en_US-lessac-high.onnx"), "4cabf7c3a638017137f34a1516522032d4fe3f38228a843cc9b764ddcbcd9e09"),
        AddonFile::new("voices/en_US-lessac-high.onnx.json", format!("{PIPER_BASE_URL}en_US-lessac-high.onnx.json"), "db42b97d9859f257bc1561b8ed980e7fb2398402050a74ddd6cbec931a92412f"),
    ];
    // The zip's own entries are already rooted under "espeak-ng-data/" (it
    // was made by zipping that folder, not its contents), so extract_zip_to
    // targets the addon root itself, not a nested "espeak-ng-data"
    // subfolder - extracting there would double it up.
    let mut data_dict = AddonFile::new("espeak-ng-data/en_dict", format!("{PIPER_BASE_URL}espeak-ng-data.zip"), "006b3d340a8d1dae039b3ac7270e96db3b0cd9aa5cde583dca4cf14d63441fa6");
    data_dict.extract_zip_to = Some(String::new());
    files.insert(1, data_dict);

    AddonDescriptor {
        id: "piper".to_string(),
        display_name: "Piper Neural TTS".to_string(),
        category: AddonCategory::SpeechEngine,
        description: "Offline neural voices (VITS models via espeak-ng phonemization). Includes one starter voice (Lessac, US English, high quality); more voices are available individually via the Plugin Manager.".to_string(),
        root_dir: "speech/piper".to_string(),
        files,
        estimated_bytes: 477_184 + 12_429_296 + 113_895_201 + 4_883,
        license_note: Some("espeak-ng is GPL-3.0-licensed (github.com/espeak-ng/espeak-ng) and is never bundled with ScanMaster's (MIT) installer - this is a separate, user-initiated download, called only via its public C API (not statically linked). Voice models are MIT-licensed (OHF-Voice/piper1-gpl model releases).".to_string()),
    }
}

fn build_neuralvoices() -> AddonDescriptor {
    AddonDescriptor {
        id: "neuralvoices".to_string(),
        display_name: "Neural Voices (Microsoft neural voices)".to_string(),
        category: AddonCategory::SpeechEngine,
        description: "Natural voices in over 100 languages, run from your NVDA Neural Voices add-ons. This installs the speech engine only. Then choose Import voices and pick the folder that holds the Neural Voices driver add-on (NeuralVoicesUA-*.nvda-addon) and the voice add-ons (NeuralVoices-voice-*.nvda-addon). The voices are not downloaded from here.".to_string(),
        root_dir: "speech/neuralvoices".to_string(),
        files: vec![
            AddonFile::new("nv-host.exe", format!("{NEURALVOICES_BASE_URL}nv-host.exe"), "6a694e50b8c8080d7416851b6b70eb7bec902029afd5475cbcd37bc79c956e85"),
            AddonFile::new("nv-manage.exe", format!("{NEURALVOICES_BASE_URL}nv-manage.exe"), "b67980a270e7d998b5bcdfb4448470f25190be2e9847afcbe43d9fe373742f50"),
        ],
        estimated_bytes: 2_314_752 + 521_728,
        license_note: Some("The engine program is hosted here; the Microsoft voices and Speech SDK come from the voice add-ons you already have and stay on your computer.".to_string()),
    }
}

fn build_lfm3audio() -> AddonDescriptor {
    // The model and its audio projector, at the revision the NVDA add-on pins, straight from Liquid AI's
    // Hugging Face repository (LFM Open License v1.0). Both hashes are the add-on's. The helper program and its
    // runtime come from the user's own lfm3Audio-*.nvda-addon (Plugin Manager, Import engine).
    const REVISION: &str = "02355c1a141e464a064f2ab2c276638dbcb7f38a";
    let base = format!("https://huggingface.co/LiquidAI/LFM3-Audio-2B-GGUF/resolve/{REVISION}/");
    AddonDescriptor {
        id: "lfm3audio".to_string(),
        display_name: "LFM3 Audio (Liquid AI)".to_string(),
        category: AddonCategory::SpeechEngine,
        description: "Local multilingual speech from Liquid AI's LFM3 Audio model: 19 languages, a female and a male voice in each, on your graphics card or processor. Install downloads the model (1.4 GB). Then choose Import engine and pick the lfm3Audio-*.nvda-addon file, which holds the speech helper; it is not downloaded from here.".to_string(),
        root_dir: "speech/lfm3audio".to_string(),
        files: vec![
            AddonFile::new(format!("models/{REVISION}/LFM3-Audio-2B-Q4_K_M.gguf"), format!("{base}LFM3-Audio-2B-Q4_K_M.gguf"), "9a773289bd321ed879cd3a76545f6aca506e403851a45fb315420aee45625be2"),
            AddonFile::new(format!("models/{REVISION}/mmproj-LFM3-Audio-2B-Q8_0.gguf"), format!("{base}mmproj-LFM3-Audio-2B-Q8_0.gguf"), "2b6648b1fd48af16aa0877b0592b144d15070783673e038a379fdbc51d40e365"),
        ],
        estimated_bytes: 1_099_626_016 + 303_811_840,
        license_note: Some("The LFM3 Audio model is licensed under the LFM Open License v1.0 (see the model card at huggingface.co/LiquidAI/LFM3-Audio-2B-GGUF). It is downloaded from Liquid AI, not mirrored by ScanMaster.".to_string()),
    }
}

fn build_lfm3_accelerator() -> AddonDescriptor {
    // llama.cpp's CUDA 13.4 build and its CUDA runtime, the files the LFM3 Audio NVDA add-on can download for
    // NVIDIA cards (sizes and hashes are the add-on's). Unpacked beside the model; the engine uses it when it
    // really runs on CUDA and falls back to the bundled Vulkan runtime when it does not.
    const BASE: &str = "https://github.com/ggml-org/llama.cpp/releases/download/b12014/";
    const DIR: &str = "accelerators/llama-b12014-cuda13.4-x64";
    let mut engine = AddonFile::new(format!("{DIR}/ggml-cuda.dll"), format!("{BASE}llama-b12014-bin-win-cuda-13.4-x64.zip"), "dada83d667c19b34fabf1c068472688bf8a755c69dd848f2bb2428dd44b6c469");
    engine.extract_zip_to = Some(DIR.to_string());
    let mut runtime = AddonFile::new(format!("{DIR}/cudart64_13.dll"), format!("{BASE}cudart-llama-bin-win-cuda-13.4-x64.zip"), "738f8c251ac22b70c3ae6f83a10cf222725df0395246a2cf58f32bdb85fbe668");
    runtime.extract_zip_to = Some(DIR.to_string());
    AddonDescriptor {
        id: "lfm3audio-cuda".to_string(),
        display_name: "LFM3 Audio NVIDIA accelerator (optional)".to_string(),
        category: AddonCategory::SpeechEngine,
        description: "Optional for LFM3 Audio on an NVIDIA graphics card: runs the model on CUDA, which is faster than the built-in Vulkan support. Needs a recent NVIDIA driver. If it cannot run, LFM3 Audio falls back to Vulkan by itself. Download is about 590 MB.".to_string(),
        root_dir: "speech/lfm3audio".to_string(),
        files: vec![engine, runtime],
        estimated_bytes: 165_153_256 + 423_535_356,
        license_note: Some("llama.cpp is MIT-licensed; the CUDA runtime files are NVIDIA's and come from the llama.cpp release as the NVDA add-on downloads them.".to_string()),
    }
}

fn build_phonon() -> AddonDescriptor {
    // Only our engine program is downloaded (added by `with_engine_host`). The speech library, the model and the
    // voices come from the user's own phonon-*.nvda-addon (Plugin Manager, Import engine): the model is licensed
    // for non-commercial use only (CC BY-NC 4.0), so it is not redistributed.
    AddonDescriptor {
        id: "phonon".to_string(),
        display_name: "Phonon".to_string(),
        category: AddonCategory::SpeechEngine,
        description: "Offline voices from Gradium's Phonon model: 107 voices in English (British, American and character voices), French, German, Spanish and Portuguese, and ten optional language packs (Arabic, Dutch, Finnish, Hindi, Italian, Japanese, Korean, Norwegian, Polish and Swedish), on your graphics card or processor (it needs AVX2). Install, then choose Import engine and pick the phonon-*.nvda-addon file (and, for the other languages, the phonon-*.zip language packs from the same project); the model is for non-commercial use only.".to_string(),
        root_dir: "speech/phonon".to_string(),
        files: Vec::new(),
        estimated_bytes: 0,
        license_note: Some("The Phonon model is licensed CC BY-NC 4.0 (non-commercial use only); the runtime Apache-2.0/MIT; the voice catalogue Apache-2.0. Only ScanMaster's own engine program is downloaded; the rest is taken from your add-on, with its licences.".to_string()),
    }
}

fn build_docling() -> AddonDescriptor {
    // Extracted into the addon root; `docling-rs.exe` is the file whose
    // presence marks it installed. Must match `ocr_docling::ADDON_ROOT`.
    let mut zip = AddonFile::new(
        "docling-rs.exe",
        format!("{DOCLING_BASE_URL}docling-rs-1.69.1-win-x64.zip"),
        "d1c4945864b649aa4df25eb41bd29643c475c6710d6b9c75440e7a84fb74fd62",
    );
    zip.extract_zip_to = Some(String::new());
    AddonDescriptor {
        id: "docling".to_string(),
        display_name: "Docling document layout".to_string(),
        category: AddonCategory::DocumentTool,
        description: concat!(
            "Offline PDF import that keeps the structure: headings, lists, tables, code, pictures with captions and ",
            "reading order, with running headers and page numbers removed. Works on text PDFs and scans (scans are read ",
            "with Tesseract). Adds \"Docling\" to the PDF Import methods. Needs about 3 GB of free memory while importing."
        )
        .to_string(),
        root_dir: "tools/docling".to_string(),
        files: vec![zip],
        estimated_bytes: 285_296_492,
        license_note: Some(
            concat!(
                "docling.rs is MIT-licensed (github.com/docling-project/docling.rs). Models: Docling layout (Apache-2.0) and ",
                "TableFormer (CDLA-Permissive-2.0 / Apache-2.0) from docling-project, PP-OCR (Apache-2.0); PDFium (BSD-3-Clause)."
            )
            .to_string(),
        ),
    }
}

fn build_piper_voice(voice_id: &str, onnx_sha256: &str, json_sha256: &str, onnx_bytes: u64) -> AddonDescriptor {
    AddonDescriptor {
        id: format!("piper-voice-{}", voice_id.to_lowercase()),
        display_name: format!("Piper voice: {voice_id}"),
        category: AddonCategory::SpeechVoice,
        description: "Additional Piper voice model. Requires the Piper engine addon.".to_string(),
        root_dir: "speech/piper/voices".to_string(),
        files: vec![
            AddonFile::new(format!("{voice_id}.onnx"), format!("{PIPER_BASE_URL}{voice_id}.onnx"), onnx_sha256),
            AddonFile::new(format!("{voice_id}.onnx.json"), format!("{PIPER_BASE_URL}{voice_id}.onnx.json"), json_sha256),
        ],
        estimated_bytes: (onnx_bytes + 4_800) as i64,
        license_note: Some("MIT-licensed (OHF-Voice/piper1-gpl model releases).".to_string()),
    }
}

/// A single-speaker voice of the language collection (`piper_voice_table`): listed by language, with the
/// voice's own licence and its model card installed beside it.
fn build_piper_language_voice(v: &(&str, &str, &str, &str, u64, &str, &str)) -> AddonDescriptor {
    let (voice_id, onnx_sha256, json_sha256, card_sha256, onnx_bytes, label, licence) = *v;
    AddonDescriptor {
        id: format!("piper-voice-{}", voice_id.to_lowercase()),
        display_name: format!("Piper voice: {label}"),
        category: AddonCategory::SpeechVoice,
        description: format!("Piper voice {voice_id}. Requires the Piper engine addon. Licence: {licence}."),
        root_dir: "speech/piper/voices".to_string(),
        files: vec![
            AddonFile::new(format!("{voice_id}.onnx"), format!("{PIPER_BASE_URL}{voice_id}.onnx"), onnx_sha256),
            AddonFile::new(format!("{voice_id}.onnx.json"), format!("{PIPER_BASE_URL}{voice_id}.onnx.json"), json_sha256),
            AddonFile::new(format!("{voice_id}.MODEL_CARD.txt"), format!("{PIPER_BASE_URL}{voice_id}.MODEL_CARD"), card_sha256),
        ],
        estimated_bytes: (onnx_bytes + 8_000) as i64,
        license_note: Some(format!("This voice is licensed {licence}. Its model card, installed beside it, names the dataset and the terms.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_returns_supertonic_kokoro_piper_docling_plus_every_piper_voice() {
        let catalog = all();
        assert_eq!(catalog.len(), 8 + PIPER_VOICES.len() + crate::piper_voice_table::PIPER_LANGUAGE_VOICES.len());
        assert!(catalog.iter().any(|d| d.id == "supertonic"));
        assert!(catalog.iter().any(|d| d.id == "kokoro"));
        assert!(catalog.iter().any(|d| d.id == "piper"));
        assert!(catalog.iter().any(|d| d.id == "piper-voice-en_us-amy-low"));
    }

    #[test]
    fn every_language_voice_is_listed_once_with_a_model_card_and_its_licence() {
        let catalog = all();
        let mut ids = std::collections::HashSet::new();
        for d in &catalog {
            assert!(ids.insert(d.id.clone()), "duplicate {}", d.id);
        }
        let german = catalog.iter().find(|d| d.id == "piper-voice-de_de-thorsten-medium").expect("a German voice");
        assert!(german.display_name.contains("German"), "{}", german.display_name);
        assert_eq!(german.files.len(), 3);
        assert!(german.files[2].relative_path.ends_with(".MODEL_CARD.txt"));
        assert!(german.license_note.as_deref().is_some_and(|n| n.contains("licensed")));
        // The voices the licence forbids us to guess about are not offered.
        assert!(!catalog.iter().any(|d| d.id == "piper-voice-ru_ru-irina-medium"));
        assert_eq!(catalog.iter().filter(|d| d.category == AddonCategory::SpeechVoice).count(), PIPER_VOICES.len() + crate::piper_voice_table::PIPER_LANGUAGE_VOICES.len());
    }

    #[test]
    fn docling_addon_extracts_its_zip_into_tools_docling() {
        let d = find("docling").expect("docling in the catalog");
        assert_eq!(d.root_dir, "tools/docling");
        assert_eq!(d.files.len(), 1);
        assert_eq!(d.files[0].relative_path, "docling-rs.exe");
        assert_eq!(d.files[0].extract_zip_to.as_deref(), Some(""));
        assert_eq!(d.files[0].sha256_hex.as_deref().map(str::len), Some(64));
        assert!(!d.description.contains("  ") && !d.license_note.unwrap().contains("  "), "no stray wrapping spaces");
    }

    #[test]
    fn find_is_case_insensitive_and_returns_none_for_unknown_ids() {
        assert!(find("SUPERTONIC").is_some());
        assert!(find("Kokoro").is_some());
        assert!(find("does-not-exist").is_none());
    }

    #[test]
    fn supertonic_has_16_files_all_with_pinned_hashes() {
        let d = find("supertonic").unwrap();
        assert_eq!(d.files.len(), 17, "16 model files and the engine program");
        assert!(d.files.iter().all(|f| f.sha256_hex.as_deref().is_some_and(|h| h.len() == 64)));
    }

    #[test]
    fn piper_engine_addon_has_the_extract_zip_entry_targeting_its_own_root() {
        let d = find("piper").unwrap();
        let data_entry = d.files.iter().find(|f| f.relative_path == "espeak-ng-data/en_dict").unwrap();
        assert_eq!(data_entry.extract_zip_to.as_deref(), Some(""));
        assert!(data_entry.url.ends_with("espeak-ng-data.zip"));
    }

    #[test]
    fn every_piper_voice_id_round_trips_through_find() {
        for (voice_id, ..) in PIPER_VOICES {
            let expected_id = format!("piper-voice-{}", voice_id.to_lowercase());
            let d = find(&expected_id).unwrap_or_else(|| panic!("catalog missing entry for {expected_id}"));
            assert_eq!(d.category, AddonCategory::SpeechVoice);
            assert_eq!(d.files.len(), 2);
        }
    }
}
