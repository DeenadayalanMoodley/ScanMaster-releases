// Central service for querying and downloading OCR language packs.
// No WPF dependencies — safe to call from Core and App.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Sdcb.PaddleOCR.Models.Online;
using Windows.Media.Ocr;

namespace ScanMaster.Core.Ocr;

public enum LanguagePackStatus { Installed, Available, Downloading, Error }

public record LanguagePack(
    string Engine,
    string Code,
    string DisplayName,
    LanguagePackStatus Status,
    double DownloadProgress = 0);

public class LanguagePackManager
{
    private static readonly HttpClient _http = new()
    {
        DefaultRequestHeaders = { { "User-Agent", "ScanMaster/2.5" } },
        Timeout = TimeSpan.FromSeconds(30),
    };

    // ── PaddleOCR model definitions ──────────────────────────────────────────

    internal record PaddleModelDef(string Code, string Name, OnlineFullModels Model);

    // Wrapping in a method (rather than a field initialiser) prevents a
    // TypeInitializationException on the whole class if Sdcb native libraries
    // are not yet present or Settings.GlobalModelDirectory is not initialised.
    private static readonly PaddleModelDef[] PaddleDefs = CreatePaddleDefs();

    private static PaddleModelDef[] CreatePaddleDefs()
    {
        try
        {
            return
            [
                new("en",          "English",                  OnlineFullModels.EnglishV5),
                new("ch",          "Chinese (Simplified)",     OnlineFullModels.ChineseV5),
                new("chinese_cht", "Chinese (Traditional)",    OnlineFullModels.TraditionalChineseV3),
                new("japan",       "Japanese",                 OnlineFullModels.JapanV4),
                new("korean",      "Korean",                   OnlineFullModels.KoreanV5),
                new("arabic",      "Arabic / Persian / Urdu",  OnlineFullModels.ArabicV5),
                new("latin",       "Latin (Fr/De/Es/It/Pt…)",  OnlineFullModels.LatinV5),
                new("cyrillic",    "Cyrillic",                 OnlineFullModels.CyrillicV5),
                new("eslav",       "East Slavic (Ru/Uk/Be)",   OnlineFullModels.EastSlavicV5),
                new("devanagari",  "Devanagari (Hi/Mr/Ne)",    OnlineFullModels.DevanagariV5),
                new("greek",       "Greek",                    OnlineFullModels.GreekV5),
                new("tamil",       "Tamil",                    OnlineFullModels.TamilV5),
                new("telugu",      "Telugu",                   OnlineFullModels.TeluguV5),
                new("thai",        "Thai",                     OnlineFullModels.ThaiV5),
                new("kannadda",    "Kannada",                  OnlineFullModels.KannadaV4),
            ];
        }
        catch
        {
            // Sdcb native libs not available or model directory not initialised.
            // Return empty array so Tesseract/Windows OCR continue to work.
            return Array.Empty<PaddleModelDef>();
        }
    }

    // ── Windows OCR known languages ──────────────────────────────────────────

    private static readonly (string Code, string Name)[] WindowsOcrKnown =
    [
        ("en",      "English"),
        ("en-US",   "English (US)"),
        ("en-GB",   "English (UK)"),
        ("fr",      "French"),
        ("de",      "German"),
        ("es",      "Spanish"),
        ("it",      "Italian"),
        ("pt",      "Portuguese"),
        ("nl",      "Dutch"),
        ("ru",      "Russian"),
        ("zh-Hans", "Chinese (Simplified)"),
        ("zh-Hant", "Chinese (Traditional)"),
        ("ja",      "Japanese"),
        ("ko",      "Korean"),
        ("ar",      "Arabic"),
        ("hi",      "Hindi"),
        ("pl",      "Polish"),
        ("cs",      "Czech"),
        ("da",      "Danish"),
        ("fi",      "Finnish"),
        ("sv",      "Swedish"),
        ("nb",      "Norwegian"),
        ("hu",      "Hungarian"),
        ("tr",      "Turkish"),
        ("uk",      "Ukrainian"),
        ("el",      "Greek"),
        ("he",      "Hebrew"),
        ("th",      "Thai"),
        ("vi",      "Vietnamese"),
        ("id",      "Indonesian"),
        ("ms",      "Malay"),
        ("ro",      "Romanian"),
        ("sk",      "Slovak"),
        ("sl",      "Slovenian"),
        ("hr",      "Croatian"),
        ("bg",      "Bulgarian"),
        ("ca",      "Catalan"),
        ("et",      "Estonian"),
        ("lv",      "Latvian"),
        ("lt",      "Lithuanian"),
    ];

