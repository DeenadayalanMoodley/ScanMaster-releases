// P/Invoke bindings for libespeak-ng.dll's stable C API (speak_lib.h from
// espeak-ng 1.52.0, https://github.com/espeak-ng/espeak-ng). Used as
// Piper's phonemizer, matching how piper1-gpl's own espeakbridge.c wraps
// the same library (d:\projects\piper1-gpl\src\piper\espeakbridge.c) --
// except that source calls espeak_TextToPhonemesWithTerminator, a function
// this DLL build does NOT export (confirmed via GetProcAddress). Only the
// older espeak_TextToPhonemes is available, so PiperPhonemizer infers
// clause terminators itself by peeking at the source buffer (see there).
//
// libespeak-ng.dll + espeak-ng-data are downloaded on demand via the
// Plugin Manager (GPL-3.0 license, never bundled with ScanMaster's MIT
// installer) -- see AddonCatalog.BuildPiper().

using System;
using System.Runtime.InteropServices;

namespace ScanMaster.Core.Speech.Piper;

internal enum EspeakAudioOutput
{
    Playback = 0,
    Retrieval = 1,
    Synchronous = 2,
    SynchPlayback = 3,
}

internal static class PiperEspeakNg
{
    private const string Lib = "libespeak-ng";

    public const int CharsAuto = 0;
    public const int CharsUtf8 = 1;
    public const int PhonemesIpa = 0x02;

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    internal static extern int espeak_Initialize(EspeakAudioOutput output, int bufferLength, string? path, int options);

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    internal static extern int espeak_SetVoiceByName(string name);

    // textptr is `const void **` -- a pointer to the caller's char* cursor,
    // which espeak advances in place. Marshalled as IntPtr* (ref IntPtr) so
    // the buffer address itself is passed unmanaged and espeak can read/
    // write the cursor directly.
    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl)]
    internal static extern IntPtr espeak_TextToPhonemes(ref IntPtr textptr, int textmode, int phonememode);

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl)]
    internal static extern int espeak_Terminate();
}
