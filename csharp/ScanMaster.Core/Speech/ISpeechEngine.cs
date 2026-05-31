// Speech engine abstraction.
// Mirrors scan_master/speech_engine.py's SAPIEngine and WindowsTTSEngine.
//
// Two concrete engines:
//   Sapi5Engine   — System.Speech.Synthesis (.NET built-in, SAPI5 voices)
//   WinRtEngine   — Windows.Media.SpeechSynthesis WinRT (neural voices: Aria, Jenny, Guy)

using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Speech;

public record VoiceInfo(string Name, string Language, string Gender, string Engine);

public interface ISpeechEngine
{
    string Name      { get; }
    bool   Available { get; }

    IReadOnlyList<VoiceInfo> GetVoices();
    void SetVoice(string name);
    void SetRate(int wordsPerMinute);
    void SetVolume(int percent);

    Task SpeakAsync(string text, CancellationToken ct = default);
    Task SpeakSsmlAsync(string ssml, CancellationToken ct = default);
    void Stop();
}