    // ── Tesseract display name lookup ────────────────────────────────────────

    private static readonly Dictionary<string, string> TessNames = new(StringComparer.OrdinalIgnoreCase)
    {
        { "afr", "Afrikaans" },         { "amh", "Amharic" },
        { "ara", "Arabic" },            { "asm", "Assamese" },
        { "aze", "Azerbaijani" },       { "bel", "Belarusian" },
        { "ben", "Bengali" },           { "bod", "Tibetan" },
        { "bos", "Bosnian" },           { "bre", "Breton" },
        { "bul", "Bulgarian" },         { "cat", "Catalan" },
        { "ceb", "Cebuano" },           { "ces", "Czech" },
        { "chi_sim", "Chinese (Simplified)" }, { "chi_tra", "Chinese (Traditional)" },
        { "chr", "Cherokee" },          { "cos", "Corsican" },
        { "cym", "Welsh" },             { "dan", "Danish" },
        { "deu", "German" },            { "div", "Dhivehi" },
        { "dzo", "Dzongkha" },          { "ell", "Greek" },
        { "eng", "English" },           { "enm", "English (Middle)" },
        { "epo", "Esperanto" },         { "est", "Estonian" },
        { "eus", "Basque" },            { "fao", "Faroese" },
        { "fas", "Persian" },           { "fil", "Filipino" },
        { "fin", "Finnish" },           { "fra", "French" },
        { "frk", "Frankish" },          { "frm", "French (Middle)" },
        { "fry", "Western Frisian" },   { "gla", "Scottish Gaelic" },
        { "gle", "Irish" },             { "glg", "Galician" },
        { "grc", "Ancient Greek" },     { "guj", "Gujarati" },
        { "hat", "Haitian Creole" },    { "heb", "Hebrew" },
        { "hin", "Hindi" },             { "hrv", "Croatian" },
        { "hun", "Hungarian" },         { "hye", "Armenian" },
        { "iku", "Inuktitut" },         { "ind", "Indonesian" },
        { "isl", "Icelandic" },         { "ita", "Italian" },
        { "ita_old", "Italian (Old)" }, { "jav", "Javanese" },
        { "jpn", "Japanese" },          { "kan", "Kannada" },
        { "kat", "Georgian" },          { "kaz", "Kazakh" },
        { "khm", "Khmer" },             { "kir", "Kyrgyz" },
        { "kmr", "Kurdish (Kurmanji)" },{ "kor", "Korean" },
        { "lao", "Lao" },               { "lat", "Latin" },
        { "lav", "Latvian" },           { "lit", "Lithuanian" },
        { "ltz", "Luxembourgish" },     { "mal", "Malayalam" },
        { "mar", "Marathi" },           { "mkd", "Macedonian" },
        { "mlt", "Maltese" },           { "mon", "Mongolian" },
        { "mri", "Maori" },             { "msa", "Malay" },
        { "mya", "Burmese" },           { "nep", "Nepali" },
        { "nld", "Dutch" },             { "nor", "Norwegian" },
        { "oci", "Occitan" },           { "ori", "Odia" },
        { "pan", "Punjabi" },           { "pol", "Polish" },
        { "por", "Portuguese" },        { "pus", "Pashto" },
        { "ron", "Romanian" },          { "rus", "Russian" },
        { "san", "Sanskrit" },          { "sin", "Sinhala" },
        { "slk", "Slovak" },            { "slv", "Slovenian" },
        { "snd", "Sindhi" },            { "spa", "Spanish" },
        { "spa_old", "Spanish (Old)" }, { "sqi", "Albanian" },
        { "srp", "Serbian" },           { "srp_latn", "Serbian (Latin)" },
        { "sun", "Sundanese" },         { "swa", "Swahili" },
        { "swe", "Swedish" },           { "syr", "Syriac" },
        { "tam", "Tamil" },             { "tat", "Tatar" },
        { "tel", "Telugu" },            { "tgk", "Tajik" },
        { "tha", "Thai" },              { "tir", "Tigrinya" },
        { "ton", "Tonga" },             { "tur", "Turkish" },
        { "uig", "Uyghur" },            { "ukr", "Ukrainian" },
        { "urd", "Urdu" },              { "uzb", "Uzbek" },
        { "vie", "Vietnamese" },        { "yid", "Yiddish" },
        { "yor", "Yoruba" },
    };

