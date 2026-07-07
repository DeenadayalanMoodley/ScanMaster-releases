// Static catalog of known addons for the Plugin Manager. Supertonic and
// Kokoro are both fully-functional entries (converted from/never-bundled
// installer components to on-demand downloads). Kokoro's phonemizer is a
// from-scratch C# port of misaki's English G2P (ScanMaster.Core.Speech.
// Kokoro — see KokoroG2P.cs for what's faithfully ported vs. approximated)
// bundled with the app; only the ~354 MB ONNX model + voice styles are the
// separate download here.
//
// Piper uses espeak-ng (GPL-3.0, https://github.com/espeak-ng/espeak-ng) for
// phonemization and ONNX Runtime for the VITS voice model itself — no
// GPL-licensed code is compiled into ScanMaster; libespeak-ng.dll is an
// optional, user-initiated download (like the old PiperInterop.cs plan,
// but that approach needed a separately-built libpiper.dll requiring
// CMake/MSVC/vcpkg that was never available in this environment — this
// implementation instead calls the espeak-ng C API directly, see
// ScanMaster.Core.Speech.Piper.PiperPhonemizer). The "piper" engine addon
// bundles espeak-ng plus one default voice (en_US-lessac-high, MIT
// licensed, from OHF-Voice/piper1-gpl's model releases); the other 7
// voices are separate SpeechVoice addons.

using System;
using System.Collections.Generic;
using System.IO;

namespace ScanMaster.Core.Addons;

public static class AddonCatalog
{
    // Mirrored via DeenadayalanMoodley/ScanMaster-releases (GitHub) instead of the
    // canonical https://huggingface.co/Supertone/supertonic-3 — some
    // networks block huggingface.co outright (confirmed via a user report:
    // browser gets ERR_CONNECTION_CLOSED even though github.com works
    // fine), so GitHub Releases is used as a reachable host instead.
    // Byte-identical to the original (all 16 files verified against the
    // hashes below before upload); OpenRAIL-M licensed, see the mirror
    // release notes for attribution.
    private const string SupertonicBaseUrl =
        "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases/download/supertonic-assets-v1/";

    public static IReadOnlyList<AddonDescriptor> All { get; } = BuildCatalog();

    public static AddonDescriptor? Find(string id)
    {
        foreach (var d in All)
            if (string.Equals(d.Id, id, StringComparison.OrdinalIgnoreCase))
                return d;
        return null;
    }

    // All Piper assets (espeak-ng runtime + voice models) are mirrored here
    // for the same reason as Supertonic — see the mirror release notes for
    // provenance/license attribution.
    private const string PiperBaseUrl =
        "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases/download/piper-assets-v1/";

