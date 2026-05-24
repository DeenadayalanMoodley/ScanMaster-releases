"""Scan Master speech engine layer.

Multi-engine speech synthesis with word-level indexing and chunked reading.

Architecture
------------
:class:`SpeechEngine` (``typing.Protocol``) — abstract interface that every
backend must satisfy.

Concrete backends:

* :class:`SAPIEngine`      — Windows SAPI 5 (default, available on all Windows
                             versions).  Uses ``win32com.client.DispatchWithEvents``
                             so that SSML ``<mark>`` events fire the
                             :data:`on_word_boundary` callback in real time.
* :class:`WindowsTTSEngine` — WinRT ``Windows.Media.SpeechSynthesis`` backend,
                              giving access to modern OneCore / neural voices
                              (Aria, Jenny, Guy, etc.).  Requires the
                              ``winrt-Windows.Media.SpeechSynthesis`` package.

Word-level indexing
~~~~~~~~~~~~~~~~~~~
Before speaking each chunk, the engine injects ``<mark name="wb_{off}_{len}"/>``
tags into the SSML — one mark per word, placed immediately before the word text.
When SAPI fires the ``OnBookmark`` event the word's global editor character
offset and length are decoded from the mark name and forwarded to the caller
via the ``on_word_boundary`` callback.  This index enables future
word-highlighting for learning disabilities without any additional processing.

Chunked reading
~~~~~~~~~~~~~~~
Long text is split at sentence / paragraph boundaries and fed to the engine
one chunk at a time.  The first chunk starts immediately, eliminating the
latency that occurs when the engine must buffer an entire document before it
can begin synthesising audio.  Each subsequent chunk is queued as the previous
one nears completion via a lightweight ``wx.CallLater`` poll on the main thread.
"""

from __future__ import annotations

import re
import threading
from dataclasses import dataclass, field
from typing import Callable, Optional, Protocol, runtime_checkable


# ---------------------------------------------------------------------------
# SAPI SpeechVoiceSpeakFlags
# ---------------------------------------------------------------------------

_SVSFDefault          = 0
_SVSFlagsAsync        = 1
_SVSFPurgeBeforeSpeak = 2
_SVSFIsXML            = 8

# SAPI SpeechVoiceEvents bitmask values (for SpVoice.EventInterests)
_SVE_START_INPUT   = 2    # stream start
_SVE_END_INPUT     = 4    # stream end
_SVE_BOOKMARK      = 16   # <mark> / bookmark tag reached
_SVE_WORD_BOUNDARY = 32   # word boundary

# ---------------------------------------------------------------------------
# LCID → BCP47
# ---------------------------------------------------------------------------

_LCID_TO_BCP47: dict[int, str] = {
    0x0436: "af-ZA", 0x0401: "ar-SA", 0x0402: "bg-BG", 0x0405: "cs-CZ",
    0x0406: "da-DK", 0x0407: "de-DE", 0x0C07: "de-AT", 0x0807: "de-CH",
    0x0408: "el-GR", 0x0409: "en-US", 0x0809: "en-GB", 0x0C09: "en-AU",
    0x1009: "en-CA", 0x1409: "en-NZ", 0x1C09: "en-ZA", 0x040A: "es-ES",
    0x080A: "es-MX", 0x040B: "fi-FI", 0x040C: "fr-FR", 0x080C: "fr-BE",
    0x0C0C: "fr-CA", 0x040D: "he-IL", 0x040E: "hu-HU", 0x040F: "is-IS",
    0x0410: "it-IT", 0x0411: "ja-JP", 0x0412: "ko-KR", 0x0413: "nl-NL",
    0x0813: "nl-BE", 0x0414: "nb-NO", 0x0415: "pl-PL", 0x0416: "pt-BR",
    0x0816: "pt-PT", 0x0418: "ro-RO", 0x0419: "ru-RU", 0x041B: "sk-SK",
    0x0424: "sl-SI", 0x041D: "sv-SE", 0x041E: "th-TH", 0x041F: "tr-TR",
    0x0422: "uk-UA", 0x0804: "zh-CN", 0x0C04: "zh-HK", 0x0404: "zh-TW",
}


def _lcid_to_bcp47(lcid_hex: str) -> str:
    """Convert a hex LCID string (e.g. ``'409'``) to a BCP47 tag."""
    try:
        return _LCID_TO_BCP47.get(int(lcid_hex, 16), f"x-lcid-{lcid_hex}")
    except (ValueError, TypeError):
        return "unknown"


def _xml_escape(s: str) -> str:
    """Escape text for embedding in XML / SSML."""
    return (
        s.replace("&", "&amp;")
         .replace("<", "&lt;")
         .replace(">", "&gt;")
         .replace('"', "&quot;")
    )


# ---------------------------------------------------------------------------
# Data classes shared across backends
# ---------------------------------------------------------------------------

@dataclass
class VoiceInfo:
    """Describes a single TTS voice from any backend.

    Attributes
    ----------
    id:
        Engine-specific voice identifier (SAPI token ID or WinRT voice ID).
    name:
        Human-readable display name, e.g. ``"Microsoft Aria Online"``.
    lang:
        BCP47 language tag, e.g. ``"en-US"``.
    engine:
        Backend name: ``"sapi5"`` or ``"winrt"``.
    gender:
        ``"male"``, ``"female"``, or ``"neutral"``.
    is_neural:
        ``True`` for cloud / neural voices (higher quality, requires internet).
    """
    id: str
    name: str
    lang: str
    engine: str          # "sapi5" | "winrt"
    gender: str = "neutral"
    is_neural: bool = False


@dataclass
class WordBoundaryEvent:
    """Fired when a spoken word reaches its audio boundary.

    Attributes
    ----------
    editor_offset:
        Character offset of the word in the full editor text buffer.
    length:
        Number of characters in the word.
    text:
        The word string itself (convenience field, derived from editor text).
    """
    editor_offset: int
    length: int
    text: str = ""


# ---------------------------------------------------------------------------
# SpeechEngine Protocol
# ---------------------------------------------------------------------------

@runtime_checkable
class SpeechEngine(Protocol):
    """Abstract interface that every speech backend must satisfy.

    Callers interact exclusively through this protocol so that the active
    backend can be swapped at runtime (e.g. from SAPI5 to WinRT) without
    modifying any call sites.
    """

    def list_voices(self) -> list[VoiceInfo]:
        """Return all available voices for this backend."""
        ...

    def set_voice(self, voice_id: str) -> None:
        """Activate the voice identified by *voice_id*."""
        ...

    def get_rate(self) -> int:
        """Return the current speech rate (SAPI scale: −10 … +10)."""
        ...

    def set_rate(self, rate: int) -> None:
        """Set the speech rate clamped to −10 … +10."""
        ...

    def get_volume(self) -> int:
        """Return the current volume (0–100)."""
        ...

    def set_volume(self, volume: int) -> None:
        """Set the volume clamped to 0–100."""
        ...

    def speak(self, text: str, interrupt: bool = True) -> None:
        """Speak *text* asynchronously.  If *interrupt* is True, stop current speech first."""
        ...

    def speak_chunked(
        self,
        text: str,
        base_offset: int = 0,
        on_word_boundary: Optional[Callable[[WordBoundaryEvent], None]] = None,
        on_complete: Optional[Callable[[], None]] = None,
    ) -> None:
        """Speak *text* in sentence-sized chunks with word-level indexing.

        Parameters
        ----------
        text:
            Plain text to speak (pronunciation substitutions are applied internally).
        base_offset:
            Character offset of *text*'s first character inside the full editor
            buffer.  Word boundary events use this to report absolute positions.
        on_word_boundary:
            Optional callback fired each time a spoken word begins.
        on_complete:
            Optional callback fired when all chunks have been spoken.
        """
        ...

    def stop(self) -> None:
        """Stop speech immediately and clear any pending chunks."""
        ...

    def pause(self) -> None:
        """Toggle pause / resume."""
        ...

    def is_speaking(self) -> bool:
        """Return True if the engine is currently synthesising audio."""
        ...

    def is_reading(self) -> bool:
        """Return True when the engine is actively reading chunks (not a one-shot speak)."""
        ...


# ---------------------------------------------------------------------------
# SAPI event sink factory
# ---------------------------------------------------------------------------