    // ── Windows OCR ──────────────────────────────────────────────────────────

    public static string WindowsSettingsUri => "ms-settings:regionlanguage";

    public IReadOnlyList<LanguagePack> GetWindowsPacks()
    {
        HashSet<string> installed;
        try
        {
            installed = OcrEngine.AvailableRecognizerLanguages
                .Select(l => l.LanguageTag)
                .ToHashSet(StringComparer.OrdinalIgnoreCase);
        }
        catch
        {
            installed = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        }

        return WindowsOcrKnown
            .Select(e => new LanguagePack(
                Engine:      "windows",
                Code:        e.Code,
                DisplayName: e.Name,
                Status:      IsWindowsLangInstalled(e.Code, installed)
                                 ? LanguagePackStatus.Installed
                                 : LanguagePackStatus.Available))
            .ToList()
            .AsReadOnly();
    }

    // Windows returns BCP-47 tags that may be more specific than our known codes.
    // e.g. we store "en" but Windows may report "en-US". Match if the installed
    // tag starts with our code (exact or region-specific) or vice-versa.
    private static bool IsWindowsLangInstalled(string knownCode, HashSet<string> installed)
    {
        if (installed.Contains(knownCode)) return true;
        // Check if any installed tag is a regional variant of the known code,
        // e.g. installed="en-US" matches known="en".
        foreach (var tag in installed)
        {
            if (tag.StartsWith(knownCode + "-", StringComparison.OrdinalIgnoreCase))
                return true;
            // Also match more specific known codes against less specific installed tags,
            // e.g. known="en-US" against installed="en".
            if (knownCode.StartsWith(tag + "-", StringComparison.OrdinalIgnoreCase))
                return true;
        }
        return false;
    }

    // ── Tesseract ────────────────────────────────────────────────────────────

    private IReadOnlyList<string>? _tessGithubCache;

    public async Task<IReadOnlyList<LanguagePack>> GetTesseractPacksAsync(
        CancellationToken ct = default)
    {
        var installed = GetInstalledTesseractCodes();
        List<string> available;
        try
        {
            const string url = "https://api.github.com/repos/tesseract-ocr/tessdata_fast/git/trees/HEAD";
            var json = await _http.GetStringAsync(url, ct);
            using var doc = JsonDocument.Parse(json);
            available = doc.RootElement
                .GetProperty("tree")
                .EnumerateArray()
                .Select(e => e.GetProperty("path").GetString() ?? "")
                .Where(p => p.EndsWith(".traineddata", StringComparison.OrdinalIgnoreCase))
                .Select(p => Path.GetFileNameWithoutExtension(p))
                .OrderBy(c => c)
                .ToList();
            _tessGithubCache = available;
        }
        catch
        {
            available = _tessGithubCache?.ToList() ?? new List<string>();
            foreach (var c in installed.Where(c => !available.Contains(c)))
                available.Add(c);
            available.Sort();
        }

        return available
            .Select(code => new LanguagePack(
                Engine:      "tesseract",
                Code:        code,
                DisplayName: TessNames.TryGetValue(code, out var n) ? n : code,
                Status:      installed.Contains(code)
                                 ? LanguagePackStatus.Installed
                                 : LanguagePackStatus.Available))
            .ToList()
            .AsReadOnly();
    }

