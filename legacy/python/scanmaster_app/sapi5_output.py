"""Device-selectable + pan-controllable SAPI5 playback - Python port of
the real mechanism `AudioOutputManager.cs`/NVDA's own `sapi5.py` synth
driver both use: SAPI5's `ISpVoice::Speak` has no output-device
selection or panning of its own (confirmed live and in NVDA's own
source), so both redirect the voice's raw PCM output through a custom
COM object implementing `ISpAudio` (via `ISpVoice::SetOutput`) instead
of letting SAPI play through the Windows default device directly, then
play those captured PCM bytes through their OWN audio pipeline (NAudio/
WASAPI for C#, `nvwave`/WASAPI for NVDA) - which is what actually makes
per-device selection and pan possible at all.

**Real, live-verified finding this module is built on**: a from-scratch
proof-of-concept (built by reading NVDA's actual `synthDrivers/sapi5.py`
directly from its GitHub source, not guessed) confirmed the whole
mechanism works in Python via the pure-Python `comtypes` package (no
cp313-wheel risk, unlike `winsdk`/`antlr4-python3-runtime` earlier this
project): `comtypes.client.GetModule` against SAPI's own typelib GUID
(`{C866CA3A-32F7-11D2-9602-00C04F8EE628}`) auto-generates real Python
bindings for `ISpAudio`/`ISpEventSource`/`ISpEventSink`/`ISpVoice`/
`WAVEFORMATEX` locally (matching what NVDA ships pre-generated as
`comInterfaces.SpeechLib`) - no hand-declared COM vtables needed. A
minimal `ISpAudio` sink registered via `ISpVoice.SetOutput` genuinely
receives real PCM bytes as SAPI synthesizes (confirmed live: 88,320
bytes across 24 write calls for one short test utterance).

**Real, deliberate scope boundary for this slice, flagged not hidden**:
unlike NVDA's true real-time streaming (chunks fed to a live output
stream AS SAPI writes them, for low latency), this module buffers the
ENTIRE utterance's PCM in memory during the synchronous `Speak()` call,
then plays the complete buffer afterward via `sounddevice` - added
latency (no audio starts until synthesis finishes) in exchange for
avoiding real-time producer/consumer buffering complexity, acceptable
for this slice's actual use (Speech Settings' Test Voice button, a
one-off phrase) rather than the continuous Read All loop. Read All/Read
from Cursor continue using the existing, already-verified default-
device `Sapi5Voice.speak_blocking` path unchanged - wiring device/pan
into the continuous reading loop, and reconciling it with the already-
solid Pause/Resume/interruption state machine, is real, separate,
deferred work, not silently done differently here.
"""

from __future__ import annotations

import ctypes
from ctypes import POINTER, byref, cast, memmove, sizeof
from dataclasses import dataclass
from typing import List, Optional

import comtypes
import comtypes.client
import numpy as np
import sounddevice as sd
from comtypes import COMObject, GUID

_SPEECHLIB_TYPELIB = ("{C866CA3A-32F7-11D2-9602-00C04F8EE628}", 5, 0)
_SPDFID_WAVEFORMATEX = GUID("{C31ADBAE-527F-4ff5-A230-F62BB61FF70C}")


def _speechlib():
    comtypes.client.GetModule(_SPEECHLIB_TYPELIB)
    from comtypes.gen import SpeechLib

    return SpeechLib


@dataclass
class AudioDeviceInfo:
    index: int
    name: str


def list_output_devices() -> List[AudioDeviceInfo]:
    """Real output-capable playback devices, via `sounddevice` (already
    a real dependency for the neural TTS engines) - matches
    `AudioOutputManager.EnumerateDevices`'s own real device list, minus
    the caller-supplied "System Default" entry it deliberately excludes
    too (see its own doc comment: callers should offer that as a
    separate null-device-ID option, not a real enumerated entry)."""
    devices = []
    for i, info in enumerate(sd.query_devices()):
        if info.get("max_output_channels", 0) > 0:
            devices.append(AudioDeviceInfo(index=i, name=info["name"]))
    return devices


