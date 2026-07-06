// Ported from misaki/en.py's Lexicon class (US English only — ScanMaster's
// default Kokoro voices are American). Apache-2.0 sourced, see
// KokoroLexiconData.cs. Handles dictionary lookup, tag-dependent
// pronunciations, -s/-ed/-ing stemming, number/currency expansion, and
// stress placement. GB (British) support and the "trf"/"sm" spaCy split
// are out of scope — this only mirrors the american-English path.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;

namespace ScanMaster.Core.Speech.Kokoro;

public static class KokoroPhonemeConstants
{
    public const char PrimaryStress = 'ˈ';
    public const char SecondaryStress = 'ˌ';
    public static readonly HashSet<char> Stresses = ['ˌ', 'ˈ'];
    public static readonly HashSet<char> Vowels = new("AIOQWYaiuæɑɒɔəɛɜɪʊʌᵻ");
    public static readonly HashSet<char> Consonants = new("bdfhjklmnpstvwzðŋɡɹɾʃʒʤʧθ");
    public static readonly HashSet<char> UsTaus = new("AIOWYiuæɑəɛɪɹʊʌ");

    /// <summary>Ported from misaki/en.py's apply_stress — moves/clears stress
    /// marks per the numeric "stress" hint (see Lexicon.lookup callers).</summary>
    public static string ApplyStress(string? ps, double? stress)
    {
        if (ps is null) return "";
        string Restress(string s)
        {
            var chars = s.ToCharArray();
            var keys = new double[chars.Length];
            for (int i = 0; i < chars.Length; i++) keys[i] = i;
            for (int i = 0; i < chars.Length; i++)
            {
                if (!Stresses.Contains(chars[i])) continue;
                int j = -1;
                for (int k = i; k < chars.Length; k++)
                    if (Vowels.Contains(chars[k])) { j = k; break; }
                if (j >= 0) keys[i] = j - 0.5;
            }
            return string.Join("", Enumerable.Range(0, chars.Length)
                .OrderBy(i => keys[i]).Select(i => chars[i]));
        }

        if (stress is null) return ps;
        var s = stress.Value;
        if (s < -1)
            return ps.Replace(PrimaryStress.ToString(), "").Replace(SecondaryStress.ToString(), "");
        if (s == -1 || ((s == 0 || s == -0.5) && ps.Contains(PrimaryStress)))
            return ps.Replace(SecondaryStress.ToString(), "").Replace(PrimaryStress, SecondaryStress);
        if ((s == 0 || s == 0.5 || s == 1) && !ps.Any(Stresses.Contains))
        {
            if (!ps.Any(Vowels.Contains)) return ps;
            return Restress(SecondaryStress + ps);
        }
        if (s >= 1 && !ps.Contains(PrimaryStress) && ps.Contains(SecondaryStress))
            return ps.Replace(SecondaryStress, PrimaryStress);
        if (s > 1 && !ps.Any(Stresses.Contains))
        {
            if (!ps.Any(Vowels.Contains)) return ps;
            return Restress(PrimaryStress + ps);
        }
        return ps;
    }
}

public sealed class KokoroLexicon
{
    private static readonly Dictionary<string, (string sing, string plural)> Currencies = new()
    {
        ["$"] = ("dollar", "cent"),
        ["£"] = ("pound", "pence"),
        ["€"] = ("euro", "cent"),
    };
    private static readonly HashSet<string> Ordinals = ["st", "nd", "rd", "th"];
    private static readonly Dictionary<string, string> AddSymbols = new() { ["."] = "dot", ["/"] = "slash" };
    private static readonly Dictionary<string, string> Symbols = new()
    { ["%"] = "percent", ["&"] = "and", ["+"] = "plus", ["@"] = "at" };
    private static readonly HashSet<int> LexiconOrds =
        [39, 45, .. Enumerable.Range(65, 26), .. Enumerable.Range(97, 26)];

    private readonly Dictionary<string, KokoroLexiconEntry> _golds;
    private readonly Dictionary<string, KokoroLexiconEntry> _silvers;