    private static AddonDescriptor[] BuildCatalog() =>
    [
        BuildSupertonic(),
        BuildKokoro(),
        BuildPiper(),
        BuildPiperVoice("en_GB-alan-low",      "a1f60584620a2bed203de823d08f5abb336fb15f3d6f33f8c341e3e2cabf5dde", "c8164cc04b6ce102c651ce4a1e788e8429fa638501fca0723860718d4b44637e", 63_104_526),
        BuildPiperVoice("en_US-amy-low",       "a5a91abb7de0f104358a25aded480ddacf1ff0762886325886ec406a2e86aab3", "2250a9a605b8dc35a116717fadc5056695dd809e34a15d02f72a0f52d53d3ebb", 63_104_526),
        BuildPiperVoice("en_US-amy-medium",    "b3a6e47b57b8c7fbe6a0ce2518161a50f59a9cdd8a50835c02cb02bdd6206c18", "95a23eb4d42909d38df73bb9ac7f45f597dbfcde2d1bf9526fdeaf5466977d77", 63_201_294),
        BuildPiperVoice("en_US-joe-medium",    "58afce0321b8d9c46d7cdf9c16500cc55a793b4220212dba6b70fb788b3baf06", "3d6d5410b3795cb1950595247ef8f06190719e6fdbfa3a2356d8ec368e1aad33", 63_201_294),
        BuildPiperVoice("en_US-kathleen-low",  "87adf17f5326bc0782282147a8b9788406236245f0f9b0e68dacb651bc1de8b6", "39ebab88416edce0f63781754651788620cb97b9bb73ddf3c01f28e29a648feb", 63_104_526),
        BuildPiperVoice("en_US-ryan-high",     "b3990d7606e183ec8dbfba70a4607074f162de1a0c412e0180d1ff60bb154eca", "c6d3b98f08315cb4bebf0d49d50fc4ff491b503c64b940cd3d5ca28543b48011", 120_786_792),
        BuildPiperVoice("en_US-ryan-medium",   "abf4c274862564ed647ba0d2c47f8ee7c9b717d27bdad9219100eb310db4047a", "44034c056cb15681b2ad494307c7f3f2e4499d1253c700c711fa0a4607ffe78d", 63_201_294),

        // Second batch — the remaining single-speaker English voices from
        // rhasspy/piper-voices' official voices.json manifest (huggingface.co),
        // downloaded and hash-verified (both size and MD5 against the
        // manifest) before mirroring, same as the first batch. Multi-speaker
        // models (en_GB-aru-medium, en_GB-semaine-medium, en_GB-vctk-medium,
        // en_US-arctic-medium, en_US-l2arctic-medium, en_US-libritts-high,
        // en_US-libritts_r-medium) are intentionally excluded — they need a
        // per-speaker picker UI ScanMaster doesn't have yet.
        BuildPiperVoice("en_GB-alan-medium", "0a309668932205e762801f1efc2736cd4b0120329622adf62be09e56339d3330", "c0f0d124e5895c00e7c03b35dcc8287f319a6998a365b182deb5c8e752ee8c1e", 63201294L),
        BuildPiperVoice("en_GB-alba-medium", "401369c4a81d09fdd86c32c5c864440811dbdcc66466cde2d64f7133a66ad03b", "aa965a2f02ecced632c2694e1fc72bbff6d65f265fab567ca945918c73dd89f4", 63201294L),
        BuildPiperVoice("en_GB-cori-high", "470b4dd634c98f8a4850d7626ffc3dfc90774628eeef6605a6dd8f88f30a5903", "9e7fb5b5671612c22f3c81cbe46c1ae87b031a4632bcb509e499dad6f1e2adec", 114219352L),
        BuildPiperVoice("en_GB-cori-medium", "1899f98e5fb8310154f3c2973f4b8a929ba7245e722b3d3a85680b833d95f10d", "e262c16d7f192f69d4edd6b4ef8a5915379e67495fcc402f1ab15eeb33da3d36", 63531379L),
        BuildPiperVoice("en_GB-jenny_dioco-medium", "469c630d209e139dd392a66bf4abde4ab86390a0269c1e47b4e5d7ce81526b01", "a9a7a93a317c9a3cb6563e37eb057df9ef09c06188a8a4341b0fcb58cba54dd4", 63201294L),
        BuildPiperVoice("en_GB-northern_english_male-medium", "57a219ae8e638873db7d18893304be5069c42868f392bb95c3ff17f0690d0689", "69557ed3d974463453e9b0c09dd99a7ed0e52b8b87b64b357dbeeb2540a97d47", 63201294L),
        BuildPiperVoice("en_GB-southern_english_female-low", "f2f37aed1b3a093476f719d1379ba0c0b1b1cf6f1ef99288e2ebf502971a07c3", "a1af43310f8756161506e849a2863d342a98b0853af9e2437581d39e9922d0e5", 63104526L),
        BuildPiperVoice("en_US-bryce-medium", "dc9caa6c313199ffb5ac698b6e542fa6cba388aeaf2731e25262e33b9810aef1", "7ceb1bc4af6d4e41b6d1edbb86c67e91e01eaa71f66db4cd0ae92ac704d415be", 63531379L),
        BuildPiperVoice("en_US-danny-low", "56a9ae9499e961514f060aac2866cb323a21e5989592fc4f208e56fdc323ab64", "191dea1ba9863199d8ca2e9048f83b219219fb450f62767ee02f1bc4568ce4f4", 63104526L),
        BuildPiperVoice("en_US-hfc_female-medium", "914c473788fc1fa8b63ace1cdcdb44588f4ae523d3ab37df1536616835a140b7", "03f1fa0622b80463283592d97aca9f6e89aec345a5c56b7257723e0093c58b6c", 63201294L),
        BuildPiperVoice("en_US-hfc_male-medium", "d11e403a02bdf5a670c877b3dc56e0e1c8cece6fb30289586314dffdc0a78cb0", "f66847424aed0bf99ecbb5d7cfde47c0a906f426a0daf7c46f305e7d21afd886", 63201294L),
        BuildPiperVoice("en_US-john-medium", "789c6c875726e627ddee93d51d8727859abe9c091c3d141591f4b83c2072e988", "af60f177b6b550f3d7a302720c0fb89e7f94a82b5dca464775ef63b1c69ba09a", 63531379L),
        BuildPiperVoice("en_US-kristin-medium", "5849957f929cbf720c258f8458692d6103fff2f0e3d3b19c8259474bb06a18d4", "5681426d4aead22195de70531eeeeddb46493cfaffc5764b2ea3db73428b651c", 63531379L),
        BuildPiperVoice("en_US-kusal-medium", "438ae25bb305b2a7f6d632327d6102df25011f793e8222fa9db876e7321df8f3", "ddd3c4dfd8b4f568150c934fb94912dd788d44db87f4f0a328c469d7a6761f41", 63201294L),
        BuildPiperVoice("en_US-lessac-low", "f7d01dde371555732c4c314111ac79672b1a5ce2fc19266ab42178fd8df7f375", "45754dfdebb3b8661c3fc564713772deec6e064feeb5b4e9594857dc7305193a", 63201294L),
        BuildPiperVoice("en_US-lessac-medium", "5efe09e69902187827af646e1a6e9d269dee769f9877d17b16b1b46eeaaf019f", "efe19c417bed055f2d69908248c6ba650fa135bc868b0e6abb3da181dab690a0", 63201294L),
        BuildPiperVoice("en_US-ljspeech-high", "5d4f08ba6a2a48c44592eed3ce56bf85e9de3dd4e20df90541ae68a8310c029a", "7e1f4634af596d83cca997fb7a931ba80b70f8a316a2655ee69c55365e0ace14", 114199011L),
        BuildPiperVoice("en_US-ljspeech-medium", "6f52a751e2349abe7a76735eb09dc1875298c77ea2342ffd2fef79ff81b87f22", "141d612cc0a95ed7efc1ca936b845c2364967f2e9217c5dbfcf69fc4d6c65860", 63531379L),
        BuildPiperVoice("en_US-norman-medium", "b9739443232a80a59c7d18810dd856899bf16a7964725f5ab81ea49b1351cb71", "6c2db7f558a4a8deb9fe822583c1c5105f6c4e834dd0f9de8ad17a888ee9fe1d", 63531379L),
        BuildPiperVoice("en_US-reza_ibrahim-medium", "99f0c31464a2120831ca87d079e10a9a2b3e426cc1ee662d80ff9042df15cd3c", "465ddf1702917fe617b7d69ed81301d6a2f39f083a754bd1cf6db8955d09a381", 63511038L),
        BuildPiperVoice("en_US-ryan-low", "8d21a085cc4c0010f1f3e91d5008c8691277ccfa744eb0d747becd33a3444baf", "b27147e56b0525962609f82f58171f4618cbf17c6fb043d7d724ff28cc4aed60", 63104526L),
        BuildPiperVoice("en_US-sam-medium", "56417b3b4afe8ec6bb4cabf06e17d67261fdd5bf334592abcfc80052fba11163", "8c7fb47f19683b0b81037c5564f9a5ad4699a9da685e0e5da0a72fd3c3f5c1c4", 62950044L),
    ];