def _make_sapi_event_class(holder: list) -> type:
    """Create a SAPI event sink class that forwards events to the engine.

    Parameters
    ----------
    holder:
        A single-element list ``[engine_instance]``.  Using a mutable container
        avoids a hard reference cycle while allowing the engine to be set after
        the event class is instantiated.  Set ``holder[0] = None`` to
        disconnect the sink.
    """

    class _SpVoiceEvents:
        """COM event sink for SAPI SpVoice.

        Method names must match the SAPI ``_ISpeechVoiceEvents`` interface
        exactly so that ``win32com.client.DispatchWithEvents`` can wire them up.
        """

        # ------------------------------------------------------------------
        # Stream lifecycle
        # ------------------------------------------------------------------

        def OnStartInputStream(
            self, StreamNumber, StreamPosition, AudioFormat
        ) -> None:
            pass

        def OnEndInputStream(self, StreamNumber, StreamPosition) -> None:
            eng = holder[0]
            if eng is not None:
                eng._on_stream_ended()

        # ------------------------------------------------------------------
        # <mark> / bookmark reached (SVE_BOOKMARK = 16)
        # ------------------------------------------------------------------

        def OnBookmark(
            self, StreamNumber, StreamPosition, Name, BookmarkId
        ) -> None:
            """Fired when SAPI reaches a ``<mark name="…"/>`` tag in SSML.

            Mark name format: ``"wb_{global_editor_offset}_{word_length}"``
            """
            eng = holder[0]
            if eng is None or not Name:
                return
            try:
                if Name.startswith("wb_"):
                    after = Name[3:]
                    ridx  = after.rfind("_")
                    if ridx > 0:
                        offset = int(after[:ridx])
                        length = int(after[ridx + 1:])
                        eng._on_mark_reached(offset, length)
            except (ValueError, IndexError):
                pass

        # ------------------------------------------------------------------
        # Word boundary (SVE_WORD_BOUNDARY = 32)
        # ------------------------------------------------------------------

        def OnWordBoundary(
            self, StreamNumber, StreamPosition, CharacterPosition, Length
        ) -> None:
            """Fallback word tracking via SAPI's native word-boundary events.

            ``CharacterPosition`` is relative to the text / SSML passed to
            ``Speak()``, so it requires the chunk's base offset to convert to
            an absolute editor position.  We prefer the ``<mark>`` approach
            because it gives us the exact pre-computed editor offset; this
            method is a belt-and-suspenders fallback.
            """
            eng = holder[0]
            if eng is None:
                return
            try:
                eng._on_word_boundary_raw(int(CharacterPosition), int(Length))
            except (TypeError, ValueError):
                pass

    return _SpVoiceEvents


# ---------------------------------------------------------------------------
# Sentence / chunk splitting
# ---------------------------------------------------------------------------

_CHUNK_SPLIT_RE = re.compile(r"(?<=[.!?])\s+|\n{2,}")


def _split_into_chunks(text: str, base_offset: int = 0) -> list[tuple[str, int]]:
    """Split *text* into sentence/paragraph chunks.

    Returns a list of ``(chunk_text, chunk_editor_offset)`` pairs where
    *chunk_editor_offset* is the absolute position of the chunk's first
    character inside the full editor buffer.
    """
    if not text.strip():
        return []
    chunks: list[tuple[str, int]] = []
    pos = 0
    for m in _CHUNK_SPLIT_RE.finditer(text):
        piece = text[pos:m.start()].strip()
        if piece:
            chunks.append((piece, base_offset + pos))
        pos = m.end()
    tail = text[pos:].strip()
    if tail:
        chunks.append((tail, base_offset + pos))
    if not chunks:
        chunks.append((text.strip(), base_offset))
    return chunks


# ---------------------------------------------------------------------------
# SSML with <mark> tags for word-level indexing
# ---------------------------------------------------------------------------

_WORD_RE = re.compile(r"\b\w[\w']*\b")


def _build_ssml_with_marks(
    chunk_text: str,
    base_offset: int,
    pronunciation_fn: Optional[Callable[[str], str]] = None,
) -> tuple[str, list[tuple[int, int, str]]]:
    """Build SSML for *chunk_text* with word-boundary marks injected.

    Each word in *chunk_text* is preceded by::

        <mark name="wb_{global_editor_offset}_{word_length}"/>

    so that SAPI's ``OnBookmark`` event delivers an absolute editor position.

    Parameters
    ----------
    chunk_text:
        Plain text for this chunk (no SSML markup).
    base_offset:
        Absolute editor position of *chunk_text*[0].
    pronunciation_fn:
        Optional callable that accepts a text fragment and returns the
        fragment with ``<phoneme>`` SSML substitutions already applied.
        If ``None``, :func:`_xml_escape` is used instead.

    Returns
    -------
    ssml:
        Full SSML ``<speak>…</speak>`` string ready for SAPI.
    word_list:
        ``[(editor_offset, length, word_text), …]`` for every word found.
    """
    esc = pronunciation_fn if pronunciation_fn is not None else _xml_escape
    parts: list[str] = ["<speak>"]
    word_list: list[tuple[int, int, str]] = []
    last_local = 0

    for m in _WORD_RE.finditer(chunk_text):
        local_start = m.start()
        local_end   = m.end()
        word        = m.group(0)
        length      = local_end - local_start
        global_off  = base_offset + local_start

        # Text before this word (escaped / substituted)
        parts.append(esc(chunk_text[last_local:local_start]))
        # Mark tag immediately before the word
        parts.append(f'<mark name="wb_{global_off}_{length}"/>')
        # The word itself
        parts.append(esc(word))

        word_list.append((global_off, length, word))
        last_local = local_end

    # Remaining text after last word
    parts.append(esc(chunk_text[last_local:]))
    parts.append("</speak>")
    return "".join(parts), word_list


# ---------------------------------------------------------------------------
# SAPIEngine
# ---------------------------------------------------------------------------