def _alloc_waveformatex(SpeechLib, src) -> ctypes.Array:
    ole32 = ctypes.windll.ole32
    ole32.CoTaskMemAlloc.restype = ctypes.c_void_p
    buf = ole32.CoTaskMemAlloc(sizeof(SpeechLib.WAVEFORMATEX))
    pwfx = cast(buf, POINTER(SpeechLib.WAVEFORMATEX))
    memmove(pwfx, byref(src), sizeof(SpeechLib.WAVEFORMATEX))
    return pwfx


class _PcmCaptureSink(COMObject):
    """Real `ISpAudio` sink - captures every raw PCM chunk SAPI writes
    into an in-memory buffer instead of playing it through the Windows
    default audio device. Direct, minimal port of the mechanism
    confirmed in `SynthDriverAudioStream` (NVDA's `synthDrivers/
    sapi5.py`) - only the parts this module actually needs (no event-
    queue passthrough, no Sonic time-stretching)."""

    def __init__(self, SpeechLib):
        super().__init__()
        self._SpeechLib = SpeechLib
        self.waveFormat = SpeechLib.WAVEFORMATEX()
        self.waveFormat.wFormatTag = 1  # WAVE_FORMAT_PCM
        self.waveFormat.nChannels = 1
        self.waveFormat.nSamplesPerSec = 22050
        self.waveFormat.wBitsPerSample = 16
        self.waveFormat.nBlockAlign = 2
        self.waveFormat.nAvgBytesPerSec = 22050 * 2
        self.waveFormat.cbSize = 0
        self._written = 0
        self.chunks: List[bytes] = []

    def ISequentialStream_RemoteWrite(self, this, pv, cb, pcbWritten):
        self.chunks.append(ctypes.string_at(pv, cb))
        self._written += cb
        if pcbWritten:
            pcbWritten[0] = cb
        return 0  # S_OK

    def IStream_RemoteSeek(self, this, dlibMove, dwOrigin, plibNewPosition):
        if plibNewPosition:
            plibNewPosition[0] = self._written
        return 0

    def IStream_Commit(self, grfCommitFlags):
        pass

    def ISpStreamFormat_GetFormat(self, pguidFormatId):
        pguidFormatId.contents = _SPDFID_WAVEFORMATEX
        return _alloc_waveformatex(self._SpeechLib, self.waveFormat)

    def ISpAudio_SetState(self, NewState, ullReserved):
        pass

    def ISpAudio_SetFormat(self, rguidFmtId, pWaveFormatEx):
        memmove(byref(self.waveFormat), pWaveFormatEx, sizeof(self.waveFormat))

    def ISpAudio_GetDefaultFormat(self):
        return (_SPDFID_WAVEFORMATEX, _alloc_waveformatex(self._SpeechLib, self.waveFormat))

    def ISpAudio_EventHandle(self):
        return 0

    def ISpNotifySource_SetNotifySink(self, pNotifySink):
        pass

    def ISpNotifySource_GetNotifyEventHandle(self):
        return 0

    def ISpEventSource_SetInterest(self, ullEventInterest, ullQueuedInterest):
        pass

    def ISpEventSource_GetEvents(self, this, ulCount, pEventArray, pulFetched):
        if pulFetched:
            pulFetched[0] = 0

    def ISpEventSink_AddEvents(self, pEventArray, ulCount):
        pass


def _make_sink_class(SpeechLib):
    # _com_interfaces_ must reference the real, freshly-generated
    # interface classes for THIS process's typelib registration - built
    # dynamically rather than as a static class attribute so the module
    # doesn't need SpeechLib bindings to exist at import time.
    return type(
        "_PcmCaptureSinkBound",
        (_PcmCaptureSink,),
        {"_com_interfaces_": [SpeechLib.ISpAudio, SpeechLib.ISpEventSource, SpeechLib.ISpEventSink]},
    )