    private static AddonDescriptor BuildSupertonic()
    {
        // repoPath keeps the original onnx/ and voice_styles/ subfolder
        // layout for the LOCAL on-disk location (matches SupertonicEngine's
        // expected ModelsRoot layout); the mirror release stores all 16
        // files flat (GitHub release assets have no subfolder support), so
        // the URL below uses Path.GetFileName(repoPath) instead of repoPath
        // itself. All 16 hashes were computed directly from the same files
        // that were uploaded to the mirror (not guessed) — the 4 ONNX
        // binaries match the values already pinned here from Hugging Face's
        // LFS metadata (scripts/pin-supertonic-hashes.ps1), confirming the
        // mirror is byte-identical to the original.
        (string repoPath, string sha256)[] files =
        [
            ("onnx/duration_predictor.onnx", "c3eb91414d5ff8a7a239b7fe9e34e7e2bf8a8140d8375ffb14718b1c639325db"),
            ("onnx/text_encoder.onnx",       "c7befd5ea8c3119769e8a6c1486c4edc6a3bc8365c67621c881bbb774b9902ff"),
            ("onnx/vector_estimator.onnx",   "883ac868ea0275ef0e991524dc64f16b3c0376efd7c320af6b53f5b780d7c61c"),
            ("onnx/vocoder.onnx",            "085de76dd8e8d5836d6ca66826601f615939218f90e519f70ee8a36ed2a4c4ba"),
            ("onnx/tts.json",                "42078d3aef1cd43ab43021f3c54f47d2d75ceb4e75f627f118890128b06a0d09"),
            ("onnx/unicode_indexer.json",    "9bf7346e43883a81f8645c81224f786d43c5b57f3641f6e7671a7d6c493cb24f"),
            ("voice_styles/M1.json",         "e35604687f5d23694b8e91593a93eec0e4eca6c0b02bb8ed69139ab2ea6b0a5b"),
            ("voice_styles/M2.json",         "b76cbf62bac707c710cf0ae5aba5e31eea1a6339a9734bfae33ab98499534a50"),
            ("voice_styles/M3.json",         "ea1ac35ccb91b0d7ecad533a2fbd0eec10c91513d8951e3b25fbba99954e159b"),
            ("voice_styles/M4.json",         "ca8eefad4fcd989c9379032ff3e50738adc547eeb5e221b82593a6d7b3bac303"),
            ("voice_styles/M5.json",         "dd22b92740314321f8ae11c5e87f8dd60d060f15dd3a632b5adf77f471f77af2"),
            ("voice_styles/F1.json",         "bbdec6ee00231c2c742ad05483df5334cab3b52fda3ba38e6a07059c4563dbc2"),
            ("voice_styles/F2.json",         "7c722c6a72707b1a77f035d67f0d1351ba187738e06f7683e8c72b1df3477fc6"),
            ("voice_styles/F3.json",         "12f6ef2573baa2defa1128069cb59f203e3ab67c92af77b42df8a0e3a2f7c6ab"),
            ("voice_styles/F4.json",         "c2fa764c1225a76dfc3e2c73e8aa4f70d9ee48793860eb34c295fff01c2e032b"),
            ("voice_styles/F5.json",         "45966e73316415626cf41a7d1c6f3b4c70dbc1ba2bee5c1978ef0ce33244fc8d"),
        ];

        var addonFiles = new List<AddonFile>(files.Length);
        foreach (var (repoPath, sha256) in files)
            addonFiles.Add(new AddonFile(repoPath, SupertonicBaseUrl + Path.GetFileName(repoPath), sha256));

        return new AddonDescriptor(
            Id: "supertonic",
            DisplayName: "Supertonic Neural TTS",
            Category: AddonCategory.SpeechEngine,
            Description: "Offline neural voices (5 female + 5 male). Downloads on demand " +
                         "instead of shipping in the installer.",
            RootDir: Path.Combine("speech", "supertonic"),
            Files: addonFiles,
            EstimatedBytes: 415L * 1024 * 1024);
    }