    public KokoroLexicon(Dictionary<string, KokoroLexiconEntry> golds, Dictionary<string, KokoroLexiconEntry> silvers)
    {
        _golds = golds;
        _silvers = silvers;
    }

    private static string ApplyStress(string? ps, double? stress) => KokoroPhonemeConstants.ApplyStress(ps, stress);

    public (string? ps, int rating) GetNNP(string word)
    {
        var letters = new List<string>();
        foreach (var c in word)
        {
            if (!char.IsLetter(c)) continue;
            var key = c.ToString().ToUpperInvariant();
            if (!_golds.TryGetValue(key, out var e) || e.Simple is null) return (null, 0);
            letters.Add(e.Simple);
        }
        var joined = ApplyStress(string.Concat(letters), 0);
        int lastSecondary = joined.LastIndexOf(KokoroPhonemeConstants.SecondaryStress);
        if (lastSecondary < 0) return (joined, 3);
        var result = joined[..lastSecondary] + KokoroPhonemeConstants.PrimaryStress + joined[(lastSecondary + 1)..];
        return (result, 3);
    }

    private (string? ps, int rating) GetSpecialCase(string word, string tag, KokoroTokenContext ctx)
    {
        if (tag == "ADD" && AddSymbols.TryGetValue(word, out var addSym))
            return Lookup(addSym, null, -0.5, ctx);
        if (Symbols.TryGetValue(word, out var sym))
            return Lookup(sym, null, null, ctx);
        if (word.Trim('.').Contains('.') && word.Replace(".", "").All(char.IsLetter) &&
            word.Split('.').OrderByDescending(s => s.Length).First().Length < 3)
            return GetNNP(word);
        if (word == "a" || (word == "A" && tag == "DT"))
            return ("ə", 4);
        if (word == "I" && tag == "PRP")
            return ($"{KokoroPhonemeConstants.SecondaryStress}I", 4);
        if (word is "to" or "To" || (word == "TO" && tag == "TO"))
        {
            if (ctx.FutureVowel is null) return (_golds.TryGetValue("to", out var e1) ? e1.Simple : null, 4);
            return (ctx.FutureVowel == false ? "tə" : "tʊ", 4);
        }
        if (word is "the" or "The" || (word == "THE" && tag == "DT"))
            return (ctx.FutureVowel == true ? "ði" : "ðə", 4);
        if (tag == "IN" && Regex.IsMatch(word, "(?i)^vs\\.?$"))
            return Lookup("versus", null, null, ctx);
        return (null, 0);
    }

    private static string GetParentTag(string tag)
    {
        if (tag.StartsWith("VB")) return "VERB";
        if (tag.StartsWith("NN")) return "NOUN";
        if (tag.StartsWith("ADV") || tag.StartsWith("RB")) return "ADV";
        if (tag.StartsWith("ADJ") || tag.StartsWith("JJ")) return "ADJ";
        return tag;
    }

    public bool IsKnown(string word, string tag)
    {
        if (_golds.ContainsKey(word) || Symbols.ContainsKey(word) || _silvers.ContainsKey(word)) return true;
        if (!word.All(char.IsLetter) || !word.All(c => LexiconOrds.Contains(c))) return false;
        if (word.Length == 1) return true;
        if (word == word.ToUpperInvariant() && _golds.ContainsKey(word.ToLowerInvariant())) return true;
        return word[1..] == word[1..].ToUpperInvariant();
    }

