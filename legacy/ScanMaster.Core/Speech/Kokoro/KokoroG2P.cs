// Orchestrates text -> phoneme-string conversion, ported from misaki/en.py's
// G2P class (tokenize/retokenize/__call__), minus its spaCy dependency
// (see KokoroPosTagger) and the [text](feature) inline-annotation syntax
// (not needed for reading plain document text). "fallback" (espeak-ng for
// out-of-vocabulary words) is intentionally omitted — this matches
// misaki's own default G2P(fallback=None) behavior, not a simplification:
// unknown words render as U+2753 ('❓'), exactly like upstream's default.

using System.Collections.Generic;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace ScanMaster.Core.Speech.Kokoro;

public sealed class KokoroG2P
{
    private static readonly HashSet<char> SubtokenJunks = new("',-._‘’/");
    private static readonly HashSet<char> Puncts = new(";:,.!?—…\"“”");
    private static readonly HashSet<char> NonQuotePuncts;
    private static readonly HashSet<string> PunctTags = ["-LRB-", "-RRB-", "``", "''", ":", "$", "#", ".", ","];
    private static readonly Dictionary<string, string> PunctTagPhonemes = new()
    {
        ["-LRB-"] = "(", ["-RRB-"] = ")", ["``"] = "“", ["''"] = "”",
    };

    static KokoroG2P()
    {
        NonQuotePuncts = new HashSet<char>(Puncts.Where(p => p is not '"' and not '“' and not '”'));
    }

    private readonly KokoroLexicon _lexicon;
    private readonly string _unk;

    public KokoroG2P(KokoroLexicon lexicon, string unk = "❓")
    {
        _lexicon = lexicon;
        _unk = unk;
    }

    // ── Simplified tokenizer (stand-in for spaCy) ──────────────────────────

    private static readonly Regex WordSplit = new(@"\s+|[^\s]+", RegexOptions.Compiled);

    private List<KokoroToken> Tokenize(string text)
    {
        var raw = new List<(string text, bool isSpace)>();
        foreach (Match m in WordSplit.Matches(text))
            raw.Add((m.Value, m.Value.Length > 0 && char.IsWhiteSpace(m.Value[0])));

        var tokens = new List<KokoroToken>();
        bool sentenceStart = true;
        for (int i = 0; i < raw.Count; i++)
        {
            if (raw[i].isSpace) continue;
            var chunk = raw[i].text;
            var whitespace = (i + 1 < raw.Count && raw[i + 1].isSpace) ? " " : "";
            var pieces = SplitWordAndPunct(chunk).ToList();
            for (int p = 0; p < pieces.Count; p++)
            {
                var piece = pieces[p];
                var last = p == pieces.Count - 1;
                var tag = KokoroPosTagger.Tag(piece, sentenceStart);
                tokens.Add(new KokoroToken(piece, tag, last ? whitespace : ""));
                sentenceStart = piece is "." or "!" or "?";
            }
        }
        return tokens;
    }

    private static IEnumerable<string> SplitWordAndPunct(string chunk)
    {
        // Peel leading/trailing punctuation off a whitespace-delimited chunk,
        // keeping the core (letters/digits/apostrophes/hyphens) as one piece —
        // approximates spaCy's default punctuation splitting.
        int start = 0, end = chunk.Length;
        while (start < end && IsBoundaryPunct(chunk[start])) start++;
        while (end > start && IsBoundaryPunct(chunk[end - 1])) end--;
        for (int i = 0; i < start; i++) yield return chunk[i].ToString();
        if (end > start) yield return chunk[start..end];
        for (int i = end; i < chunk.Length; i++) yield return chunk[i].ToString();
    }

    private static bool IsBoundaryPunct(char c) =>
        !char.IsLetterOrDigit(c) && c != '\'' && c != '’' && c != '-';

    // ── retokenize (ported from misaki/en.py) ──────────────────────────────

