// Helpers for detecting and converting SAPI 5 XML inline tags.
//
// SapiTagDialog inserts SAPI 5 XML fragments directly into document text, e.g.:
//   <rate speed="5">fast passage</rate>
//   <silence msec="300"/>
//
// SAPI 5 XML and W3C SSML use different element names and attribute schemes.
// This helper:
//   • detects whether a plain-text string contains any SAPI tags
//   • wraps text in a valid SAPI 5 <speak> root (for Sapi5Engine.SpeakSsmlAsync)
//   • converts the same text to W3C SSML       (for WinRtEngine.SpeakSsmlAsync)
//
// Plain-text segments between tags are XML-escaped in both paths so the
// document text (which may contain '&', '<' etc. outside tags) is valid XML.

using System;
using System.Text;
using System.Text.RegularExpressions;

namespace ScanMaster.Core.Speech;

public static class SpeechTagHelper_Public
{
    public static bool ContainsSapiTags(string text) => SpeechTagHelper.ContainsSapiTags(text);
}

internal static class SpeechTagHelper
{
    // Matches any SAPI 5 opening tag, self-closing tag, or closing tag.
    private static readonly Regex _tagRe = new(
        @"<(?:voice|rate|volume|pitch|silence|emph|spell)(?:\s[^>]*)?>|</(?:voice|rate|volume|pitch|emph|spell)>",
        RegexOptions.Compiled | RegexOptions.IgnoreCase);

    // Per-tag attribute patterns.
    private static readonly Regex _nameRe   = new(@"Name=([^;"">\r\n]+)",   RegexOptions.Compiled | RegexOptions.IgnoreCase);
    private static readonly Regex _speedRe  = new(@"(?:abs)?speed=""?(-?\d+)""?",        RegexOptions.Compiled | RegexOptions.IgnoreCase);
    private static readonly Regex _levelRe  = new(@"(?:relative)?[Ll]evel=""?(-?\d+)""?", RegexOptions.Compiled | RegexOptions.IgnoreCase);
    private static readonly Regex _middleRe = new(@"(?:abs)?middle=""?(-?\d+)""?",       RegexOptions.Compiled | RegexOptions.IgnoreCase);
    private static readonly Regex _msecRe   = new(@"msec=""?(\d+)""?",      RegexOptions.Compiled | RegexOptions.IgnoreCase);

    public static bool ContainsSapiTags(string text) => _tagRe.IsMatch(text);

    /// <summary>
    /// Wraps <paramref name="text"/> in a SAPI 5 &lt;speak&gt; root, XML-escaping
    /// plain-text segments.  SAPI 5 tags already present are emitted verbatim so
    /// <c>SpeechSynthesizer.SpeakSsmlAsync</c> (which accepts SAPI 5 XML) processes them.
    /// </summary>
    public static string ToSapiSpeak(string text)
    {
        var sb = new StringBuilder("<speak>", text.Length + 16);
        AppendConverted(sb, text, ssml: false);
        sb.Append("</speak>");
        return sb.ToString();
    }

    /// <summary>
    /// Converts SAPI 5 tags embedded in <paramref name="text"/> to W3C SSML and
    /// wraps the result in a &lt;speak&gt; root suitable for
    /// <c>SpeechSynthesizer.SynthesizeSsmlToStreamAsync</c>.
    /// </summary>
    public static string ToSsml(string text, string language = "en-US")
    {
        var sb = new StringBuilder(text.Length + 120);
        sb.Append($"<speak version=\"1.0\" xml:lang=\"{language}\" xmlns=\"http://www.w3.org/2001/10/synthesis\">");
        AppendConverted(sb, text, ssml: true);
        sb.Append("</speak>");
        return sb.ToString();
    }

    // ── core transformer ──────────────────────────────────────────────────────

    private static void AppendConverted(StringBuilder sb, string text, bool ssml)
    {
        int pos = 0;
        foreach (Match m in _tagRe.Matches(text))
        {
            // Plain text before this tag — XML-escape it.
            if (m.Index > pos)
                sb.Append(XmlEscape(text[pos..m.Index]));
            pos = m.Index + m.Length;

            sb.Append(ssml ? ToSsmlTag(m.Value) : m.Value);   // SAPI path: verbatim
        }
        if (pos < text.Length)
            sb.Append(XmlEscape(text[pos..]));
    }

    // ── SAPI → SSML tag conversion ────────────────────────────────────────────

    private static string ToSsmlTag(string sapiTag)
    {
        // Strip leading '<' and optional '/' for a simple prefix check.
        string inner = sapiTag.TrimStart('<').ToLowerInvariant();

        // Closing tags
        if (inner.StartsWith("/rate")   || inner.StartsWith("/volume") ||
            inner.StartsWith("/pitch"))  return "</prosody>";
        if (inner.StartsWith("/voice")) return "</voice>";
        if (inner.StartsWith("/emph"))  return "</emphasis>";
        if (inner.StartsWith("/spell")) return "</say-as>";

        // Self-closing: <silence msec="N"/>
        if (inner.StartsWith("silence"))
        {
            int ms = ParseInt(_msecRe, sapiTag, 0);
            return $"<break time=\"{ms}ms\"/>";
        }

        // Opening tags
        if (inner.StartsWith("voice"))
        {
            var nm   = _nameRe.Match(sapiTag);
            string n = nm.Success ? nm.Groups[1].Value.Trim('"', '\'', ' ') : string.Empty;
            return string.IsNullOrEmpty(n)
                ? "<voice>"
                : $"<voice name=\"{XmlEscape(n)}\">";
        }
        if (inner.StartsWith("rate"))
        {
            int spd  = ParseInt(_speedRe, sapiTag, 0);
            string r = spd >= 7 ? "x-fast" : spd >= 3 ? "fast" :
                       spd <= -7 ? "x-slow" : spd <= -3 ? "slow" : "medium";
            return $"<prosody rate=\"{r}\">";
        }
        if (inner.StartsWith("volume"))
        {
            int raw = ParseInt(_levelRe, sapiTag, 100);
            // SAPI relativeLevel is -100..+100 around current; map to 0..100 for SSML.
            int lvl = raw < 0 ? Math.Clamp(100 + raw, 0, 100) : Math.Clamp(raw, 0, 100);
            return $"<prosody volume=\"{lvl}%\">";
        }
        if (inner.StartsWith("pitch"))
        {
            int mid  = ParseInt(_middleRe, sapiTag, 0);
            string p = mid >= 0 ? $"+{mid}st" : $"{mid}st";
            return $"<prosody pitch=\"{p}\">";
        }
        if (inner.StartsWith("emph"))  return "<emphasis level=\"strong\">";
        if (inner.StartsWith("spell")) return "<say-as interpret-as=\"characters\">";

        return string.Empty;   // unknown tag — strip silently
    }

    // ── utilities ─────────────────────────────────────────────────────────────

    private static int ParseInt(Regex re, string text, int fallback)
    {
        var m = re.Match(text);
        return m.Success && int.TryParse(m.Groups[1].Value, out int v) ? v : fallback;
    }

    private static string XmlEscape(string s)
        => s.Replace("&", "&amp;")
            .Replace("<", "&lt;")
            .Replace(">", "&gt;");
}