    public (string? ps, int rating) Lookup(string word, string? tag, double? stress, KokoroTokenContext? ctx)
    {
        bool? isNnp = null;
        if (word == word.ToUpperInvariant() && !_golds.ContainsKey(word))
        {
            word = word.ToLowerInvariant();
            isNnp = tag == "NNP";
        }
        KokoroLexiconEntry? entry = null;
        int rating = 4;
        if (_golds.TryGetValue(word, out var g)) entry = g;
        if (entry is null && isNnp != true)
        {
            if (_silvers.TryGetValue(word, out var sv)) { entry = sv; rating = 3; }
        }
        string? ps = null;
        if (entry is not null)
        {
            if (entry.Tagged is not null)
            {
                var t = tag ?? "";
                if (ctx?.FutureVowel is null && entry.Tagged.ContainsKey("None")) t = "None";
                else if (!entry.Tagged.ContainsKey(t)) t = GetParentTag(t);
                ps = entry.Tagged.TryGetValue(t, out var v) ? v : entry.Tagged.GetValueOrDefault("DEFAULT");
            }
            else ps = entry.Simple;
        }
        if (ps is null || (isNnp == true && (ps is null || !ps.Contains(KokoroPhonemeConstants.PrimaryStress))))
        {
            var (nnpPs, nnpRating) = GetNNP(word);
            if (nnpPs is not null) return (nnpPs, nnpRating);
        }
        return (ApplyStress(ps, stress), rating);
    }

    private string? SVerb(string? stem)
    {
        if (string.IsNullOrEmpty(stem)) return null;
        var last = stem[^1];
        if ("ptkfθ".Contains(last)) return stem + "s";
        if ("szʃʒʧʤ".Contains(last)) return stem + "ᵻz"; // US only (no British 'ɪ' branch)
        return stem + "z";
    }

    public (string? ps, int rating) StemS(string word, string tag, double? stress, KokoroTokenContext ctx)
    {
        string? stem = null;
        if (word.Length > 1 && word.EndsWith('s') && !word.EndsWith("ss") && IsKnown(word[..^1], tag))
            stem = word[..^1];
        else if ((word.EndsWith("'s") || (word.Length > 4 && word.EndsWith("es"))) && IsKnown(word[..^2], tag))
            stem = word[..^2];
        else if (word.Length > 4 && word.EndsWith("ies") && IsKnown(word[..^3] + "y", tag))
            stem = word[..^3] + "y";
        else return (null, 0);
        var (stemPs, rating) = Lookup(stem, tag, stress, ctx);
        return (SVerb(stemPs), rating);
    }

    private string? EdVerb(string? stem)
    {
        if (string.IsNullOrEmpty(stem)) return null;
        var last = stem[^1];
        if ("pkfθʃsʧ".Contains(last)) return stem + "t";
        if (last == 'd') return stem + "ᵻd";
        if (last != 't') return stem + "d";
        if (stem.Length < 2) return stem + "ɪd";
        if (KokoroPhonemeConstants.UsTaus.Contains(stem[^2])) return stem[..^1] + "ɾᵻd";
        return stem + "ᵻd";
    }

    public (string? ps, int rating) StemEd(string word, string tag, double? stress, KokoroTokenContext ctx)
    {
        string? stem = null;
        if (word.EndsWith('d') && !word.EndsWith("dd") && IsKnown(word[..^1], tag))
            stem = word[..^1];
        else if (word.EndsWith("ed") && !word.EndsWith("eed") && IsKnown(word[..^2], tag))
            stem = word[..^2];
        else return (null, 0);
        var (stemPs, rating) = Lookup(stem, tag, stress, ctx);
        return (EdVerb(stemPs), rating);
    }

    private string? IngVerb(string? stem)
    {
        if (string.IsNullOrEmpty(stem)) return null;
        if (stem.Length > 1 && stem[^1] == 't' && KokoroPhonemeConstants.UsTaus.Contains(stem[^2]))
            return stem[..^1] + "ɾɪŋ";
        return stem + "ɪŋ";
    }

    public (string? ps, int rating) StemIng(string word, string tag, double? stress, KokoroTokenContext ctx)
    {
        string? stem = null;
        if (word.EndsWith("ing") && IsKnown(word[..^3], tag)) stem = word[..^3];
        else if (word.EndsWith("ing") && IsKnown(word[..^3] + "e", tag)) stem = word[..^3] + "e";
        else if (Regex.IsMatch(word, "([bcdgklmnprstvxz])\\1ing$|cking$") && IsKnown(word[..^4], tag))
            stem = word[..^4];
        else return (null, 0);
        var (stemPs, rating) = Lookup(stem, tag, stress, ctx);
        return (IngVerb(stemPs), rating);
    }

