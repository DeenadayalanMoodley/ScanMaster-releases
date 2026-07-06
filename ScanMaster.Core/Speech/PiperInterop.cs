// P/Invoke bindings for libpiper.dll's public C API (piper.h from
// d:\projects\piper1-gpl\libpiper\include\piper.h). Not wired into
// SpeechManager yet — there's no built libpiper.dll to load or test
// against in this environment (needs CMake + MSVC + vcpkg, per
// docs/plan-v2.16-tts-engines.md Phase 1). This class is inert until a
// PiperEngine (ISpeechEngine implementation) is written against it in a
// session where the native library can actually be built and exercised;
// shipping an untested ISpeechEngine with word-boundary/chunking semantics
// this rich would be worse than not shipping it at all.
//
// Kept here so that work isn't lost: the signatures below are transcribed
// directly from piper.h, not guessed.

using System;
using System.Runtime.InteropServices;

namespace ScanMaster.Core.Speech;

[StructLayout(LayoutKind.Sequential)]
internal struct PiperAudioChunk
{
    public IntPtr Samples;       // const float*
    public UIntPtr NumSamples;
    public int SampleRate;
    [MarshalAs(UnmanagedType.I1)] public bool IsLast;
    public IntPtr Phonemes;      // const char32_t*
    public UIntPtr NumPhonemes;
    public IntPtr PhonemeIds;    // const int*
    public UIntPtr NumPhonemeIds;
    public IntPtr Alignments;    // const int*
    public UIntPtr NumAlignments;
}

[StructLayout(LayoutKind.Sequential)]
internal struct PiperSynthesizeOptions
{
    public int SpeakerId;
    public float LengthScale;
    public float NoiseScale;
    public float NoiseWScale;
}

internal static class PiperInterop
{
    private const string Lib = "libpiper";
    private const int PiperOk = 0;
    private const int PiperDone = 1;

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    internal static extern IntPtr piper_create(string modelPath, string? configPath, string espeakDataPath);

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl)]
    internal static extern void piper_free(IntPtr synth);

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl)]
    internal static extern PiperSynthesizeOptions piper_default_synthesize_options(IntPtr synth);

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    internal static extern int piper_synthesize_start(IntPtr synth, string text, ref PiperSynthesizeOptions options);

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    internal static extern int piper_synthesize_start(IntPtr synth, string text, IntPtr options);

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl)]
    internal static extern int piper_synthesize_next(IntPtr synth, out PiperAudioChunk chunk);
}