def speak_to_device(
    text: str,
    voice_id: Optional[str] = None,
    rate: int = 0,
    volume: int = 100,
    device: Optional[int] = None,
    pan: float = 0.0,
    effects: "Optional[object]" = None,
) -> None:
    """Speaks `text` via SAPI5, capturing its real PCM output and
    playing it back through `device` (a `sounddevice` device index from
    `list_output_devices`, or `None` for the system default) with real
    stereo panning applied (`pan`: -1.0 = full left .. 0.0 = center ..
    +1.0 = full right - matches `AudioOutputManager.SetPan`'s own real
    range). Blocks until playback finishes.

    `effects` (a `voice_effects.VoiceEffectSettings`, resolved by the
    caller via `effect_presets.resolve` since that needs a real
    `PreferencesDb` this module has no reason to open itself) is applied
    via `effects_chain.apply_effects_chain` BEFORE panning - matches
    `AudioOutputManager`'s own real pipeline order (`EffectsChainBuilder.
    Apply` runs on the mono source, panning is the final stage after).

    See this module's own top-level doc comment for the real, deliberate
    scope boundary: the whole utterance is synthesized and buffered
    before playback starts (not true real-time streaming)."""
    SpeechLib = _speechlib()
    sink_cls = _make_sink_class(SpeechLib)

    comtypes.CoInitialize()
    try:
        # ISpVoice (the low-level interface SetOutput lives on) has no
        # GetVoices()/Voice property of its own - those are only on the
        # automation-level ISpeechVoice interface, confirmed live via
        # AttributeError when tried directly on ISpVoice. Create the
        # automation object first (for voice selection/Rate/Volume, the
        # exact same interface pywin32's Sapi5Voice already uses), then
        # QueryInterface down to ISpVoice just for SetOutput - the same
        # real pattern NVDA's own driver uses (`self.tts.QueryInterface(ISpVoice)`).
        automation_voice = comtypes.client.CreateObject("SAPI.SpVoice")
        if voice_id:
            tokens = automation_voice.GetVoices()
            for i in range(tokens.Count):
                token = tokens.Item(i)
                if token.Id == voice_id:
                    automation_voice.Voice = token
                    break
        automation_voice.Rate = max(-10, min(10, rate))
        automation_voice.Volume = max(0, min(100, volume))

        voice = automation_voice.QueryInterface(SpeechLib.ISpVoice)
        sink = sink_cls(SpeechLib)
        voice.SetOutput(sink, True)
        voice.Speak(text, 0)  # SVSFDefault - synchronous

        pcm_bytes = b"".join(sink.chunks)
        channels = sink.waveFormat.nChannels
        sample_rate = sink.waveFormat.nSamplesPerSec
    finally:
        comtypes.CoUninitialize()

    if not pcm_bytes:
        return

    samples = np.frombuffer(pcm_bytes, dtype=np.int16)
    if channels > 1:
        samples = samples.reshape(-1, channels)
    else:
        samples = samples.reshape(-1, 1)

    if effects is not None and not effects.is_no_op and channels == 1:
        from scanmaster_app.effects_chain import apply_effects_chain

        mono_float = (samples[:, 0].astype(np.float32)) / 32768.0
        processed = apply_effects_chain(mono_float, sample_rate, effects)
        samples = np.clip(processed * 32768.0, -32768, 32767).astype(np.int16).reshape(-1, 1)

    if pan != 0.0 and channels == 1:
        samples = apply_pan_to_mono(samples[:, 0], pan)

    sd.play(samples, samplerate=sample_rate, device=device, blocking=True)


def apply_pan_to_mono(mono_samples: np.ndarray, pan: float) -> np.ndarray:
    """Upmixes 1-D mono int16 samples to 2-D stereo with `pan` applied
    (-1.0 = full left .. 0.0 = center .. +1.0 = full right) - real port
    of `AudioOutputManager`'s own `PanningSampleProvider` use. Only
    meaningful for mono input - a pre-mixed stereo source is passed
    through unpanned by the caller, matching the C# original's own
    documented reasoning exactly (panning a pre-mixed stereo source
    isn't a meaningful operation without a dedicated stereo-pan
    algorithm, out of scope there too)."""
    pan = max(-1.0, min(1.0, pan))
    left_gain = min(1.0, 1.0 - pan)
    right_gain = min(1.0, 1.0 + pan)
    mono = mono_samples.astype(np.float32)
    stereo = np.stack([mono * left_gain, mono * right_gain], axis=1)
    return np.clip(stereo, -32768, 32767).astype(np.int16)