    private List<object> Retokenize(List<KokoroToken> tokens)
    {
        var words = new List<object>(); // KokoroToken or List<KokoroToken>
        string? currency = null;
        for (int i = 0; i < tokens.Count; i++)
        {
            var token = tokens[i];
            List<KokoroToken> ts;
            if (token.Alias is null && token.Phonemes is null)
                ts = KokoroTokenizer.Subtokenize(token.Text).Select(t =>
                {
                    var clone = token.Clone();
                    clone.Text = t;
                    clone.Whitespace = "";
                    return clone;
                }).ToList();
            else
                ts = [token];
            if (ts.Count > 0) ts[^1].Whitespace = token.Whitespace;

            for (int j = 0; j < ts.Count; j++)
            {
                var t = ts[j];
                if (t.Alias is not null || t.Phonemes is not null) { /* leave as-is */ }
                else if (t.Tag == "$" && (t.Text is "$" or "£" or "€"))
                {
                    currency = t.Text;
                    t.Phonemes = "";
                    t.Rating = 4;
                }
                else if (t.Tag == ":" && t.Text is "-" or "–")
                {
                    t.Phonemes = "—";
                    t.Rating = 3;
                }
                else if (PunctTags.Contains(t.Tag))
                {
                    t.Phonemes = PunctTagPhonemes.GetValueOrDefault(t.Tag, Puncts.Contains(t.Text.Length == 1 ? t.Text[0] : '\0') ? t.Text : "");
                    t.Rating = 4;
                }
                else if (currency is not null)
                {
                    if (t.Tag != "CD") currency = null;
                    else if (j + 1 == ts.Count && (i + 1 == tokens.Count || tokens[i + 1].Tag != "CD"))
                        t.Currency = currency;
                }
                else if (j > 0 && j < ts.Count - 1 && t.Text == "2" &&
                         char.IsLetter(ts[j - 1].Text[^1]) && char.IsLetter(ts[j + 1].Text[0]))
                {
                    t.Alias = "to";
                }

                if (t.Alias is not null || t.Phonemes is not null)
                {
                    words.Add(t);
                }
                else if (words.Count > 0 && words[^1] is List<KokoroToken> lastList && lastList[^1].Whitespace == "")
                {
                    t.IsHead = false;
                    lastList.Add(t);
                }
                else
                {
                    words.Add(t.Whitespace != "" ? t : new List<KokoroToken> { t });
                }
            }
        }
        return words.Select(w => w is List<KokoroToken> { Count: 1 } single ? (object)single[0] : w).ToList();
    }

    // ── main loop (ported from misaki/en.py's G2P.__call__) ────────────────

    private static KokoroTokenContext TokenContext(KokoroTokenContext ctx, string? ps)
    {
        bool? vowel = ctx.FutureVowel;
        if (!string.IsNullOrEmpty(ps))
        {
            foreach (var c in ps)
            {
                if (KokoroPhonemeConstants.Vowels.Contains(c)) { vowel = true; break; }
                if (KokoroPhonemeConstants.Consonants.Contains(c)) { vowel = false; break; }
                if (NonQuotePuncts.Contains(c)) { vowel = null; break; }
            }
        }
        return new KokoroTokenContext { FutureVowel = vowel };
    }

    private static KokoroToken? MergeTokens(List<KokoroToken> tokens, bool force = false)
    {
        if (!force && tokens.Any(t => t.Alias is not null || t.Phonemes is not null)) return null;
        var text = string.Concat(tokens.Take(tokens.Count - 1).Select(t => t.Text + t.Whitespace)) + tokens[^1].Text;
        var tag = tokens.OrderByDescending(t => t.Text.Sum(c => char.IsUpper(c) ? 2 : 1)).First().Tag;
        var merged = new KokoroToken(text, tag, tokens[^1].Whitespace) { IsHead = tokens[0].IsHead };
        var stresses = tokens.Where(t => t.Stress is not null).Select(t => t.Stress!.Value).Distinct().ToList();
        merged.Stress = stresses.Count == 1 ? stresses[0] : null;
        var currencies = tokens.Where(t => t.Currency is not null).Select(t => t.Currency!).Distinct().ToList();
        merged.Currency = currencies.Count > 0 ? currencies.Max() : null;
        merged.NumFlags = string.Concat(tokens.SelectMany(t => t.NumFlags).Distinct().OrderBy(c => c));
        return merged;
    }

