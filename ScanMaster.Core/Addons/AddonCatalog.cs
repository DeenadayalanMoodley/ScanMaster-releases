// Static catalog of known addons for the Plugin Manager. Supertonic is the
// first fully-functional entry (converted from a bundled installer
// component to an on-demand download in v2.16.0). Kokoro's model/voice
// files are real, verified, downloadable assets (mirrored via GitHub
// releases, see BuildKokoro) — but no ISpeechEngine consumes them yet: raw
// Kokoro ONNX inference requires phonemizing text (the model expects
// phoneme ids, not raw characters), and its own maintainers recommend the
// "misaki" G2P package or espeak-ng for that — neither is wired into
// ScanMaster. That's a separate, real integration task (comparable in size
// to Piper's native-library problem), not something a model download
// unblocks by itself. Piper is a NotAvailable placeholder — it requires a
// separately-built native library (see PiperInterop.cs) that doesn't exist
// in this build.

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

    private static AddonDescriptor[] BuildCatalog() =>
    [
        BuildSupertonic(),
        BuildKokoro(),
        new AddonDescriptor(
            Id: "piper",
            DisplayName: "Piper Neural TTS",
            Category: AddonCategory.SpeechEngine,
            Description: "Piper (GPLv3) requires a separately-built native engine " +
                         "that isn't available yet. Not yet downloadable.",
            RootDir: Path.Combine("speech", "piper"),
            Files: [],
            EstimatedBytes: 0,
            LicenseNote: "Piper is GPLv3-licensed. It is never bundled with ScanMaster " +
                         "(MIT) — installing it here would be a separate, user-initiated " +
                         "download once it's available."),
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
        //
        // Downloading these files does NOT make Kokoro speak yet — see the
        // class-level comment above. No ISpeechEngine reads them until a
        // phonemizer (misaki or espeak-ng) is wired into ScanMaster.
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
            Description: "Model files only, for now — downloading these does not add a " +
                         "working voice yet. Kokoro needs its own phonemizer wired into " +
                         "ScanMaster before an engine can use them; that integration is " +
                         "planned for a future release.",
            RootDir: Path.Combine("speech", "kokoro"),
            Files: files,
            EstimatedBytes: 325_532_387L + 28_214_398L);
    }
}