    public async Task DownloadTesseractPackAsync(string langCode,
        IProgress<double>? progress = null, CancellationToken ct = default)
    {
        // Write to UserDataDirectory in installed mode so we don't need UAC
        // elevation; same as TessDataDirectory in portable mode.
        var dest = AppPaths.WritableTessDataDirectory;
        Directory.CreateDirectory(dest);
        var destPath = Path.Combine(dest, $"{langCode}.traineddata");
        var tmpPath  = destPath + ".tmp";

        var url = $"https://github.com/tesseract-ocr/tessdata_fast/raw/main/{langCode}.traineddata";
        using var response = await _http.GetAsync(url, HttpCompletionOption.ResponseHeadersRead, ct);
        response.EnsureSuccessStatusCode();

        var total    = response.Content.Headers.ContentLength ?? -1L;
        var received = 0L;

        await using var stream = await response.Content.ReadAsStreamAsync(ct);
        await using var file   = File.Create(tmpPath);

        var buf = new byte[81920];
        int read;
        while ((read = await stream.ReadAsync(buf, ct)) > 0)
        {
            await file.WriteAsync(buf.AsMemory(0, read), ct);
            received += read;
            if (total > 0) progress?.Report((double)received / total);
        }

        await file.FlushAsync(ct);
        file.Close();

        // Reject truncated downloads, then verify integrity (server-advertised
        // LFS hash when present) before promoting the temp file into tessdata.
        if (total > 0 && received != total)
        {
            try { File.Delete(tmpPath); } catch { /* best-effort */ }
            throw new IOException(
                $"Incomplete download for {langCode}.traineddata: expected {total} bytes, got {received}.");
        }
        var serverSha = Net.DownloadVerifier.ServerAdvertisedSha256(response.Headers);
        Net.DownloadVerifier.Verify(tmpPath, pinnedSha256: null, serverSha, $"{langCode}.traineddata");

        if (File.Exists(destPath)) File.Delete(destPath);
        File.Move(tmpPath, destPath);
        progress?.Report(1.0);
    }

    private static HashSet<string> GetInstalledTesseractCodes()
    {
        // Bundled traineddata lives at HomeDirectory\tools\tesseract\tessdata\;
        // user-downloaded packs live at UserDataDirectory\tessdata\ in installed
        // mode (same folder as bundled in portable mode). Scan both.
        var codes = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var dir in new[] { AppPaths.TessDataDirectory, AppPaths.WritableTessDataDirectory })
        {
            if (!Directory.Exists(dir)) continue;
            foreach (var f in Directory.GetFiles(dir, "*.traineddata"))
                codes.Add(Path.GetFileNameWithoutExtension(f));
        }
        return codes;
    }

    // ── PaddleOCR ────────────────────────────────────────────────────────────

    public IReadOnlyList<LanguagePack> GetPaddlePacks()
        => PaddleDefs
            .Select(d => new LanguagePack(
                Engine:      "paddle",
                Code:        d.Code,
                DisplayName: d.Name,
                Status:      IsPaddleModelInstalled(d)
                                 ? LanguagePackStatus.Installed
                                 : LanguagePackStatus.Available))
            .ToList()
            .AsReadOnly();

    public async Task DownloadPaddlePackAsync(string langCode,
        IProgress<double>? progress = null, CancellationToken ct = default)
    {
        var def = PaddleDefs.FirstOrDefault(d => d.Code == langCode);
        if (def is null) throw new NotSupportedException($"Unknown PaddleOCR language: {langCode}");
        progress?.Report(0.1);
        // DownloadAsync checks for existing files and skips re-download if present
        await Task.Run(() => def.Model.DownloadAsync().GetAwaiter().GetResult(), ct);
        progress?.Report(1.0);
    }

    public static bool IsPaddleModelInstalled(string langCode)
    {
        var def = PaddleDefs.FirstOrDefault(d => d.Code == langCode);
        return def is not null && IsPaddleModelInstalled(def);
    }

    private static bool IsPaddleModelInstalled(PaddleModelDef def)
        => Directory.Exists(def.Model.DetModel.RootDirectory);

    internal static PaddleModelDef? GetPaddleDef(string langCode)
        => PaddleDefs.FirstOrDefault(d => d.Code == langCode);

    // ── Installed packs for combo boxes ─────────────────────────────────────

    public IReadOnlyList<LanguagePack> GetInstalledPacks(string engine)
        => engine.ToLowerInvariant() switch
        {
            "tesseract" => GetInstalledTesseractPacks(),
            "paddle"    => GetPaddlePacks().Where(p => p.Status == LanguagePackStatus.Installed).ToList().AsReadOnly(),
            _           => GetWindowsPacks().Where(p => p.Status == LanguagePackStatus.Installed).ToList().AsReadOnly(),
        };

    private static IReadOnlyList<LanguagePack> GetInstalledTesseractPacks()
        => GetInstalledTesseractCodes()
            .OrderBy(c => c)
            .Select(code => new LanguagePack(
                Engine:      "tesseract",
                Code:        code,
                DisplayName: TessNames.TryGetValue(code, out var n) ? n : code,
                Status:      LanguagePackStatus.Installed))
            .ToList()
            .AsReadOnly();
}
