// Approximate replacement for spaCy's statistical tokenizer+POS tagger,
// which misaki/en.py depends on and which has no ready .NET/ONNX
// equivalent. This is a rule-based approximation, NOT a faithful port —
// it covers the tag distinctions KokoroLexicon actually branches on
// (proper nouns, numbers, a handful of hardcoded function words, broad
// noun/verb/adjective/adverb buckets, punctuation) well enough for typical
// prose, but will misjudge ambiguous words (e.g. heteronyms like "read"
// whose pronunciation depends on tense) more often than spaCy would.

using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;

namespace ScanMaster.Core.Speech.Kokoro;

public static class KokoroPosTagger
{
    private static readonly HashSet<string> Determiners = new(System.StringComparer.OrdinalIgnoreCase)
        { "a", "an", "the", "this", "that", "these", "those", "some", "any", "no", "every", "each" };
    private static readonly HashSet<string> Prepositions = new(System.StringComparer.OrdinalIgnoreCase)
    {
        "in", "on", "at", "by", "for", "with", "about", "against", "between", "into",
        "through", "during", "before", "after", "above", "below", "from", "up", "down",
        "of", "off", "over", "under", "vs", "vs.", "versus",
    };
    private static readonly HashSet<string> Pronouns = new(System.StringComparer.OrdinalIgnoreCase)
        { "i", "you", "he", "she", "it", "we", "they", "me", "him", "her", "us", "them" };
    private static readonly HashSet<string> AdverbSuffixed = new();

    private static readonly Regex WordRe = new(@"^[A-Za-z](?:[A-Za-z'’]*[A-Za-z])?$", RegexOptions.Compiled);

    /// <summary>Assigns a simplified Penn-Treebank-ish tag. <paramref name="isSentenceStart"/>
    /// suppresses the capitalization-implies-proper-noun heuristic for the first word.</summary>
    public static string Tag(string word, bool isSentenceStart)
    {
        if (word.Length == 0) return "";
        if (word == "I") return "PRP";
        if (word.All(char.IsDigit) || Regex.IsMatch(word, @"^-?\d[\d,\.]*$")) return "CD";
        if (!WordRe.IsMatch(word)) return PunctTag(word);

        var lower = word.ToLowerInvariant();
        if (lower is "to") return "TO";
        if (Determiners.Contains(lower)) return "DT";
        if (Prepositions.Contains(lower)) return "IN";
        if (Pronouns.Contains(lower)) return "PRP";
        if (lower.EndsWith("ly")) return "RB";
        if (lower.EndsWith("ing") || lower.EndsWith("ed")) return "VBG";

        bool looksProper = char.IsUpper(word[0]) && !isSentenceStart && word != word.ToUpperInvariant();
        if (looksProper) return "NNP";
        if (word == word.ToUpperInvariant() && word.Length > 1) return "NNP"; // acronym-like, spelled letter-by-letter fallback
        return "NN";
    }

    private static string PunctTag(string token) => token switch
    {
        "(" => "-LRB-",
        ")" => "-RRB-",
        "“" => "``",
        "”" or "’’" => "''",
        "\"" => "''",
        "." or "," or ":" or ";" or "!" or "?" => token == "," ? "," : (token == "." ? "." : ":"),
        "$" or "£" or "€" => "$",
        _ => ".",
    };
}
