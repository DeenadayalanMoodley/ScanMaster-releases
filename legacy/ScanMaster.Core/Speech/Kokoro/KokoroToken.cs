// Ported from misaki/en.py's MutableToken/TokenContext + subtokenize regex.
// .NET's regex engine supports the same \p{Lu}/\p{Ll}/\p{L} Unicode
// category syntax Python's `regex` module uses, so SubtokenRegex is a
// near-verbatim port.

using System.Collections.Generic;
using System.Text.RegularExpressions;

namespace ScanMaster.Core.Speech.Kokoro;

public sealed class KokoroToken
{
    public string Text;
    public string Tag;
    public string Whitespace;
    public bool IsHead = true;
    public string? Alias;
    public string? Phonemes;
    public double? Stress;
    public string? Currency;
    public string NumFlags = "";
    public bool Prespace;
    public int? Rating;

    public KokoroToken(string text, string tag, string whitespace)
    {
        Text = text;
        Tag = tag;
        Whitespace = whitespace;
    }

    public KokoroToken Clone() => new(Text, Tag, Whitespace)
    {
        IsHead = IsHead, Alias = Alias, Phonemes = Phonemes, Stress = Stress,
        Currency = Currency, NumFlags = NumFlags, Prespace = Prespace, Rating = Rating,
    };

    private static readonly HashSet<char> Diphthongs = new("AIOQWYʤʧ");

    public int StressWeight()
    {
        if (Phonemes is null) return 0;
        int w = 0;
        foreach (var c in Phonemes) w += Diphthongs.Contains(c) ? 2 : 1;
        return w;
    }
}

public sealed class KokoroTokenContext
{
    public bool? FutureVowel;
}

public static class KokoroTokenizer
{
    // Ported verbatim from misaki/en.py's SUBTOKEN_REGEX.
    public static readonly Regex SubtokenRegex = new(
        "^['‘’]+|\\p{Lu}(?=\\p{Lu}\\p{Ll})|(?:^-)?(?:\\d?[,.]?\\d)+|[-_]+|" +
        "['‘’]{2,}|\\p{L}*?(?:['‘’]\\p{L})*?\\p{Ll}(?=\\p{Lu})|" +
        "\\p{L}+(?:['‘’]\\p{L})*|[^-_\\p{L}'‘’\\d]|['‘’]+$",
        RegexOptions.Compiled);

    public static IEnumerable<string> Subtokenize(string word)
    {
        foreach (Match m in SubtokenRegex.Matches(word))
            if (m.Value.Length > 0) yield return m.Value;
    }
}