class SAPIEngine:
    """Singleton wrapper around SAPI.SpVoice implementing :class:`SpeechEngine`.

    Call :meth:`initialize` before any other method; it returns ``False`` if
    SAPI is not available (COM failure, or running outside Windows).

    Word-level indexing
    ~~~~~~~~~~~~~~~~~~~
    When ``DispatchWithEvents`` succeeds the engine subscribes to SAPI's
    ``SVE_BOOKMARK`` event.  As each ``<mark>`` tag is reached during playback
    the :data:`on_word_boundary` callback is fired with a
    :class:`WordBoundaryEvent`.

    Chunked reading
    ~~~~~~~~~~~~~~~
    :meth:`speak_chunked` splits the provided text into sentence-sized pieces
    and feeds them one at a time using :func:`wx.CallLater` to poll completion
    on the main thread.  This eliminates the long initial pause that occurs
    when SAPI must buffer an entire document before it can start producing
    audio.
    """

    _instance: Optional["SAPIEngine"] = None

    def __init__(self) -> None:
        self._voice          = None
        self._available      = False
        self._events_active  = False   # True when DispatchWithEvents succeeded
        self._is_paused      = False
        self._pronunc: dict[str, str] = {}
        self._pitch: int     = 0       # semitone offset (−10 … +10)

        # Chunked-reader state (plain-text chunks with word marks)
        self._chunks: list[tuple[str, int]]          = []   # [(text, offset), …]
        self._chunk_idx: int                         = 0
        self._chunk_on_word: Optional[Callable]      = None
        self._chunk_on_complete: Optional[Callable]  = None
        self._chunk_active: bool                     = False
        self._chunk_cancel: bool                     = False

        # DOM SSML chunk reader state (pre-built SSML, one per DOM block)
        self._ssml_chunks: list[str]    = []   # pre-built <speak>…</speak> strings
        self._ssml_chunk_idx: int       = 0
        self._ssml_chunk_on_complete: Optional[Callable] = None
        self._ssml_chunk_active: bool   = False
        self._ssml_chunk_cancel: bool   = False

        # Word index for the current chunk: [(editor_offset, length, text), …]
        self._current_word_list: list[tuple[int, int, str]] = []

        # Per-instance event sink holder (set in initialize)
        self._holder: list = [None]

        # Document context for DOM-aware reading
        self._element_styles: dict[str, dict] = {}  # element → {voice_id, rate, volume, pitch}
        self._doc_lang: str = ""                     # BCP47 of the active document

        # Public callback — set by callers that want word-level events
        self.on_word_boundary: Optional[Callable[[WordBoundaryEvent], None]] = None

    @classmethod
    def get_instance(cls) -> "SAPIEngine":
        if cls._instance is None:
            cls._instance = SAPIEngine()
        return cls._instance

    # ------------------------------------------------------------------
    # Initialisation
    # ------------------------------------------------------------------

    def initialize(self, db=None) -> bool:
        """Set up SAPI COM object.  Returns ``True`` on success."""
        if self._available:
            return True
        try:
            import win32com.client
            # Try event-capable dispatch first so we get word-boundary events.
            try:
                self._holder[0] = self
                EventClass = _make_sapi_event_class(self._holder)
                self._voice = win32com.client.DispatchWithEvents(
                    "SAPI.SpVoice", EventClass
                )
                # Subscribe to bookmark + stream-lifecycle events
                self._voice.EventInterests = (
                    _SVE_START_INPUT | _SVE_END_INPUT | _SVE_BOOKMARK
                )
                self._events_active = True
            except Exception:
                # Fall back to plain Dispatch (no word-boundary events)
                self._holder[0] = None
                self._voice = win32com.client.Dispatch("SAPI.SpVoice")
                self._events_active = False
            self._available = True
        except Exception:
            return False
        if db is not None:
            self._load_pronunciation_dict(db)
            self.load_element_styles_from_active_profile(db)
        return True

    def __del__(self) -> None:
        # Break the reference cycle so the COM sink can be garbage-collected.
        self._holder[0] = None

    def is_available(self) -> bool:
        return self._available

    # ------------------------------------------------------------------
    # Voice enumeration (legacy dict format kept for backward compat)
    # ------------------------------------------------------------------

    def enumerate_voices(self) -> list[dict]:
        """Return voice info dicts: ``{id: int, name: str, language_bcp47: str}``."""
        if not self._available:
            return []
        result = []
        try:
            voices = self._voice.GetVoices()
            for i in range(voices.Count):
                token = voices.Item(i)
                try:
                    name = token.GetDescription()
                except Exception:
                    name = f"Voice {i}"
                try:
                    bcp47 = _lcid_to_bcp47(token.GetAttribute("Language"))
                except Exception:
                    bcp47 = "unknown"
                result.append({"id": i, "name": name, "language_bcp47": bcp47})
        except Exception:
            pass
        return result

    def enumerate_languages(self) -> list[str]:
        """Return sorted list of unique BCP47 language tags."""
        return sorted({v["language_bcp47"] for v in self.enumerate_voices()})

    def list_voices(self) -> list[VoiceInfo]:
        """Return SAPI5 voices as :class:`VoiceInfo` objects (Protocol interface)."""
        result: list[VoiceInfo] = []
        if not self._available:
            return result
        try:
            voices = self._voice.GetVoices()
            for i in range(voices.Count):
                token = voices.Item(i)
                try:
                    name = token.GetDescription()
                except Exception:
                    name = f"Voice {i}"
                try:
                    lang = _lcid_to_bcp47(token.GetAttribute("Language"))
                except Exception:
                    lang = "unknown"
                try:
                    gender_str = token.GetAttribute("Gender").lower()
                    gender = "female" if "female" in gender_str else (
                        "male" if "male" in gender_str else "neutral"
                    )
                except Exception:
                    gender = "neutral"
                result.append(VoiceInfo(
                    id=name,    # use name as stable ID for SAPI5
                    name=name,
                    lang=lang,
                    engine="sapi5",
                    gender=gender,
                    is_neural=False,
                ))
        except Exception:
            pass
        return result

    # ------------------------------------------------------------------
    # Voice / profile settings
    # ------------------------------------------------------------------

    def set_voice(self, voice_id: str) -> None:
        """Set voice by name (Protocol interface).  Name = display name for SAPI5."""
        voices = self.enumerate_voices()
        for v in voices:
            if v["name"] == voice_id:
                self.set_voice_by_index(v["id"])
                return

    def set_voice_by_index(self, index: int) -> bool:
        """Select a voice by its ``enumerate_voices()`` index."""
        if not self._available:
            return False
        try:
            voices = self._voice.GetVoices()
            if 0 <= index < voices.Count:
                self._voice.Voice = voices.Item(index)
                return True
        except Exception:
            pass
        return False

    def set_rate(self, rate: int) -> None:
        """Set speech rate.  SAPI range: −10 to +10 (default 0)."""
        if not self._available:
            return
        try:
            self._voice.Rate = max(-10, min(10, int(rate)))
        except Exception:
            pass

    def set_volume(self, volume: int) -> None:
        """Set volume 0–100."""
        if not self._available:
            return
        try:
            self._voice.Volume = max(0, min(100, int(volume)))
        except Exception:
            pass

    def get_rate(self) -> int:
        if not self._available:
            return 0
        try:
            return int(self._voice.Rate)
        except Exception:
            return 0

    def get_volume(self) -> int:
        if not self._available:
            return 100
        try:
            return int(self._voice.Volume)
        except Exception:
            return 100

    def get_current_voice_index(self) -> int:
        """Return the index of the current voice, or −1."""
        if not self._available:
            return -1
        try:
            current = self._voice.Voice
            voices  = self._voice.GetVoices()
            for i in range(voices.Count):
                if voices.Item(i).Id == current.Id:
                    return i
        except Exception:
            pass
        return -1

    def apply_speech_profile(self, profile: dict) -> None:
        """Apply a speech profile dict (from DB) to the live engine."""
        voice_id = profile.get("voice_id", "")
        if voice_id:
            voices = self.enumerate_voices()
            for v in voices:
                if v["name"] == voice_id:
                    self.set_voice_by_index(v["id"])
                    break
        self.set_rate(profile.get("rate", 0))
        self.set_volume(profile.get("volume", 100))
        self.set_pitch(profile.get("pitch", 0))

    # ------------------------------------------------------------------
    # Relative rate / volume / pitch adjustments
    # ------------------------------------------------------------------

    _RATE_STEP  = 1    # SAPI rate step (range −10 … +10)
    _VOL_STEP   = 10   # volume step in percent
    _PITCH_STEP = 2    # pitch step in semitones

    def increase_rate(self) -> int:
        new = max(-10, min(10, self.get_rate() + self._RATE_STEP))
        self.set_rate(new)
        return new

    def decrease_rate(self) -> int:
        new = max(-10, min(10, self.get_rate() - self._RATE_STEP))
        self.set_rate(new)
        return new

    def reset_rate(self) -> None:
        self.set_rate(0)

    def increase_volume(self) -> int:
        new = max(0, min(100, self.get_volume() + self._VOL_STEP))
        self.set_volume(new)
        return new

    def decrease_volume(self) -> int:
        new = max(0, min(100, self.get_volume() - self._VOL_STEP))
        self.set_volume(new)
        return new

    def reset_volume(self) -> None:
        self.set_volume(100)

    def get_pitch(self) -> int:
        """Return current pitch offset in semitones (−10 … +10)."""
        return self._pitch

    def set_pitch(self, semitones: int) -> None:
        """Set pitch offset (−10 … +10).  Applied via SSML ``<prosody>`` at speak time."""
        self._pitch = max(-10, min(10, int(semitones)))

    def increase_pitch(self) -> int:
        self.set_pitch(self._pitch + self._PITCH_STEP)
        return self._pitch

    def decrease_pitch(self) -> int:
        self.set_pitch(self._pitch - self._PITCH_STEP)
        return self._pitch

    def reset_pitch(self) -> None:
        self.set_pitch(0)

    # ------------------------------------------------------------------
    # Core speech operations
    # ------------------------------------------------------------------

    def speak(self, text: str, interrupt: bool = True) -> None:
        """Speak plain text asynchronously (single-shot, no word indexing)."""
        if not self._available or not text.strip():
            return
        if interrupt:
            self._cancel_chunk_reader()
        self._is_paused = False
        flags = _SVSFlagsAsync | (_SVSFPurgeBeforeSpeak if interrupt else 0)
        ssml  = self._build_ssml(text)
        try:
            self._voice.Speak(ssml, flags | _SVSFIsXML)
        except Exception:
            try:
                self._voice.Speak(text, flags)
            except Exception:
                pass

    def speak_chunked(
        self,
        text: str,
        base_offset: int = 0,
        on_word_boundary: Optional[Callable[[WordBoundaryEvent], None]] = None,
        on_complete: Optional[Callable[[], None]] = None,
    ) -> None:
        """Speak *text* in sentence-sized chunks with word-level indexing.

        The first chunk starts immediately; subsequent chunks are advanced by
        a ``wx.CallLater`` poll on the main thread so the UI remains responsive.
        """
        self.stop()  # cancel any existing speech / reader

        self._chunks            = _split_into_chunks(text, base_offset)
        self._chunk_idx         = 0
        self._chunk_on_word     = on_word_boundary or self.on_word_boundary
        self._chunk_on_complete = on_complete
        self._chunk_cancel      = False
        self._chunk_active      = True

        self._speak_next_chunk()

    def _speak_next_chunk(self) -> None:
        """Speak the next queued chunk.  Called from main thread."""
        if self._chunk_cancel or not self._chunk_active:
            return
        if self._chunk_idx >= len(self._chunks):
            # All chunks spoken — fire completion callback
            self._chunk_active = False
            if self._chunk_on_complete:
                try:
                    self._chunk_on_complete()
                except Exception:
                    pass
            return

        chunk_text, chunk_offset = self._chunks[self._chunk_idx]
        self._chunk_idx += 1

        # Build SSML with word marks for this chunk
        ssml, self._current_word_list = _build_ssml_with_marks(
            chunk_text, chunk_offset, self._apply_pronunciations
        )

        # Apply global pitch prosody wrapper
        pitch = self._pitch
        if pitch != 0:
            sign = "+" if pitch >= 0 else ""
            # Insert prosody inside <speak>…</speak>
            inner = ssml[7:-8]   # strip <speak> and </speak>
            ssml  = f'<speak><prosody pitch="{sign}{pitch}st">{inner}</prosody></speak>'

        self._is_paused = False
        flags = _SVSFlagsAsync | _SVSFPurgeBeforeSpeak
        try:
            self._voice.Speak(ssml, flags | _SVSFIsXML)
        except Exception:
            try:
                self._voice.Speak(chunk_text, flags)
            except Exception:
                self._chunk_active = False
                return

        # Schedule a poll to advance to the next chunk once this one finishes
        self._schedule_chunk_advance()

    def _schedule_chunk_advance(self, delay_ms: int = 50) -> None:
        """Schedule :meth:`_poll_chunk_advance` on the main thread."""
        try:
            import wx
            wx.CallLater(delay_ms, self._poll_chunk_advance)
        except Exception:
            # wx not available — use threading.Timer as fallback
            t = threading.Timer(delay_ms / 1000.0, self._poll_chunk_advance)
            t.daemon = True
            t.start()

    def _poll_chunk_advance(self) -> None:
        """Called on the main thread; advance to next chunk when ready."""
        if self._chunk_cancel or not self._chunk_active:
            return
        if self.is_speaking:
            # Still speaking — reschedule
            self._schedule_chunk_advance(50)
        else:
            self._speak_next_chunk()

    def _cancel_chunk_reader(self) -> None:
        """Stop the chunk reader without triggering on_complete."""
        self._chunk_cancel = True
        self._chunk_active = False

    # ------------------------------------------------------------------
    # Event callbacks (called from SAPI event sink on main thread)
    # ------------------------------------------------------------------

    def _on_mark_reached(self, editor_offset: int, word_length: int) -> None:
        """Called by the event sink when a ``<mark>`` tag is reached.

        Locates the word text from :attr:`_current_word_list` and fires
        the caller's :data:`on_word_boundary` callback.
        """
        callback = self._chunk_on_word or self.on_word_boundary
        if callback is None:
            return
        # Find matching entry in the current word list
        word_text = ""
        for (off, ln, txt) in self._current_word_list:
            if off == editor_offset and ln == word_length:
                word_text = txt
                break
        try:
            callback(WordBoundaryEvent(editor_offset, word_length, word_text))
        except Exception:
            pass

    def _on_word_boundary_raw(self, char_pos: int, length: int) -> None:
        """Fallback: SAPI native word-boundary event (SSML-relative position).

        Only used when the ``<mark>``-based approach is not available or the
        SSML mark didn't fire (e.g. some voices ignore marks).
        The ``char_pos`` here is relative to the text passed to ``Speak()``,
        not the full editor buffer, so we attempt to map it.
        """
        callback = self._chunk_on_word or self.on_word_boundary
        if callback is None:
            return
        if not self._chunks or self._chunk_idx == 0:
            return
        # The current chunk is _chunk_idx - 1 (already incremented)
        current_chunk_idx = self._chunk_idx - 1
        if current_chunk_idx < len(self._chunks):
            _chunk_text, chunk_base = self._chunks[current_chunk_idx]
            global_off = chunk_base + char_pos
            try:
                callback(WordBoundaryEvent(global_off, length, ""))
            except Exception:
                pass

    def _on_stream_ended(self) -> None:
        """Called when SAPI finishes a stream.  Advances the active chunk reader."""
        # SSML DOM chunk reader takes priority
        if self._ssml_chunk_active and not self._ssml_chunk_cancel:
            try:
                import wx
                wx.CallAfter(self._speak_next_ssml_chunk)
            except Exception:
                pass
            return
        # Fall back to plain-text chunk reader
        if self._chunk_active and not self._chunk_cancel:
            try:
                import wx
                wx.CallAfter(self._speak_next_chunk)
            except Exception:
                pass

    # ------------------------------------------------------------------
    # stop / pause
    # ------------------------------------------------------------------

    def stop(self) -> None:
        """Stop speech immediately and cancel both chunk readers."""
        self._cancel_chunk_reader()
        self._cancel_ssml_chunk_reader()
        self._is_paused = False
        if not self._available:
            return
        try:
            self._voice.Speak("", _SVSFlagsAsync | _SVSFPurgeBeforeSpeak)
        except Exception:
            pass

    def pause(self) -> None:
        """Toggle pause / resume of current speech."""
        if not self._available:
            return
        try:
            if self._is_paused:
                self._voice.Resume()
                self._is_paused = False
            else:
                self._voice.Pause()
                self._is_paused = True
        except Exception:
            pass

    @property
    def is_speaking(self) -> bool:
        """``True`` if SAPI is currently synthesising audio."""
        if not self._available:
            return False
        try:
            return int(self._voice.Status.RunningState) == 2
        except Exception:
            return False

    @property
    def is_paused_state(self) -> bool:
        return self._is_paused

    def is_reading(self) -> bool:
        """True when the engine is actively reading chunks (not a one-shot speak)."""
        return self._chunk_active or self._ssml_chunk_active

    # ------------------------------------------------------------------
    # Granularity helpers (editor-based, single-shot speak)
    # ------------------------------------------------------------------

    def speak_all(self, editor, document=None) -> None:
        """Speak the entire page using chunked reading with word indexing.

        When *document* is supplied and has a populated DOM for the current
        page, DOM-aware SSML (with element styles and per-run language) is used
        instead of plain-text chunking.
        """
        # Try DOM path first
        if document is not None:
            try:
                dom = getattr(document, "dom", None)
                if dom is not None:
                    pages = getattr(dom, "pages", [])
                    idx   = getattr(document, "current_page_index", 0)
                    if 0 <= idx < len(pages) and pages[idx].blocks:
                        editor_text = editor.GetValue() if editor else ""
                        self.speak_page_from_dom(pages[idx], editor_text=editor_text)
                        return
            except Exception:
                pass

        # Fall back to plain-text chunked reader
        text = editor.GetValue()
        if text.strip():
            self.speak_chunked(text, base_offset=0,
                               on_word_boundary=self.on_word_boundary)
        else:
            self.speak("document is empty")

    def speak_from_cursor(self, editor) -> None:
        """Speak from the insertion point to the end (chunked)."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        tail = text[pos:]
        if tail.strip():
            self.speak_chunked(tail, base_offset=pos,
                               on_word_boundary=self.on_word_boundary)
        else:
            self.speak("end of document")

    def speak_character(self, editor) -> None:
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        if 0 <= pos < len(text):
            ch = text[pos]
            self.speak("space" if ch == " " else ("new line" if ch in "\r\n" else ch))
        else:
            self.speak("end of document")

    def speak_word(self, editor) -> None:
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        word = _word_at(text, pos)
        self.speak(word if word else "blank")

    def speak_line(self, editor) -> None:
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        line = _line_at(text, pos)
        self.speak(line.strip() if line and line.strip() else "blank line")

    def speak_sentence(self, editor) -> None:
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        sent = _sentence_at(text, pos)
        self.speak(sent if sent else "blank")

    def speak_paragraph(self, editor) -> None:
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        para = _paragraph_at(text, pos)
        self.speak(para if para else "blank paragraph")

    def speak_page(self, editor, document=None) -> None:
        """Speak the current page.

        When *document* has a populated DOM page, DOM-aware SSML is used;
        otherwise falls back to plain-text chunked reading.
        """
        # Try DOM path first
        if document is not None:
            try:
                dom = getattr(document, "dom", None)
                if dom is not None:
                    pages = getattr(dom, "pages", [])
                    idx   = getattr(document, "current_page_index", 0)
                    if 0 <= idx < len(pages) and pages[idx].blocks:
                        editor_text = editor.GetValue() if editor else ""
                        self.speak_page_from_dom(pages[idx], editor_text=editor_text)
                        return
            except Exception:
                pass

        # Fall back to plain-text chunked reader
        text = editor.GetValue()
        if text.strip():
            self.speak_chunked(text, base_offset=0,
                               on_word_boundary=self.on_word_boundary)
        else:
            self.speak("page is empty")

    # ------------------------------------------------------------------
    # Bidirectional navigation helpers
    # ------------------------------------------------------------------

    def speak_prev_word(self, editor) -> None:
        text    = editor.GetValue()
        pos     = editor.GetInsertionPoint()
        new_pos = _prev_word_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        self.speak(_word_at(text, new_pos) or "blank")

    def speak_next_word(self, editor) -> None:
        text    = editor.GetValue()
        pos     = editor.GetInsertionPoint()
        new_pos = _next_word_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        self.speak(_word_at(text, new_pos) or "blank")

    def speak_prev_line(self, editor) -> None:
        text    = editor.GetValue()
        pos     = editor.GetInsertionPoint()
        new_pos = _prev_line_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        line    = _line_at(text, new_pos)
        self.speak(line.strip() if line and line.strip() else "blank line")

    def speak_next_line(self, editor) -> None:
        text    = editor.GetValue()
        pos     = editor.GetInsertionPoint()
        new_pos = _next_line_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        line    = _line_at(text, new_pos)
        self.speak(line.strip() if line and line.strip() else "blank line")

    def speak_prev_sentence(self, editor) -> None:
        text    = editor.GetValue()
        pos     = editor.GetInsertionPoint()
        new_pos = _prev_sentence_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        self.speak(_sentence_at(text, new_pos) or "blank")

    def speak_next_sentence(self, editor) -> None:
        text    = editor.GetValue()
        pos     = editor.GetInsertionPoint()
        new_pos = _next_sentence_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        self.speak(_sentence_at(text, new_pos) or "blank")

    def speak_prev_paragraph(self, editor) -> None:
        text    = editor.GetValue()
        pos     = editor.GetInsertionPoint()
        new_pos = _prev_paragraph_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        self.speak(_paragraph_at(text, new_pos) or "blank paragraph")

    def speak_next_paragraph(self, editor) -> None:
        text    = editor.GetValue()
        pos     = editor.GetInsertionPoint()
        new_pos = _next_paragraph_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        self.speak(_paragraph_at(text, new_pos) or "blank paragraph")

    # ------------------------------------------------------------------
    # Pronunciation dictionary
    # ------------------------------------------------------------------

    def _load_pronunciation_dict(self, db) -> None:
        self._pronunc = {}
        try:
            mapping = db.build_pronunciation_map(["global"])
            self._pronunc = mapping
        except Exception:
            pass

    def reload_pronunciation(self, db) -> None:
        self._load_pronunciation_dict(db)

    def _build_ssml(self, text: str) -> str:
        """Return ``<speak>…</speak>`` with pronunciation substitutions applied."""
        inner = self._apply_pronunciations(text)
        pitch = self._pitch
        if pitch != 0:
            sign  = "+" if pitch >= 0 else ""
            inner = f'<prosody pitch="{sign}{pitch}st">{inner}</prosody>'
        return f"<speak>{inner}</speak>"

    def _apply_pronunciations(self, text: str) -> str:
        """Return XML-escaped *text* with IPA phoneme tags substituted."""
        if not self._pronunc:
            return _xml_escape(text)
        try:
            pattern = "|".join(
                r"\b" + re.escape(w) + r"\b" for w in self._pronunc
            )
            parts: list[str] = []
            last = 0
            for m in re.finditer(pattern, text, re.IGNORECASE):
                parts.append(_xml_escape(text[last:m.start()]))
                word    = m.group(0)
                phoneme = self._pronunc.get(word.lower(), "")
                if phoneme:
                    parts.append(
                        f'<phoneme alphabet="ipa" ph="{_xml_escape(phoneme)}">'
                        f"{_xml_escape(word)}</phoneme>"
                    )
                else:
                    parts.append(_xml_escape(word))
                last = m.end()
            parts.append(_xml_escape(text[last:]))
            return "".join(parts)
        except re.error:
            return _xml_escape(text)

    # ------------------------------------------------------------------
    # Document context — element styles + language for DOM-aware SSML
    # ------------------------------------------------------------------

    def set_document_context(self, document, db=None) -> None:
        """Update the engine's document language and element styles.

        Parameters
        ----------
        document:
            An :class:`~scan_master.document.ScanMasterDocument` instance.  Only the
            ``dom`` and ``lang`` attributes are accessed.
        db:
            Optional :class:`~scan_master.db.DBManager`.  When supplied the active
            speech profile's element styles are loaded from the database.
        """
        try:
            if hasattr(document, "dom") and document.dom is not None:
                self._doc_lang = document.dom.lang or "en-US"
            elif hasattr(document, "lang"):
                self._doc_lang = document.lang or "en-US"
            else:
                self._doc_lang = "en-US"
        except Exception:
            self._doc_lang = "en-US"
        if db is not None:
            self.load_element_styles_from_active_profile(db)

    def load_element_styles(self, db, profile_id: int) -> None:
        """Load element speech styles for *profile_id* from *db*.

        Populates :attr:`_element_styles` as::

            {"Heading 1": {"voice_id": "...", "rate": 2, "volume": 90, "pitch": 0}, …}
        """
        self._element_styles = {}
        try:
            rows = db.get_element_speech_styles(profile_id)
            for row in rows:
                self._element_styles[row["element"]] = {
                    "voice_id": row.get("voice_id", ""),
                    "rate":     int(row.get("rate",   0)),
                    "volume":   int(row.get("volume", 100)),
                    "pitch":    int(row.get("pitch",  0)),
                }
        except Exception:
            pass

    def load_element_styles_from_active_profile(self, db) -> None:
        """Convenience: load element styles for the currently active profile."""
        try:
            profile = db.get_active_speech_profile()
            if profile:
                pid = profile.get("id") if isinstance(profile, dict) else getattr(profile, "id", None)
                if pid is not None:
                    self.load_element_styles(db, pid)
        except Exception:
            pass

    # ------------------------------------------------------------------
    # DOM-aware SSML builder (block-by-block)
    # ------------------------------------------------------------------

    def _build_block_ssml(
        self,
        block,
        doc_lang: str,
        page_lang: str,
        base_editor_offset: int = 0,
        word_tracking: bool = False,
    ) -> str:
        """Build a complete ``<speak>…</speak>`` SSML string for one DOM block.

        Applies (in order):
        1. Element voice wrapper (``<voice name="…">``) from element style.
        2. Element prosody wrapper (``<prosody rate=… volume=… pitch=…>``)
           merged with the global pitch offset.
        3. Per-run ``<lang xml:lang="…">`` when the run language differs from
           the document language.
        4. Run-level SSML tags from :attr:`run.ssml_tag` / :attr:`run.ssml_attrs`.
        5. Pronunciation substitutions via :meth:`_apply_pronunciations`.

        When *word_tracking* is ``True`` and :attr:`on_word_boundary` is set,
        ``<mark name="wb_{editor_offset}_{word_length}"/>`` tags are inserted
        before each word so the cursor can follow speech.
        """
        # Resolve effective language for the block
        block_lang = getattr(block, "lang", "") or page_lang or doc_lang or "en-US"

        # Look up element style (exact match → "Normal" → empty)
        elem_style = (
            self._element_styles.get(block.style)
            or self._element_styles.get("Normal")
            or {}
        )

        # Collect all runs
        runs = getattr(block, "runs", [])
        # Skip image/table/break blocks with no text runs
        if not runs:
            return ""

        # Running character offset within the block (for word mark positions)
        run_char_offset = base_editor_offset

        # Build run fragments
        run_parts: list[str] = []
        for run in runs:
            run_text = getattr(run, "text", "")
            if not run_text:
                continue

            run_lang = (
                getattr(run, "lang", "") or block_lang
            )
            need_lang = run_lang and run_lang != doc_lang

            # Open run-level SSML tag if present
            ssml_tag   = getattr(run, "ssml_tag", "")
            ssml_attrs = getattr(run, "ssml_attrs", {})

            open_tags:  list[str] = []
            close_tags: list[str] = []

            if need_lang:
                open_tags.append(f'<lang xml:lang="{_xml_escape(run_lang)}">')
                close_tags.insert(0, "</lang>")

            if ssml_tag:
                attr_str = " ".join(
                    f'{k}="{_xml_escape(v)}"' for k, v in ssml_attrs.items()
                )
                open_tags.append(f"<{ssml_tag} {attr_str}>" if attr_str else f"<{ssml_tag}>")
                close_tags.insert(0, f"</{ssml_tag}>")

            if word_tracking and self.on_word_boundary is not None:
                import re as _re
                parts_inner: list[str] = []
                pos = 0
                for wm in _re.finditer(r'\S+', run_text):
                    if wm.start() > pos:
                        parts_inner.append(_xml_escape(run_text[pos:wm.start()]))
                    word_off = run_char_offset + wm.start()
                    parts_inner.append(
                        f'<mark name="wb_{word_off}_{len(wm.group())}"/>'
                    )
                    parts_inner.append(
                        _xml_escape(self._apply_pronunciations(wm.group()))
                    )
                    pos = wm.end()
                if pos < len(run_text):
                    parts_inner.append(_xml_escape(run_text[pos:]))
                inner = "".join(parts_inner)
            else:
                inner = self._apply_pronunciations(run_text)

            run_parts.append("".join(open_tags) + inner + "".join(close_tags))
            run_char_offset += len(run_text) + 1   # advance past run text + separator

        if not run_parts:
            return ""

        body = "".join(run_parts)

        # Apply element prosody wrapper
        rate     = elem_style.get("rate",   0)
        volume   = elem_style.get("volume", 100)
        # Merge global pitch with element pitch override
        pitch    = elem_style.get("pitch",  0) + self._pitch

        rate_str   = f'rate="{rate * 10:+d}%"'   if rate   != 0              else ""
        volume_str = f'volume="{volume}%"'         if volume != 100            else ""
        pitch_str  = f'pitch="{pitch:+d}st"'       if pitch  != 0              else ""
        prosody_attrs = " ".join(s for s in (rate_str, volume_str, pitch_str) if s)

        if prosody_attrs:
            body = f'<prosody {prosody_attrs}>{body}</prosody>'
        elif self._pitch != 0:
            # No element style but global pitch is set
            sign = "+" if self._pitch >= 0 else ""
            body = f'<prosody pitch="{sign}{self._pitch}st">{body}</prosody>'

        # Apply element voice wrapper (outermost)
        voice_id = elem_style.get("voice_id", "")
        if voice_id:
            body = f'<voice name="{_xml_escape(voice_id)}">{body}</voice>'

        return f"<speak>{body}</speak>"

    # ------------------------------------------------------------------
    # DOM-aware SSML chunk reader
    # ------------------------------------------------------------------

    def speak_page_from_dom(
        self, page, on_complete=None, editor_text: str = ""
    ) -> None:
        """Speak a DOM page block-by-block using element styles and per-run language.

        Parameters
        ----------
        page:
            An :class:`~scan_master.dom.Page` DOM node.
        on_complete:
            Optional callable fired when all blocks have been spoken.
        editor_text:
            Plain text currently shown in the editor (from ``editor.GetValue()``).
            When provided, ``<mark>`` tags are injected at each word position so
            that the :attr:`on_word_boundary` callback can track the cursor.
        """
        doc_lang  = self._doc_lang or "en-US"
        page_lang = getattr(page, "lang", "") or doc_lang
        do_marks  = bool(editor_text and self.on_word_boundary is not None)

        chunks: list[str] = []
        cursor = 0   # running character offset into editor_text

        for block in getattr(page, "blocks", []):
            # Build the block's plain text (for offset searching)
            block_plain = " ".join(
                getattr(r, "text", "")
                for r in getattr(block, "runs", [])
                if getattr(r, "text", "")
            )

            # Find the block's starting offset in the editor text
            if do_marks and block_plain:
                found = editor_text.find(block_plain, cursor)
                block_offset = found if found >= 0 else cursor
            else:
                block_offset = cursor

            ssml = self._build_block_ssml(
                block, doc_lang, page_lang,
                base_editor_offset=block_offset,
                word_tracking=do_marks,
            )
            if ssml:
                chunks.append(ssml)

            # Advance cursor past this block's text + paragraph separator
            cursor = block_offset + len(block_plain) + 1

        if not chunks:
            if on_complete:
                try:
                    on_complete()
                except Exception:
                    pass
            return

        self._speak_ssml_chunk_list(chunks, on_complete)

    def _speak_ssml_chunk_list(
        self, chunks: list[str], on_complete=None
    ) -> None:
        """Begin speaking a pre-built list of ``<speak>…</speak>`` SSML strings.

        Stops any currently active plain-text chunk reader first.
        """
        self.stop()  # clears both chunk readers + cancels SAPI

        self._ssml_chunks            = chunks
        self._ssml_chunk_idx         = 0
        self._ssml_chunk_on_complete = on_complete
        self._ssml_chunk_cancel      = False
        self._ssml_chunk_active      = True

        self._speak_next_ssml_chunk()

    def _speak_next_ssml_chunk(self) -> None:
        """Speak the next SSML chunk.  Called on the main thread."""
        if self._ssml_chunk_cancel or not self._ssml_chunk_active:
            return
        if self._ssml_chunk_idx >= len(self._ssml_chunks):
            # All chunks finished — fire completion callback
            self._ssml_chunk_active = False
            if self._ssml_chunk_on_complete:
                try:
                    self._ssml_chunk_on_complete()
                except Exception:
                    pass
            return

        ssml = self._ssml_chunks[self._ssml_chunk_idx]
        self._ssml_chunk_idx += 1

        self._is_paused = False
        flags = _SVSFlagsAsync | _SVSFPurgeBeforeSpeak
        try:
            self._voice.Speak(ssml, flags | _SVSFIsXML)
        except Exception:
            # Strip tags and try plain text as fallback
            plain = re.sub(r"<[^>]+>", " ", ssml).strip()
            try:
                self._voice.Speak(plain, flags)
            except Exception:
                self._ssml_chunk_active = False
                return

        self._schedule_ssml_chunk_advance()

    def _schedule_ssml_chunk_advance(self, delay_ms: int = 50) -> None:
        """Schedule :meth:`_poll_ssml_chunk_advance` on the main thread."""
        try:
            import wx
            wx.CallLater(delay_ms, self._poll_ssml_chunk_advance)
        except Exception:
            t = threading.Timer(delay_ms / 1000.0, self._poll_ssml_chunk_advance)
            t.daemon = True
            t.start()

    def _poll_ssml_chunk_advance(self) -> None:
        """Called on the main thread; advance to next SSML chunk when ready."""
        if self._ssml_chunk_cancel or not self._ssml_chunk_active:
            return
        if self.is_speaking:
            self._schedule_ssml_chunk_advance(50)
        else:
            self._speak_next_ssml_chunk()

    def _cancel_ssml_chunk_reader(self) -> None:
        """Stop the SSML chunk reader without triggering on_complete."""
        self._ssml_chunk_cancel = True
        self._ssml_chunk_active = False


# ---------------------------------------------------------------------------
# WindowsTTSEngine  (WinRT / OneCore backend)
# ---------------------------------------------------------------------------

def _run_async(coro):
    """Run an asyncio coroutine in a fresh event loop (thread-safe)."""
    import asyncio
    loop = asyncio.new_event_loop()
    try:
        return loop.run_until_complete(coro)
    finally:
        loop.close()


class WindowsTTSEngine:
    """WinRT ``Windows.Media.SpeechSynthesis`` backend.

    Provides access to modern Windows 10+ OneCore voices (Aria, Jenny, Guy,
    …) that are not exposed through the legacy SAPI5 interface.

    Speaking is handled in a daemon background thread so the main thread is
    never blocked.  Audio is synthesised to an in-memory WAV byte stream and
    played via ``winsound.PlaySound`` (SND_MEMORY).

    Requirements
    ~~~~~~~~~~~~
    Install the ``winrt`` namespace packages::

        pip install winrt-Windows.Media.SpeechSynthesis
                    winrt-Windows.Media.Playback
                    winrt-Windows.Storage.Streams
                    winrt-Windows.Globalization
                    winrt-Windows.Foundation

    If these packages are not installed, :meth:`initialize` returns ``False``
    and all other methods are no-ops.
    """

    def __init__(self) -> None:
        self._available: bool           = False
        self._voices: list[VoiceInfo]   = []
        self._rate: int                 = 0
        self._volume: int               = 100
        self._pitch: int                = 0
        self._is_speaking: bool         = False
        self._is_paused: bool           = False
        self._speak_thread: Optional[threading.Thread] = None
        self._cancel_event                             = threading.Event()

        # Chunked-reader state (mirrors SAPIEngine)
        self._chunks: list[tuple[str, int]]         = []
        self._chunk_idx: int                        = 0
        self._chunk_on_word: Optional[Callable]     = None
        self._chunk_on_complete: Optional[Callable] = None
        self._chunk_active: bool                    = False
        self._chunk_cancel: bool                    = False

        # Public word-boundary callback
        self.on_word_boundary: Optional[Callable[[WordBoundaryEvent], None]] = None

        # Active voice ID for synthesis
        self._active_voice_id: str = ""

    def initialize(self) -> bool:
        """Initialise the WinRT synthesiser.  Returns ``True`` on success."""
        if self._available:
            return True
        try:
            self._voices = _run_async(self._list_voices_async())
            self._available = True
        except Exception:
            self._available = False
        return self._available

    async def _list_voices_async(self) -> list[VoiceInfo]:
        from winrt.windows.media.speechsynthesis import (  # type: ignore[import]
            SpeechSynthesizer,
        )
        result: list[VoiceInfo] = []
        all_voices = SpeechSynthesizer.all_voices
        for v in all_voices:
            lang   = getattr(v, "language", "") or "unknown"
            dn     = getattr(v, "display_name", f"Voice {len(result)}")
            vid    = getattr(v, "id", dn)
            # Gender attribute varies by winrt version
            try:
                g_val  = str(getattr(v, "gender", "")).lower()
                gender = "female" if "female" in g_val else (
                    "male" if "male" in g_val else "neutral"
                )
            except Exception:
                gender = "neutral"
            is_neural = "neural" in dn.lower() or "online" in dn.lower()
            result.append(VoiceInfo(
                id=vid, name=dn, lang=lang,
                engine="winrt", gender=gender, is_neural=is_neural,
            ))
        return result

    # ------------------------------------------------------------------
    # Protocol interface
    # ------------------------------------------------------------------

    def list_voices(self) -> list[VoiceInfo]:
        return self._voices

    def set_voice(self, voice_id: str) -> None:
        self._active_voice_id = voice_id

    def get_rate(self) -> int:
        return self._rate

    def set_rate(self, rate: int) -> None:
        self._rate = max(-10, min(10, int(rate)))

    def get_volume(self) -> int:
        return self._volume

    def set_volume(self, volume: int) -> None:
        self._volume = max(0, min(100, int(volume)))

    @property
    def is_speaking(self) -> bool:
        return self._is_speaking

    def is_reading(self) -> bool:
        """True when the engine is actively reading chunks (not a one-shot speak)."""
        return self._chunk_active

    def speak(self, text: str, interrupt: bool = True) -> None:
        """Speak *text* using WinRT synthesis in a background thread."""
        if not self._available or not text.strip():
            return
        if interrupt:
            self.stop()
        self._cancel_event.clear()
        self._speak_thread = threading.Thread(
            target=self._speak_worker, args=(text,), daemon=True
        )
        self._speak_thread.start()

    def speak_chunked(
        self,
        text: str,
        base_offset: int = 0,
        on_word_boundary: Optional[Callable[[WordBoundaryEvent], None]] = None,
        on_complete: Optional[Callable[[], None]] = None,
    ) -> None:
        """Speak *text* in chunks with word-level indexing (WinRT backend)."""
        self.stop()
        self._chunks            = _split_into_chunks(text, base_offset)
        self._chunk_idx         = 0
        self._chunk_on_word     = on_word_boundary or self.on_word_boundary
        self._chunk_on_complete = on_complete
        self._chunk_cancel      = False
        self._chunk_active      = True
        self._speak_next_chunk_winrt()

    def _speak_next_chunk_winrt(self) -> None:
        if self._chunk_cancel or not self._chunk_active:
            return
        if self._chunk_idx >= len(self._chunks):
            self._chunk_active = False
            if self._chunk_on_complete:
                try:
                    self._chunk_on_complete()
                except Exception:
                    pass
            return
        chunk_text, chunk_offset = self._chunks[self._chunk_idx]
        self._chunk_idx += 1
        # Compute word positions for indexing
        word_list = [
            (chunk_offset + m.start(), m.end() - m.start(), m.group())
            for m in _WORD_RE.finditer(chunk_text)
        ]
        self._cancel_event.clear()
        self._speak_thread = threading.Thread(
            target=self._speak_worker_chunked,
            args=(chunk_text, word_list),
            daemon=True,
        )
        self._speak_thread.start()

    def _speak_worker(self, text: str) -> None:
        self._is_speaking = True
        try:
            audio = _run_async(self._synthesize_async(text))
            if audio and not self._cancel_event.is_set():
                import winsound
                winsound.PlaySound(audio, winsound.SND_MEMORY | winsound.SND_NODEFAULT)
        except Exception:
            pass
        finally:
            self._is_speaking = False

    def _speak_worker_chunked(
        self,
        text: str,
        word_list: list[tuple[int, int, str]],
    ) -> None:
        self._is_speaking = True
        callback = self._chunk_on_word or self.on_word_boundary
        try:
            audio = _run_async(self._synthesize_async(text))
            if audio and not self._cancel_event.is_set():
                # Fire word callbacks at approximate intervals based on word count
                if callback and word_list:
                    # Simple heuristic: spread events evenly across speech duration
                    # (WinRT doesn't provide real-time word boundary events in this
                    #  synchronous model — a future enhancement can use
                    #  SpeechSynthesisStream.Markers for precise timing)
                    word_count = len(word_list)
                    # Play audio synchronously while emitting word events
                    self._play_with_word_events(audio, word_list, callback)
                else:
                    import winsound
                    winsound.PlaySound(
                        audio, winsound.SND_MEMORY | winsound.SND_NODEFAULT
                    )
        except Exception:
            pass
        finally:
            self._is_speaking = False
            if self._chunk_active and not self._chunk_cancel:
                try:
                    import wx
                    wx.CallAfter(self._speak_next_chunk_winrt)
                except Exception:
                    self._speak_next_chunk_winrt()

    def _play_with_word_events(
        self,
        audio: bytes,
        word_list: list[tuple[int, int, str]],
        callback: Callable[[WordBoundaryEvent], None],
    ) -> None:
        """Play audio bytes while emitting word-boundary events at timed intervals.

        Since WinRT's synchronous audio model does not provide real-time word
        events, this implementation emits events at evenly-spaced intervals
        during playback.  Future versions may use
        ``SpeechSynthesisStream.Markers`` for accurate per-word timing.
        """
        import winsound
        import time

        if not word_list:
            winsound.PlaySound(audio, winsound.SND_MEMORY | winsound.SND_NODEFAULT)
            return

        # Estimate total duration from WAV header (bytes 28-31 = byte rate)
        duration_s = 1.0
        try:
            if len(audio) > 32:
                byte_rate  = int.from_bytes(audio[28:32], "little")
                data_start = audio.find(b"data") + 8
                if data_start > 8 and byte_rate > 0:
                    data_size  = int.from_bytes(audio[data_start - 4:data_start], "little")
                    duration_s = data_size / byte_rate
        except Exception:
            pass

        interval_s    = duration_s / len(word_list)
        event_thread  = threading.Thread(
            target=self._emit_word_events,
            args=(word_list, interval_s, callback),
            daemon=True,
        )
        event_thread.start()
        winsound.PlaySound(audio, winsound.SND_MEMORY | winsound.SND_NODEFAULT)

    def _emit_word_events(
        self,
        word_list: list[tuple[int, int, str]],
        interval_s: float,
        callback: Callable[[WordBoundaryEvent], None],
    ) -> None:
        import time
        for (offset, length, text) in word_list:
            if self._cancel_event.is_set():
                break
            try:
                callback(WordBoundaryEvent(offset, length, text))
            except Exception:
                pass
            time.sleep(interval_s)

    async def _synthesize_async(self, text: str) -> Optional[bytes]:
        """Synthesise *text* to WAV bytes using WinRT."""
        try:
            from winrt.windows.media.speechsynthesis import (  # type: ignore[import]
                SpeechSynthesizer,
            )
            from winrt.windows.storage.streams import (  # type: ignore[import]
                DataReader,
            )
            synth = SpeechSynthesizer()
            if self._active_voice_id:
                all_voices = SpeechSynthesizer.all_voices
                for v in all_voices:
                    if getattr(v, "id", "") == self._active_voice_id:
                        synth.voice = v
                        break
            # Apply rate via SSML prosody
            rate_pct = int((self._rate / 10.0) * 100)   # −10…+10 → −100%…+100%
            ssml = (
                f'<speak version="1.0" xml:lang="en-US">'
                f'<prosody rate="{rate_pct:+d}%" volume="{self._volume}%">'
                f"{_xml_escape(text)}"
                f"</prosody></speak>"
            )
            stream = await synth.synthesize_ssml_to_stream_async(ssml)
            size   = stream.size
            if size == 0:
                return None
            reader = DataReader(stream)
            await reader.load_async(size)
            buf = bytearray(size)
            reader.read_bytes(buf)
            return bytes(buf)
        except Exception:
            return None

    def stop(self) -> None:
        self._chunk_cancel = True
        self._chunk_active = False
        self._cancel_event.set()
        self._is_speaking  = False
        try:
            import winsound
            winsound.PlaySound(None, winsound.SND_PURGE)
        except Exception:
            pass

    def pause(self) -> None:
        """Toggle pause / resume for WinRT speech.

        ``winsound.PlaySound`` does not support mid-stream pause, so we
        simulate pause by stopping the current stream and setting a flag.
        Resuming restarts from the beginning of the current chunk — this is
        not perfect but is significantly better than a silent no-op.
        """
        if not self._available:
            return
        if self._is_speaking:
            # Pause: cancel current playback
            self._cancel_event.set()
            try:
                import winsound
                winsound.PlaySound(None, winsound.SND_PURGE)
            except Exception:
                pass
            self._is_speaking = False
            self._is_paused   = True
        elif getattr(self, "_is_paused", False):
            # Resume: restart the current chunk (best-effort)
            self._is_paused = False
            # Re-speak the most recent chunk index if chunk reader is active
            if self._chunk_active and self._chunk_idx > 0:
                self._chunk_idx -= 1       # step back one chunk
                self._chunk_cancel = False
                self._cancel_event.clear()
                try:
                    import wx
                    wx.CallAfter(self._speak_next_chunk)
                except Exception:
                    pass


# ---------------------------------------------------------------------------
# Aggregated voice listing (both engines)
# ---------------------------------------------------------------------------

def list_all_voices(
    sapi_engine: Optional[SAPIEngine] = None,
    winrt_engine: Optional[WindowsTTSEngine] = None,
) -> list[VoiceInfo]:
    """Return combined list of voices from both SAPI5 and WinRT backends.

    The result is sorted by language tag then by voice name, making it easy
    to populate a grouped tree view in the Speech Settings dialog.
    """
    voices: list[VoiceInfo] = []
    if sapi_engine is not None:
        voices.extend(sapi_engine.list_voices())
    if winrt_engine is not None:
        voices.extend(winrt_engine.list_voices())
    return sorted(voices, key=lambda v: (v.lang, v.name))


# ---------------------------------------------------------------------------
# Text granularity helpers  (module-level; used by SAPIEngine + unit tests)
# ---------------------------------------------------------------------------

def _word_at(text: str, pos: int) -> str:
    """Return the word that contains or immediately follows *pos*."""
    if not text:
        return ""
    pos   = max(0, min(pos, len(text) - 1))
    start = pos
    while start > 0 and (text[start - 1].isalnum() or text[start - 1] == "'"):
        start -= 1
    end = pos
    while end < len(text) and (text[end].isalnum() or text[end] == "'"):
        end += 1
    if start == end:
        while end < len(text) and not (text[end].isalnum() or text[end] == "'"):
            end += 1
        start = end
        while end < len(text) and (text[end].isalnum() or text[end] == "'"):
            end += 1
    return text[start:end]


def _line_at(text: str, pos: int) -> str:
    """Return the line (newline-split) containing *pos*."""
    if not text:
        return ""
    lines  = text.splitlines(keepends=True)
    offset = 0
    for line in lines:
        end = offset + len(line)
        if offset <= pos < end:
            return line.rstrip("\r\n")
        offset = end
    return (lines[-1].rstrip("\r\n")) if lines else ""


def _sentence_at(text: str, pos: int) -> str:
    """Return the sentence containing *pos* (delimited by ``. ! ?`` + whitespace)."""
    if not text:
        return ""
    bounds = [0]
    for m in re.finditer(r"[.!?]+\s+", text):
        bounds.append(m.end())
    bounds.append(len(text))
    for i in range(len(bounds) - 1):
        if bounds[i] <= pos < bounds[i + 1]:
            return text[bounds[i]:bounds[i + 1]].strip()
    return text[bounds[-2]:].strip()


def _paragraph_at(text: str, pos: int) -> str:
    """Return the paragraph containing *pos* (separated by ``\\n+``)."""
    if not text:
        return ""
    spans: list[tuple[int, int]] = []
    start = 0
    for m in re.finditer(r"\n+", text):
        spans.append((start, m.start()))
        start = m.end()
    spans.append((start, len(text)))
    for (s, e) in spans:
        if s <= pos <= e:
            return text[s:e].strip()
    return text[spans[-1][0]:].strip() if spans else ""


# ---------------------------------------------------------------------------
# Bidirectional navigation helpers
# ---------------------------------------------------------------------------

def _prev_word_start(text: str, pos: int) -> int:
    if not text or pos <= 0:
        return 0
    p = pos - 1
    while p > 0 and not (text[p].isalnum() or text[p] == "'"):
        p -= 1
    while p > 0 and (text[p - 1].isalnum() or text[p - 1] == "'"):
        p -= 1
    return max(0, p)


def _next_word_start(text: str, pos: int) -> int:
    if not text:
        return 0
    p = pos
    while p < len(text) and (text[p].isalnum() or text[p] == "'"):
        p += 1
    while p < len(text) and not (text[p].isalnum() or text[p] == "'"):
        p += 1
    return min(p, len(text))


def _prev_line_start(text: str, pos: int) -> int:
    if not text or pos <= 0:
        return 0
    cur_start = text.rfind("\n", 0, pos)
    cur_start = 0 if cur_start < 0 else cur_start + 1
    if cur_start <= 0:
        return 0
    prev_end   = cur_start - 1
    prev_start = text.rfind("\n", 0, prev_end)
    return 0 if prev_start < 0 else prev_start + 1


def _next_line_start(text: str, pos: int) -> int:
    if not text:
        return 0
    nl = text.find("\n", pos)
    if nl < 0 or nl + 1 >= len(text):
        return len(text)
    return nl + 1


def _sentence_boundaries(text: str) -> list[int]:
    bounds = [0]
    for m in re.finditer(r"[.!?]+\s+", text):
        bounds.append(m.end())
    bounds.append(len(text))
    return bounds


def _prev_sentence_start(text: str, pos: int) -> int:
    bounds = _sentence_boundaries(text)
    for i in range(len(bounds) - 1):
        if bounds[i] <= pos < bounds[i + 1]:
            return bounds[max(0, i - 1)]
    return bounds[-2] if len(bounds) >= 2 else 0


def _next_sentence_start(text: str, pos: int) -> int:
    bounds = _sentence_boundaries(text)
    for i in range(len(bounds) - 1):
        if bounds[i] <= pos < bounds[i + 1]:
            return bounds[min(i + 1, len(bounds) - 1)]
    return len(text)


def _paragraph_spans(text: str) -> list[tuple[int, int]]:
    spans: list[tuple[int, int]] = []
    start = 0
    for m in re.finditer(r"\n+", text):
        spans.append((start, m.start()))
        start = m.end()
    spans.append((start, len(text)))
    return spans


def _prev_paragraph_start(text: str, pos: int) -> int:
    spans = _paragraph_spans(text)
    for i, (s, e) in enumerate(spans):
        if s <= pos <= e:
            return spans[max(0, i - 1)][0]
    return 0


def _next_paragraph_start(text: str, pos: int) -> int:
    spans = _paragraph_spans(text)
    for i, (s, e) in enumerate(spans):
        if s <= pos <= e:
            if i + 1 < len(spans):
                return spans[i + 1][0]
            return len(text)
    return len(text)