    public (string? ps, int rating) GetWord(string word, string tag, double? stress, KokoroTokenContext ctx)
    {
        var (special, specialRating) = GetSpecialCase(word, tag, ctx);
        if (special is not null) return (special, specialRating);
        if (IsKnown(word, tag)) return Lookup(word, tag, stress, ctx);
        if (word.EndsWith("s'") && IsKnown(word[..^2] + "'s", tag)) return Lookup(word[..^2] + "'s", tag, stress, ctx);
        if (word.EndsWith('\'') && IsKnown(word[..^1], tag)) return Lookup(word[..^1], tag, stress, ctx);

        var (s, r1) = StemS(word, tag, stress, ctx);
        if (s is not null) return (s, r1);
        var (ed, r2) = StemEd(word, tag, stress, ctx);
        if (ed is not null) return (ed, r2);
        var (ing, r3) = StemIng(word, tag, stress ?? 0.5, ctx);
        if (ing is not null) return (ing, r3);
        return (null, 0);
    }

    private static bool IsCurrencyAmount(string word)
    {
        if (!word.Contains('.')) return true;
        if (word.Count(c => c == '.') > 1) return false;
        var cents = word.Split('.')[1];
        return cents.Length < 3 || cents.All(c => c == '0');
    }

    /// <summary>Simplified from misaki's get_number: handles cardinals,
    /// ordinals, simple currency amounts, and plain digit sequences. Complex
    /// cases (phone-number-style digit spelling, mixed decimals) fall back
    /// to reading each digit individually, which is always intelligible
    /// even if less natural than misaki's full heuristics.</summary>
    public (string? ps, int rating) GetNumber(string word, string? currency, bool isHead, string numFlags)
    {
        var suffixMatch = Regex.Match(word, "[a-z']+$");
        var suffix = suffixMatch.Success ? suffixMatch.Value : null;
        var core = suffix is not null ? word[..^suffix.Length] : word;
        var result = new List<(string? ps, int rating)>();
        bool negative = false;
        if (core.StartsWith('-')) { negative = true; core = core[1..]; }

        void AddWords(string phrase)
        {
            foreach (var w in phrase.Split(' ', StringSplitOptions.RemoveEmptyEntries))
                result.Add(Lookup(w, null, w == "point" ? -2 : null, null));
        }

        if (negative) result.Add(Lookup("minus", null, null, null));

        if (currency is not null && Currencies.ContainsKey(currency) && IsCurrencyAmount(core))
        {
            var parts = core.Replace(",", "").Split('.');
            long major = parts.Length > 0 && parts[0].Length > 0 ? long.Parse(parts[0]) : 0;
            long minor = parts.Length > 1 && parts[1].Length > 0 ? long.Parse(parts[1]) : 0;
            var (majorName, minorName) = Currencies[currency];
            bool wroteMajor = false;
            if (major != 0 || minor == 0)
            {
                AddWords(EnglishNumberWords.Cardinal(major));
                var unitWord = major == 1 ? majorName : majorName + "s";
                result.Add(Lookup(unitWord, null, null, null));
                wroteMajor = true;
            }
            if (minor != 0)
            {
                if (wroteMajor) result.Add(Lookup("and", null, null, null));
                AddWords(EnglishNumberWords.Cardinal(minor));
                var unitWord = (minor == 1 && minorName != "pence") ? minorName : minorName + "s";
                if (minorName == "pence") unitWord = "pence";
                result.Add(Lookup(unitWord, null, null, null));
            }
        }
        else if (core.Contains('.'))
        {
            var segments = core.Replace(",", "").Split('.');
            for (int i = 0; i < segments.Length; i++)
            {
                if (i > 0) result.Add(Lookup("point", null, -2, null));
                if (segments[i].Length == 0) continue;
                if (segments[i][0] == '0' || segments[i].Length > 3)
                    foreach (var d in segments[i]) AddWords(EnglishNumberWords.Cardinal(d - '0'));
                else
                    AddWords(EnglishNumberWords.Cardinal(long.Parse(segments[i])));
            }
        }
        else if (core.Length > 0)
        {
            var digitsOnly = core.Replace(",", "");
            if (digitsOnly.Length == 0 || !digitsOnly.All(char.IsDigit))
            {
                return (null, 0);
            }
            long value = long.Parse(digitsOnly);
            if (!isHead && (digitsOnly[0] == '0' || digitsOnly.Length > 3))
            {
                foreach (var d in digitsOnly) AddWords(EnglishNumberWords.Cardinal(d - '0'));
            }
            else if (digitsOnly.Length == 4 && suffix is null && result.Count == 0)
            {
                AddWords(EnglishNumberWords.Year(value));
            }
            else
            {
                AddWords(suffix is not null && Ordinals.Contains(suffix)
                    ? EnglishNumberWords.Ordinal(value)
                    : EnglishNumberWords.Cardinal(value));
            }
        }

        if (result.Count == 0) return (null, 0);
        var joined = string.Join(" ", result.Select(r => r.ps));
        var rating = result.Min(r => r.rating);
        if (suffix is "s" or "'s") return (SVerb(joined), rating);
        if (suffix is "ed" or "'d") return (EdVerb(joined), rating);
        if (suffix == "ing") return (IngVerb(joined), rating);
        return (joined, rating);
    }

