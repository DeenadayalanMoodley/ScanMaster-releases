// Loads the shared portrait (900x2400) test image used by the Phase 16 NVDA sweep harness --
// the same PNG as scratch_regression\img_tall.png and ScanMaster.WebViewSpike's Phase 11/12
// spike, the exact shape that broke RichEdit arrow-key caret navigation in v2.21.3-2.21.5.
// Kept as a plain base64 text file (Editor\ProseMirror\Resources\tall-image-base64.txt,
// CopyToOutputDirectory) rather than embedded in source, so the asset stays readable/diffable.

using System;
using System.IO;

namespace ScanMaster.App.Editor.ProseMirror;

internal static class TallImageAssets
{
    private static string? _cached;

    public static string PortraitTestImageBase64 =>
        _cached ??= File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "Editor", "ProseMirror", "Resources", "tall-image-base64.txt")).Trim();
}
