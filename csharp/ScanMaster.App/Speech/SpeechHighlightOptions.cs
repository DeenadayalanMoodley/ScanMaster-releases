namespace ScanMaster.App.Speech;

/// <summary>Configuration for speech highlighting and insertion-pointer tracking.</summary>
public record SpeechHighlightOptions(
    bool   HighlightWord,
    bool   HighlightSentence,
    bool   HighlightParagraph,
    string WordColour,               // "#RRGGBB" default "#FFFF00"
    string SentenceColour,           // "#RRGGBB" default "#FFF0A0"
    string ParagraphColour,          // "#RRGGBB" default "#E8F4FF"
    bool   TrackInsertionPoint       // move caret with each spoken word
)
{
    public static readonly SpeechHighlightOptions Default = new(
        HighlightWord        : true,
        HighlightSentence    : false,
        HighlightParagraph   : false,
        WordColour           : "#FFFF00",
        SentenceColour       : "#FFF0A0",
        ParagraphColour      : "#E8F4FF",
        TrackInsertionPoint  : true
    );
}