    public string? AppendCurrency(string? ps, string? currency)
    {
        if (currency is null) return ps;
        if (!Currencies.TryGetValue(currency, out var names)) return ps;
        var (currencyPs, _) = StemS(names.sing + "s", "", null, new KokoroTokenContext());
        return currencyPs is not null ? $"{ps} {currencyPs}" : ps;
    }

    public static bool IsNumber(string word, bool isHead)
    {
        if (!word.Any(char.IsDigit)) return false;
        string[] suffixes = ["ing", "'d", "ed", "'s", "st", "nd", "rd", "th", "s"];
        var w = word;
        foreach (var s in suffixes)
        {
            if (w.EndsWith(s)) { w = w[..^s.Length]; break; }
        }
        for (int i = 0; i < w.Length; i++)
        {
            var c = w[i];
            if (char.IsDigit(c) || c is ',' or '.') continue;
            if (isHead && i == 0 && c == '-') continue;
            return false;
        }
        return true;
    }

    /// <summary>Ported from misaki's Lexicon.__call__.</summary>
    public (string? ps, int rating) Resolve(KokoroToken t, KokoroTokenContext ctx)
    {
        var word = (t.Alias ?? t.Text).Replace('‘', '\'').Replace('’', '\'');
        double? stress = word == word.ToLowerInvariant() ? null : (word == word.ToUpperInvariant() ? 2 : 0.5);
        var (ps, rating) = GetWord(word, t.Tag, stress, ctx);
        if (ps is not null) return (ApplyStress(AppendCurrency(ps, t.Currency), t.Stress), rating);
        if (IsNumber(word, t.IsHead))
        {
            var (nps, nrating) = GetNumber(word, t.Currency, t.IsHead, t.NumFlags);
            return (ApplyStress(nps, t.Stress), nrating);
        }
        if (!word.All(c => LexiconOrds.Contains(c))) return (null, 0);
        if (word != word.ToLowerInvariant() && (word == word.ToUpperInvariant() || word[1..] == word[1..].ToLowerInvariant()))
        {
            var (ps2, rating2) = GetWord(word.ToLowerInvariant(), t.Tag, stress, ctx);
            if (ps2 is not null) return (ApplyStress(AppendCurrency(ps2, t.Currency), t.Stress), rating2);
        }
        return (null, 0);
    }
}