    private void ResolveTokens(List<KokoroToken> tokens)
    {
        var text = string.Concat(tokens.Take(tokens.Count - 1).Select(t => t.Text + t.Whitespace)) + tokens[^1].Text;
        bool prespace = text.Contains(' ') || text.Contains('/') ||
            text.Where(c => !SubtokenJunks.Contains(c)).Select(c => char.IsLetter(c) ? 0 : char.IsDigit(c) ? 1 : 2).Distinct().Count() > 1;
        for (int i = 0; i < tokens.Count; i++)
        {
            var t = tokens[i];
            if (t.Phonemes is null)
            {
                if (i == tokens.Count - 1 && t.Text.Length == 1 && NonQuotePuncts.Contains(t.Text[0]))
                { t.Phonemes = t.Text; t.Rating = 3; }
                else if (t.Text.All(SubtokenJunks.Contains))
                { t.Phonemes = ""; t.Rating = 3; }
            }
            else if (i > 0) t.Prespace = prespace;
        }
        if (prespace) return;
        var indices = tokens.Select((t, i) => (hasPrimary: t.Phonemes is { Length: > 0 } p && p.Contains(KokoroPhonemeConstants.PrimaryStress), weight: t.StressWeight(), i))
            .Where(x => !string.IsNullOrEmpty(tokens[x.i].Phonemes)).ToList();
        if (indices.Count == 2 && tokens[indices[0].i].Text.Length == 1)
        {
            var i = indices[1].i;
            tokens[i].Phonemes = KokoroPhonemeConstants.ApplyStress(tokens[i].Phonemes, -0.5);
            return;
        }
        if (indices.Count < 2 || indices.Count(x => x.hasPrimary) <= (indices.Count + 1) / 2) return;
        foreach (var (_, _, i) in indices.OrderBy(x => x.hasPrimary).ThenBy(x => x.weight).Take(indices.Count / 2))
            tokens[i].Phonemes = KokoroPhonemeConstants.ApplyStress(tokens[i].Phonemes, -0.5);
    }

    public string Phonemize(string text)
    {
        var tokens = Tokenize(text);
        var words = Retokenize(tokens);
        var ctx = new KokoroTokenContext();

        for (int wi = words.Count - 1; wi >= 0; wi--)
        {
            if (words[wi] is KokoroToken single)
            {
                if (single.Phonemes is null)
                    (single.Phonemes, single.Rating) = _lexicon.Resolve(single, ctx);
                ctx = TokenContext(ctx, single.Phonemes);
                continue;
            }

            var group = (List<KokoroToken>)words[wi];
            int left = 0, right = group.Count;
            while (left < right)
            {
                var merged = MergeTokens(group.GetRange(left, right - left));
                var (ps, rating) = merged is null ? (null, 0) : _lexicon.Resolve(merged, ctx);
                if (ps is not null)
                {
                    group[left].Phonemes = ps;
                    group[left].Rating = rating;
                    for (int k = left + 1; k < right; k++) { group[k].Phonemes = ""; group[k].Rating = rating; }
                    ctx = TokenContext(ctx, ps);
                    right = left;
                    left = 0;
                }
                else if (left + 1 < right)
                {
                    left++;
                }
                else
                {
                    right--;
                    var t = group[right];
                    if (t.Phonemes is null && t.Text.All(SubtokenJunks.Contains))
                    { t.Phonemes = ""; t.Rating = 3; }
                    left = 0;
                }
            }
            ResolveTokens(group);
        }

        var sb = new StringBuilder();
        foreach (var w in words)
        {
            var list = w is List<KokoroToken> l ? l : new List<KokoroToken> { (KokoroToken)w };
            foreach (var t in list)
            {
                if (t.Prespace && sb.Length > 0 && !char.IsWhiteSpace(sb[^1]) && !string.IsNullOrEmpty(t.Phonemes))
                    sb.Append(' ');
                sb.Append(t.Phonemes ?? _unk).Append(t.Whitespace);
            }
        }
        return sb.ToString();
    }
}
