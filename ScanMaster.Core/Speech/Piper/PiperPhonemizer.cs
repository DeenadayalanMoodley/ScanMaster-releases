// Text -> per-sentence phoneme codepoint lists, using libespeak-ng.dll.
// Ported from piper1-gpl's phonemize_espeak.py (clause loop, (lang) switch
// stripping, terminator punctuation, NFD codepoint decomposition), but
// sourced against espeak_TextToPhonemes instead of
// espeak_TextToPhonemesWithTerminator -- the newer function espeakbridge.c
// calls isn't exported by the stock espeak-ng 1.52.0 Windows DLL (verified
// via GetProcAddress). Terminator punctuation is instead recovered by
// walking back through the original text buffer from the advanced cursor,
// which is exactly the character espeak just consumed to end the clause.
//
// All espeak-ng calls are marshalled onto a single dedicated background
// thread (see EspeakThread below), not just serialised with a lock. A user
// bug report -- pressing arrow keys while Piper is reading crashes the app
// with STATUS_STACK_BUFFER_OVERRUN / access violations inside ucrtbase.dll
// and coreclr.dll -- pointed at native memory corruption from calling
// espeak-ng's synchronous-mode API from different .NET ThreadPool threads
// across different PiperEngine.SpeakAsync invocations (each arrow key
// interrupts and restarts the pipeline's Task.Run producer, which the
// ThreadPool is free to schedule onto a different OS thread each time). A
// lock alone only prevents two calls from overlapping in time; it does not
// make them originate from the same OS thread, which some native libraries
// with internal thread-local/TLS state require. Routing every call through
// one persistent thread removes that variable entirely regardless of
// whether it turns out to be the true root cause.

using System;
using System.Collections.Concurrent;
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

    private static readonly Regex LangSwitchPattern = new(@"\([^)]*\)", RegexOptions.Compiled);

    /// <summary>Text to phonemes, one list of individual (NFD-decomposed)
    /// codepoint strings per sentence -- matches
    /// EspeakPhonemizer.phonemize()'s return shape. Safe to call from any
    /// thread; the actual native work always runs on EspeakThread.</summary>
    public static List<List<string>> Phonemize(string espeakVoice, string text) =>
        EspeakThread.Invoke(() => PhonemizeOnEspeakThread(espeakVoice, text));

    // ── Everything below this point must only ever run on EspeakThread. ──

    private static int _initialized;
    private static int _resolverRegistered;

    private static List<List<string>> PhonemizeOnEspeakThread(string espeakVoice, string text)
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

    /// <summary>A single persistent background thread that every espeak-ng
    /// P/Invoke call is marshalled onto, for the lifetime of the process.
    /// Work items are plain synchronous delegates run one at a time in
    /// submission order (a BlockingCollection is an in-order queue), so
    /// this also fully replaces the old lock-based serialisation -- two
    /// calls can never overlap AND they always run on the same OS thread.</summary>
    private static class EspeakThread
    {
        private static readonly BlockingCollection<Action> Queue = new();
        private static int _started;

        public static T Invoke<T>(Func<T> work)
        {
            EnsureStarted();
            using var done = new ManualResetEventSlim(false);
            T result = default!;
            Exception? error = null;
            Queue.Add(() =>
            {
                try { result = work(); }
                catch (Exception ex) { error = ex; }
                finally { done.Set(); }
            });
            done.Wait();
            if (error is not null) throw error;
            return result;
        }

        private static void EnsureStarted()
        {
            if (Interlocked.Exchange(ref _started, 1) != 0) return;
            var thread = new Thread(RunLoop)
            {
                IsBackground = true,
                Name = "PiperEspeakNg",
            };
            thread.Start();
        }

        private static void RunLoop()
        {
            foreach (var work in Queue.GetConsumingEnumerable())
                work();
        }
    }
}
