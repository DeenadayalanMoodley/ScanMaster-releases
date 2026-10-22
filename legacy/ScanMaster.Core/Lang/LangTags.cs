// Maps ScanMaster's document/spell language tags (see PreferencesDialog.DocLanguages)
// to the codes external engines expect:
//   - BCP-47 with a region for WPF's native spell checker (it needs e.g. "en-US").
//   - LanguageTool language codes for the grammar checker.

using System;
using System.Collections.Generic;

namespace ScanMaster.Core.Lang;

public static class LangTags
{
    // App tag -> BCP-47 (region-qualified where the OS spell engine expects it).
    private static readonly Dictionary<string, string> Bcp47 = new(StringComparer.OrdinalIgnoreCase)
    {
        ["en"] = "en-US", ["en-US"] = "en-US", ["en-GB"] = "en-GB",
        ["af"] = "af-ZA", ["ar"] = "ar-SA", ["zh"] = "zh-CN", ["fr"] = "fr-FR",
        ["de"] = "de-DE", ["hi"] = "hi-IN", ["it"] = "it-IT", ["ja"] = "ja-JP",
        ["ko"] = "ko-KR", ["nl"] = "nl-NL", ["pl"] = "pl-PL", ["pt"] = "pt-PT",
        ["ru"] = "ru-RU", ["es"] = "es-ES", ["sv"] = "sv-SE", ["tr"] = "tr-TR",
    };

    // App tag -> LanguageTool language code.
    private static readonly Dictionary<string, string> LtCode = new(StringComparer.OrdinalIgnoreCase)
    {
        ["en"] = "en-US", ["en-US"] = "en-US", ["en-GB"] = "en-GB",
        ["af"] = "af", ["ar"] = "ar", ["zh"] = "zh-CN", ["fr"] = "fr",
        ["de"] = "de-DE", ["hi"] = "hi", ["it"] = "it", ["ja"] = "ja-JP",
        ["ko"] = "ko", ["nl"] = "nl", ["pl"] = "pl-PL", ["pt"] = "pt-PT",
        ["ru"] = "ru-RU", ["es"] = "es", ["sv"] = "sv", ["tr"] = "tr",
    };

    public static string ToBcp47(string? appTag)
        => appTag is not null && Bcp47.TryGetValue(appTag, out var v) ? v
           : string.IsNullOrWhiteSpace(appTag) ? "en-US" : appTag;

    public static string ToLanguageToolCode(string? appTag)
        => appTag is not null && LtCode.TryGetValue(appTag, out var v) ? v
           : string.IsNullOrWhiteSpace(appTag) ? "en-US" : appTag;
}