    private static AddonDescriptor BuildKokoro()
    {
        // Mirrored via thewh1teagle/kokoro-onnx's GitHub releases (MIT
        // wrapper redistributing hexgrad's Apache-2.0 Kokoro-82M weights) —
        // huggingface.co itself wasn't reachable from the machine this was
        // authored on, so this mirror was used instead. Both files were
        // downloaded and hashed directly to pin these values (not guessed):
        // kokoro-v1.0.onnx 325,532,387 bytes, voices-v1.0.bin 28,214,398
        // bytes, confirmed 2026-07-06.
        const string baseUrl =
            "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/";

        AddonFile[] files =
        [
            new("kokoro-v1.0.onnx", baseUrl + "kokoro-v1.0.onnx",
                "7d5df8ecf7d4b1878015a32686053fd0eebe2bc377234608764cc0ef3636a6c5"),
            new("voices-v1.0.bin", baseUrl + "voices-v1.0.bin",
                "bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d"),
        ];

        return new AddonDescriptor(
            Id: "kokoro",
            DisplayName: "Kokoro Neural TTS",
            Category: AddonCategory.SpeechEngine,
            Description: "Offline neural voices, 54 voices across US/GB English and other " +
                         "languages (English fully supported; other languages use the " +
                         "underlying model's own phonemes and are unverified). Downloads on " +
                         "demand instead of shipping in the installer.",
            RootDir: Path.Combine("speech", "kokoro"),
            Files: files,
            EstimatedBytes: 325_532_387L + 28_214_398L);
    }

