// Text -> per-sentence phoneme codepoint lists, using libespeak-ng.dll.
// Ported from piper1-gpl's phonemize_espeak.py (clause loop, (lang) switch
// stripping, terminator punctuation, NFD codepoint decomposition), but
// sourced against espeak_TextToPhonemes instead of
// espeak_TextToPhonemesWithTerminator -- the newer function espeakbridge.c
// calls isn't exported by the stock espeak-ng 1.52.0 Windows DLL (verified
// via GetProcAddress). Terminator punctuation is instead recovered by
// walking back through the original text buffer from the advanced cursor,
// which is exactly the character espeak just consumed to end the clause.

using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;

namespace ScanMaster.Core.Speech.Piper;

public static class PiperPhonemizer
{
    public static string DataRoot => Path.Combine(AppContext.BaseDirectory, "speech", "piper");

    public static bool NativeAvailable =>
        File.Exists(Path.Combine(DataRoot, "libespeak-ng.dll")) &&
        Directory.Exists(Path.Combine(DataRoot, "espeak-ng-data"));

    private static readonly object EspeakLock = new();
    private static int _initialized;
    private static int _resolverRegistered;
    private static readonly Regex LangSwitchPattern = new(@"\([^)]*\)", RegexOptions.Compiled);

    /// <summary>Text to phonemes, one list of individual (NFD-decomposed)
    /// codepoint strings per sentence -- matches
    /// EspeakPhonemizer.phonemize()'s return shape.</summary>
    public static List<List<string>> Phonemize(string espeakVoice, string text)
    {
        lock (EspeakLock)
        {
            EnsureInitialized();

            if (PiperEspeakNg.espeak_SetVoiceByName(espeakVoice) != 0)
                throw new InvalidOperationException($"espeak-ng: unknown voice '{espeakVoice}'");

            var sentences = new List<List<string>>();
            var current = new List<string>();

            var utf8 = Encoding.UTF8.GetBytes(text + "\0");
            var buffer = Marshal.AllocHGlobal(utf8.Length);
            try
            {
                Marshal.Copy(utf8, 0, buffer, utf8.Length);
                var bufferStart = buffer.ToInt64();
                var bufferEnd = buffer + utf8.Length; // points at the terminating NUL
                var cursor = buffer;

                while (cursor != IntPtr.Zero)
                {
                    var resultPtr = PiperEspeakNg.espeak_TextToPhonemes(ref cursor, PiperEspeakNg.CharsUtf8, PiperEspeakNg.PhonemesIpa);
                    var phonemeStr = resultPtr == IntPtr.Zero ? "" : (Marshal.PtrToStringUTF8(resultPtr) ?? "");
                    phonemeStr = LangSwitchPattern.Replace(phonemeStr, "");

                    var scanEnd = cursor == IntPtr.Zero ? bufferEnd : cursor;
                    var offset = (scanEnd.ToInt64() - bufferStart) - 1;
                    char terminatorChar = '\0';
                    while (offset >= 0)
                    {
                        var b = Marshal.ReadByte(buffer, (int)offset);
                        if (b == 0) { offset--; continue; }
                        var c = (char)b;
                        if (char.IsWhiteSpace(c)) { offset--; continue; }
                        terminatorChar = c;
                        break;
                    }

                    var terminatorStr = terminatorChar switch
                    {
                        '.' => ".",
                        '!' => "!",
                        '?' => "?",
                        ',' => ",",
                        ':' => ":",
                        ';' => ";",
                        _ => "",
                    };
                    var endOfSentence = terminatorStr is "." or "!" or "?" || cursor == IntPtr.Zero;

                    phonemeStr += terminatorStr;
                    if (terminatorStr is "," or ":" or ";") phonemeStr += " ";

                    foreach (var c in phonemeStr.Normalize(NormalizationForm.FormD))
                        current.Add(c.ToString());

                    if (endOfSentence)
                    {
                        sentences.Add(current);
                        current = new List<string>();
                    }
                }

                if (current.Count > 0) sentences.Add(current);
                return sentences;
            }
            finally
            {
                Marshal.FreeHGlobal(buffer);
            }
        }
    }

    private static void EnsureInitialized()
    {
        if (_initialized != 0) return;

        RegisterResolver();

        if (!NativeAvailable)
            throw new InvalidOperationException(
                "espeak-ng runtime not installed. Download the Piper addon via Tools > Plugin Manager.");

        var rate = PiperEspeakNg.espeak_Initialize(EspeakAudioOutput.Synchronous, 0, DataRoot, 0);
        if (rate < 0)
            throw new InvalidOperationException("Failed to initialize espeak-ng (libespeak-ng.dll or espeak-ng-data is missing or corrupt).");

        _initialized = 1;
    }

    private static void RegisterResolver()
    {
        if (Interlocked.Exchange(ref _resolverRegistered, 1) != 0) return;
        try
        {
            NativeLibrary.SetDllImportResolver(
                typeof(PiperPhonemizer).Assembly,
                static (name, _, _) =>
                {
                    if (!string.Equals(name, "libespeak-ng", StringComparison.OrdinalIgnoreCase))
                        return IntPtr.Zero;

                    var dllPath = Path.Combine(DataRoot, "libespeak-ng.dll");
                    if (File.Exists(dllPath) && NativeLibrary.TryLoad(dllPath, out var h))
                        return h;

                    return IntPtr.Zero;
                });
        }
        catch
        {
            // SetDllImportResolver can throw if called after this assembly's native
            // library has already been resolved. The load will fail on its own and
            // EnsureInitialized()'s caller surfaces that as an exception.
        }
    }
}
