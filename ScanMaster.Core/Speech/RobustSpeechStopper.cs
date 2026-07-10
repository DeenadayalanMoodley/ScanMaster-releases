// Three-stage Stop for any ISpeechEngine.
//
// All three of our engines (SAPI5, WinRT MediaPlayer, Supertonic ONNX) have
// races where a plain Stop() doesn't actually silence playback within a useful
// time window — typically because Stop arrives between "buffer queued for the
// audio device" and "buffer accepted by the audio device". The default Stop
// then becomes a no-op against an already-handed-off chunk and the user hears
// the rest of that chunk before silence.
//
// This helper enforces silence within ~300 ms by escalating:
//
//   1. engine.Stop() — best-effort. Many calls succeed here.
//   2. After 150 ms still speaking → engine.Stop() again. Catches the race
//      where the first call hit between "buffer queued" and "playing".
//   3. After another 150 ms still speaking → engine.Reset() — tear down all
//      native resources (Dispose+recreate SAPI synth / detach MediaPlayer
//      source / cancel ONNX session). Guarantees silence even when the
//      underlying engine refuses to cooperate.
//
// Every escalation is logged with elapsed-ms so future bug reports point at
// the right engine.

using System;
using System.Threading.Tasks;
using ScanMaster.Core.Logging;

namespace ScanMaster.Core.Speech;

public static class RobustSpeechStopper
{
    // Deliberately does NOT use ConfigureAwait(false) anywhere in this class.
    // Sapi5Engine.Reset() (Stage 3 below) recreates a `SpeechSynthesizer`,
    // which wraps a COM STA object that must be created on the same STA
    // thread that owns it -- normally the WPF UI thread. StopAsync() is only
    // ever called from MainWindow.StopSpeech() on the UI thread, which has a
    // DispatcherSynchronizationContext installed. Previously every await here
    // used ConfigureAwait(false), so as soon as Stage 3 actually fired (a
    // real, reachable case Sapi5Engine's own doc comment already calls out --
    // "some SAPI/WinRT/Supertonic states ignore the first Stop mid-prompt"),
    // Reset() ran on a random ThreadPool/MTA thread and produced a
    // wrong-apartment SpeechSynthesizer. Every Speak call after that used the
    // broken synth, matching the "stop speech, then Speak again does
    // nothing" bug report -- the engine wasn't hung, it was silently
    // recreated off-thread and never worked again until app restart.
    public static async Task StopAsync(ISpeechEngine engine)
    {
        if (engine is null) return;

        var t0 = DateTime.UtcNow;
        string engineName = engine.Name;

        // Stage 1
        try { engine.Stop(); } catch (Exception ex) { AppLogger.Warn("Stop", "{0}: Stop() threw: {1}", engineName, ex.Message); }
        if (!await WaitForSilenceAsync(engine, 150))
        {
            AppLogger.Info("Stop", "{0}: Stage 1 silenced playback in {1}ms", engineName, (int)(DateTime.UtcNow - t0).TotalMilliseconds);
            return;
        }

        // Stage 2 — second Stop in case the first one raced against a
        // freshly-queued buffer the device hasn't picked up yet.
        try { engine.Stop(); } catch { }
        if (!await WaitForSilenceAsync(engine, 150))
        {
            AppLogger.Info("Stop", "{0}: Stage 2 silenced playback in {1}ms", engineName, (int)(DateTime.UtcNow - t0).TotalMilliseconds);
            return;
        }

        // Stage 3 — nuclear option. Engine survives but loses its prompt.
        AppLogger.Warn("Stop", "{0}: Stop ignored after 300ms — calling Reset()", engineName);
        try { engine.Reset(); } catch (Exception ex) { AppLogger.Error("Stop", ex, "{0}: Reset() threw", engineName); }
        await WaitForSilenceAsync(engine, 150);
        AppLogger.Info("Stop", "{0}: Stage 3 (Reset) silenced playback in {1}ms", engineName, (int)(DateTime.UtcNow - t0).TotalMilliseconds);
    }

    /// <summary>Returns true if the engine is STILL speaking after the timeout.</summary>
    private static async Task<bool> WaitForSilenceAsync(ISpeechEngine engine, int totalMs)
    {
        const int stepMs = 25;
        for (int waited = 0; waited < totalMs; waited += stepMs)
        {
            if (!engine.IsSpeaking) return false;
            await Task.Delay(stepMs);
        }
        return engine.IsSpeaking;
    }
}
