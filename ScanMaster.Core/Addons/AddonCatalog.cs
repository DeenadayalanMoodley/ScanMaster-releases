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
    private const string SupertonicBaseUrl =
        "https://huggingface.co/Supertone/supertonic-3/resolve/main/";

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
        // Same file list/hashes previously hardcoded in
        // SupertonicModelDownloader — kept here as the single source of
        // truth now that AddonManager drives the download generically.
        // Large ONNX binaries are LFS-backed and have pinned hashes
        // (via scripts/pin-supertonic-hashes.ps1); small JSON files fall
        // back to the server-advertised hash in DownloadVerifier.
        (string repoPath, string? sha256)[] files =
        [
            ("onnx/duration_predictor.onnx", "c3eb91414d5ff8a7a239b7fe9e34e7e2bf8a8140d8375ffb14718b1c639325db"),
            ("onnx/text_encoder.onnx",       "c7befd5ea8c3119769e8a6c1486c4edc6a3bc8365c67621c881bbb774b9902ff"),
            ("onnx/vector_estimator.onnx",   "883ac868ea0275ef0e991524dc64f16b3c0376efd7c320af6b53f5b780d7c61c"),
            ("onnx/vocoder.onnx",            "085de76dd8e8d5836d6ca66826601f615939218f90e519f70ee8a36ed2a4c4ba"),
            ("onnx/tts.json",                null),
            ("onnx/unicode_indexer.json",    null),
            ("voice_styles/M1.json",         null),
            ("voice_styles/M2.json",         null),
            ("voice_styles/M3.json",         null),
            ("voice_styles/M4.json",         null),
            ("voice_styles/M5.json",         null),
            ("voice_styles/F1.json",         null),
            ("voice_styles/F2.json",         null),
            ("voice_styles/F3.json",         null),
            ("voice_styles/F4.json",         null),
            ("voice_styles/F5.json",         null),
        ];

        var addonFiles = new List<AddonFile>(files.Length);
        foreach (var (repoPath, sha256) in files)
            addonFiles.Add(new AddonFile(repoPath, SupertonicBaseUrl + repoPath, sha256));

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
