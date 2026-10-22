// Minimal English number-to-words converter, standing in for Python's
// num2words package (misaki/en.py uses num2words(int(...)) and
// num2words(..., to='ordinal'|'year')). Covers cardinals, ordinals, and a
// simple year reading (e.g. 1984 -> "nineteen eighty four") — the cases
// KokoroLexicon.GetNumber actually needs. Not a full num2words port (no
// non-English locales, no exotic scales beyond trillion).

using System.Text;

namespace ScanMaster.Core.Speech.Kokoro;

public static class EnglishNumberWords
{
    private static readonly string[] Ones =
    [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
        "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen",
        "seventeen", "eighteen", "nineteen"
    ];

    private static readonly string[] OrdinalOnes =
    [
        "zeroth", "first", "second", "third", "fourth", "fifth", "sixth", "seventh",
        "eighth", "ninth", "tenth", "eleventh", "twelfth", "thirteenth", "fourteenth",
        "fifteenth", "sixteenth", "seventeenth", "eighteenth", "nineteenth"
    ];

    private static readonly string[] Tens =
    [
        "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"
    ];

    private static readonly string[] OrdinalTens =
    [
        "", "", "twentieth", "thirtieth", "fortieth", "fiftieth", "sixtieth",
        "seventieth", "eightieth", "ninetieth"
    ];

    private static readonly (long value, string name)[] Scales =
    [
        (1_000_000_000_000, "trillion"),
        (1_000_000_000, "billion"),
        (1_000_000, "million"),
        (1_000, "thousand"),
    ];

    public static string Cardinal(long n) => Convert(n, ordinal: false);
    public static string Ordinal(long n) => Convert(n, ordinal: true);

    /// <summary>Reads a 4-digit number as a year, e.g. 1984 -> "nineteen
    /// eighty four", 2005 -> "two thousand five", 1900 -> "nineteen hundred".</summary>
    public static string Year(long n)
    {
        if (n < 0) return "minus " + Year(-n);
        if (n is < 1000 or > 9999) return Cardinal(n);
        int high = (int)(n / 100);
        int low = (int)(n % 100);
        if (low == 0) return $"{Cardinal(high)} hundred";
        var lowWords = low < 10 ? $"oh {Cardinal(low)}" : Cardinal(low);
        return $"{Cardinal(high)} {lowWords}";
    }

    public static string Convert(long n, bool ordinal)
    {
        if (n == 0) return ordinal ? OrdinalOnes[0] : Ones[0];
        var sb = new StringBuilder();
        if (n < 0) { sb.Append("minus "); n = -n; }

        var parts = new System.Collections.Generic.List<string>();
        long remaining = n;
        foreach (var (value, name) in Scales)
        {
            if (remaining >= value)
            {
                long count = remaining / value;
                remaining %= value;
                parts.Add($"{ConvertBelowThousand(count, false)} {name}");
            }
        }
        if (remaining > 0 || parts.Count == 0)
        {
            bool lastIsOrdinal = ordinal;
            parts.Add(ConvertBelowThousand(remaining, lastIsOrdinal));
        }
        else if (ordinal && parts.Count > 0)
        {
            // Last scale word needs to become ordinal (e.g. "one thousandth").
            var last = parts[^1];
            parts[^1] = PluralizeScaleToOrdinal(last);
        }

        sb.Append(string.Join(" ", parts));
        return sb.ToString();
    }

    private static string PluralizeScaleToOrdinal(string scalePhrase)
    {
        // "one thousand" -> "one thousandth"
        return scalePhrase + "th";
    }

    private static string ConvertBelowThousand(long n, bool ordinal)
    {
        if (n == 0) return ordinal ? OrdinalOnes[0] : Ones[0];
        var parts = new System.Collections.Generic.List<string>();
        if (n >= 100)
        {
            long hundreds = n / 100;
            n %= 100;
            parts.Add(Ones[hundreds] + " hundred" + (n == 0 && ordinal ? "th" : ""));
        }
        if (n > 0)
        {
            if (n < 20)
                parts.Add(ordinal ? OrdinalOnes[n] : Ones[n]);
            else
            {
                long tens = n / 10;
                long ones = n % 10;
                if (ones == 0)
                    parts.Add(ordinal ? OrdinalTens[tens] : Tens[tens]);
                else
                    // Space, not hyphen: downstream code (KokoroLexicon.GetNumber)
                    // splits on whitespace to look each word up individually in
                    // the pronunciation dictionary — a hyphenated "ninety-nine"
                    // isn't a dictionary key and would fall through to being
                    // spelled out letter-by-letter.
                    parts.Add(Tens[tens] + " " + (ordinal ? OrdinalOnes[ones] : Ones[ones]));
            }
        }
        return string.Join(" ", parts);
    }
}