    private static AddonDescriptor BuildPiper()
    {
        // espeak-ng 1.52.0 Windows runtime, extracted from the official MSI
        // (github.com/espeak-ng/espeak-ng releases — huggingface.co-style
        // hosting isn't used here since espeak-ng ships its own Windows
        // installer directly on GitHub). espeak-ng-data.zip is the msi's
        // ~24 MB espeak-ng-data folder, re-zipped for AddonManager's
        // extract-on-install support (441 small dictionary files — too many
        // to enumerate individually here). Both hashed directly from the
        // files that were uploaded, confirmed 2026-07-07.
        AddonFile[] files =
        [
            new("libespeak-ng.dll", PiperBaseUrl + "libespeak-ng.dll",
                "e737572df0a35a32b7bd444537c661c1c916b13b0b91351030c7f1d531307beb"),
            // The zip's own entries are already rooted under "espeak-ng-data/"
            // (it was made by zipping that folder, not its contents), so
            // ExtractZipTo targets the addon root itself, not a nested
            // "espeak-ng-data" subfolder — extracting there would double it up.
            new("espeak-ng-data/en_dict", PiperBaseUrl + "espeak-ng-data.zip",
                "006b3d340a8d1dae039b3ac7270e96db3b0cd9aa5cde583dca4cf14d63441fa6",
                ExtractZipTo: ""),
            new("voices/en_US-lessac-high.onnx", PiperBaseUrl + "en_US-lessac-high.onnx",
                "4cabf7c3a638017137f34a1516522032d4fe3f38228a843cc9b764ddcbcd9e09"),
            new("voices/en_US-lessac-high.onnx.json", PiperBaseUrl + "en_US-lessac-high.onnx.json",
                "db42b97d9859f257bc1561b8ed980e7fb2398402050a74ddd6cbec931a92412f"),
        ];

        return new AddonDescriptor(
            Id: "piper",
            DisplayName: "Piper Neural TTS",
            Category: AddonCategory.SpeechEngine,
            Description: "Offline neural voices (VITS models via espeak-ng phonemization). " +
                         "Includes one starter voice (Lessac, US English, high quality); " +
                         "more voices are available individually via the Plugin Manager.",
            RootDir: Path.Combine("speech", "piper"),
            Files: files,
            EstimatedBytes: 477_184L + 12_429_296L + 113_895_201L + 4_883L,
            LicenseNote: "espeak-ng is GPL-3.0-licensed (github.com/espeak-ng/espeak-ng) and " +
                         "is never bundled with ScanMaster's (MIT) installer — this is a " +
                         "separate, user-initiated download, called only via its public C API " +
                         "(not statically linked). Voice models are MIT-licensed " +
                         "(OHF-Voice/piper1-gpl model releases).");
    }

    private static AddonDescriptor BuildPiperVoice(string voiceId, string onnxSha256, string jsonSha256, long onnxBytes)
    {
        return new AddonDescriptor(
            Id: "piper-voice-" + voiceId.ToLowerInvariant(),
            DisplayName: "Piper voice: " + voiceId,
            Category: AddonCategory.SpeechVoice,
            Description: "Additional Piper voice model. Requires the Piper engine addon.",
            RootDir: Path.Combine("speech", "piper", "voices"),
            Files:
            [
                new(voiceId + ".onnx", PiperBaseUrl + voiceId + ".onnx", onnxSha256),
                new(voiceId + ".onnx.json", PiperBaseUrl + voiceId + ".onnx.json", jsonSha256),
            ],
            EstimatedBytes: onnxBytes + 4_800L,
            LicenseNote: "MIT-licensed (OHF-Voice/piper1-gpl model releases).");
    }
}
