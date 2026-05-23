"""ArcScan SAPI speech engine.

Drives Windows Speech API 5.x (SAPI.SpVoice) via win32com.client for
fully responsive accessible text-to-speech.  All speech is asynchronous;
:meth:`stop` purges the queue immediately.

Usage::

    from arcscan.speech_engine import SAPIEngine

    engine = SAPIEngine.get_instance()
    if engine.initialize(db):
        engine.speak_all(editor)
"""

from __future__ import annotations

import re
from typing import Optional


# ---------------------------------------------------------------------------
# SAPI SpeechVoiceSpeakFlags
# ---------------------------------------------------------------------------

_SVSFDefault          = 0
_SVSFlagsAsync        = 1
_SVSFPurgeBeforeSpeak = 2
_SVSFIsXML            = 8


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
    """Convert a hex LCID string (e.g. '409') to a BCP47 tag."""
    try:
        return _LCID_TO_BCP47.get(int(lcid_hex, 16), f"x-lcid-{lcid_hex}")
    except (ValueError, TypeError):
        return "unknown"


def _xml_escape(s: str) -> str:
    """Escape text for embedding in XML/SSML."""
    return (
        s.replace("&", "&amp;")
         .replace("<", "&lt;")
         .replace(">", "&gt;")
         .replace('"', "&quot;")
    )


# ---------------------------------------------------------------------------
# SAPIEngine
# ---------------------------------------------------------------------------

class SAPIEngine:
    """Singleton wrapper around SAPI.SpVoice.

    Call :meth:`initialize` before any other method; it returns ``False`` if
    SAPI is not available (COM failure, or running outside Windows).
    """

    _instance: Optional["SAPIEngine"] = None

    def __init__(self) -> None:
        self._voice = None
        self._available = False
        self._is_paused = False
        self._pronunc: dict[str, str] = {}    # word (lower) → IPA phoneme

    @classmethod
    def get_instance(cls) -> "SAPIEngine":
        if cls._instance is None:
            cls._instance = SAPIEngine()
        return cls._instance

    # ------------------------------------------------------------------
    # Initialisation
    # ------------------------------------------------------------------

    def initialize(self, db=None) -> bool:
        """Set up SAPI COM object.  Returns True on success."""
        if self._available:
            return True
        try:
            import win32com.client
            self._voice = win32com.client.Dispatch("SAPI.SpVoice")
            self._available = True
        except Exception:
            return False
        if db is not None:
            self._load_pronunciation_dict(db)
        return True

    def is_available(self) -> bool:
        return self._available

    # ------------------------------------------------------------------
    # Voice enumeration
    # ------------------------------------------------------------------

    def enumerate_voices(self) -> list[dict]:
        """Return a list of voice info dicts.

        Each dict: ``{id: int, name: str, language_bcp47: str}``.
        """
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
        """Return sorted list of unique BCP47 language tags for installed voices."""
        return sorted({v["language_bcp47"] for v in self.enumerate_voices()})

    # ------------------------------------------------------------------
    # Voice / profile settings
    # ------------------------------------------------------------------

    def set_voice_by_index(self, index: int) -> bool:
        """Select a voice by its enumerate_voices() index."""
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
        """Set speech rate.  SAPI range: -10 to 10 (default 0)."""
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
        """Return the index of the current voice, or -1."""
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

    # ------------------------------------------------------------------
    # Core speech operations
    # ------------------------------------------------------------------

    def speak(self, text: str, interrupt: bool = True) -> None:
        """Speak plain text asynchronously."""
        if not self._available or not text.strip():
            return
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

    def stop(self) -> None:
        """Stop speech immediately and clear the queue."""
        if not self._available:
            return
        self._is_paused = False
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
        """True if SAPI is currently synthesising speech."""
        if not self._available:
            return False
        try:
            return int(self._voice.Status.RunningState) == 2
        except Exception:
            return False

    @property
    def is_paused_state(self) -> bool:
        return self._is_paused

    # ------------------------------------------------------------------
    # Granularity helpers
    # ------------------------------------------------------------------

    def speak_all(self, editor) -> None:
        """Speak the entire document text."""
        text = editor.GetValue()
        self.speak(text if text.strip() else "document is empty")

    def speak_from_cursor(self, editor) -> None:
        """Speak from the current insertion point to the end."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        tail = text[pos:]
        self.speak(tail if tail.strip() else "end of document")

    def speak_character(self, editor) -> None:
        """Speak the character at the insertion point."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        if 0 <= pos < len(text):
            ch = text[pos]
            self.speak("space" if ch == " " else ("new line" if ch in "\r\n" else ch))
        else:
            self.speak("end of document")

    def speak_word(self, editor) -> None:
        """Speak the word at the insertion point."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        word = _word_at(text, pos)
        self.speak(word if word else "blank")

    def speak_line(self, editor) -> None:
        """Speak the line containing the insertion point."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        line = _line_at(text, pos)
        self.speak(line.strip() if line and line.strip() else "blank line")

    def speak_sentence(self, editor) -> None:
        """Speak the sentence containing the insertion point."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        sent = _sentence_at(text, pos)
        self.speak(sent if sent else "blank")

    def speak_paragraph(self, editor) -> None:
        """Speak the paragraph containing the insertion point."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        para = _paragraph_at(text, pos)
        self.speak(para if para else "blank paragraph")

    def speak_page(self, editor) -> None:
        """Speak all text in the current page editor."""
        text = editor.GetValue()
        self.speak(text if text.strip() else "page is empty")

    # ------------------------------------------------------------------
    # Bidirectional navigation helpers
    # ------------------------------------------------------------------

    def speak_prev_word(self, editor) -> None:
        """Move caret to the previous word and speak it."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        new_pos = _prev_word_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        word = _word_at(text, new_pos)
        self.speak(word if word else "blank")

    def speak_next_word(self, editor) -> None:
        """Move caret to the next word and speak it."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        new_pos = _next_word_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        word = _word_at(text, new_pos)
        self.speak(word if word else "blank")

    def speak_prev_line(self, editor) -> None:
        """Move caret to the start of the previous line and speak it."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        new_pos = _prev_line_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        line = _line_at(text, new_pos)
        self.speak(line.strip() if line and line.strip() else "blank line")

    def speak_next_line(self, editor) -> None:
        """Move caret to the start of the next line and speak it."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        new_pos = _next_line_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        line = _line_at(text, new_pos)
        self.speak(line.strip() if line and line.strip() else "blank line")

    def speak_prev_sentence(self, editor) -> None:
        """Move caret to the previous sentence and speak it."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        new_pos = _prev_sentence_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        sent = _sentence_at(text, new_pos)
        self.speak(sent if sent else "blank")

    def speak_next_sentence(self, editor) -> None:
        """Move caret to the next sentence and speak it."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        new_pos = _next_sentence_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        sent = _sentence_at(text, new_pos)
        self.speak(sent if sent else "blank")

    def speak_prev_paragraph(self, editor) -> None:
        """Move caret to the previous paragraph and speak it."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        new_pos = _prev_paragraph_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        para = _paragraph_at(text, new_pos)
        self.speak(para if para else "blank paragraph")

    def speak_next_paragraph(self, editor) -> None:
        """Move caret to the next paragraph and speak it."""
        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()
        new_pos = _next_paragraph_start(text, pos)
        editor.SetInsertionPoint(new_pos)
        para = _paragraph_at(text, new_pos)
        self.speak(para if para else "blank paragraph")

    # ------------------------------------------------------------------
    # Pronunciation dictionary
    # ------------------------------------------------------------------

    def _load_pronunciation_dict(self, db) -> None:
        """Load pronunciation rules from the DB."""
        self._pronunc = {}
        try:
            mapping = db.build_pronunciation_map(["global"])
            self._pronunc = mapping  # already word.lower() → phoneme
        except Exception:
            pass

    def reload_pronunciation(self, db) -> None:
        """Re-read pronunciation dict from DB."""
        self._load_pronunciation_dict(db)

    def _build_ssml(self, text: str) -> str:
        """Return SSML-wrapped text with pronunciation substitutions applied."""
        if not self._pronunc:
            return f"<speak>{_xml_escape(text)}</speak>"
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
            return "<speak>" + "".join(parts) + "</speak>"
        except re.error:
            return f"<speak>{_xml_escape(text)}</speak>"


# ---------------------------------------------------------------------------
# Text granularity helpers (module-level; used by SAPIEngine and unit tests)
# ---------------------------------------------------------------------------

def _word_at(text: str, pos: int) -> str:
    """Return the word that contains or immediately follows *pos*."""
    if not text:
        return ""
    pos = max(0, min(pos, len(text) - 1))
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
    lines = text.splitlines(keepends=True)
    offset = 0
    for line in lines:
        end = offset + len(line)
        if offset <= pos < end:
            return line.rstrip("\r\n")
        offset = end
    return (lines[-1].rstrip("\r\n")) if lines else ""


def _sentence_at(text: str, pos: int) -> str:
    """Return the sentence that contains *pos*.

    Sentences are delimited by '.', '!', or '?' followed by whitespace.
    """
    if not text:
        return ""
    boundaries = [0]
    for m in re.finditer(r"[.!?]+\s+", text):
        boundaries.append(m.end())
    boundaries.append(len(text))
    for i in range(len(boundaries) - 1):
        if boundaries[i] <= pos < boundaries[i + 1]:
            return text[boundaries[i]:boundaries[i + 1]].strip()
    return text[boundaries[-2]:].strip()


def _paragraph_at(text: str, pos: int) -> str:
    """Return the paragraph that contains *pos*.

    Paragraphs are separated by one or more blank lines (\\n\\n+) or by a
    single newline if no blank lines exist.
    """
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
    """Return the start position of the word before *pos*."""
    if not text or pos <= 0:
        return 0
    p = pos - 1
    # Skip back over any trailing non-word chars
    while p > 0 and not (text[p].isalnum() or text[p] == "'"):
        p -= 1
    # Skip back over the word
    while p > 0 and (text[p - 1].isalnum() or text[p - 1] == "'"):
        p -= 1
    return max(0, p)


def _next_word_start(text: str, pos: int) -> int:
    """Return the start position of the next word after *pos*."""
    if not text:
        return 0
    p = pos
    # Skip forward over current word characters
    while p < len(text) and (text[p].isalnum() or text[p] == "'"):
        p += 1
    # Skip forward over non-word characters to reach the next word
    while p < len(text) and not (text[p].isalnum() or text[p] == "'"):
        p += 1
    return min(p, len(text))


def _prev_line_start(text: str, pos: int) -> int:
    """Return the start position of the line before the one containing *pos*."""
    if not text or pos <= 0:
        return 0
    # Find start of current line
    cur_start = text.rfind("\n", 0, pos)
    cur_start = 0 if cur_start < 0 else cur_start + 1
    if cur_start <= 0:
        return 0
    # Find start of previous line
    prev_end = cur_start - 1   # the \n before current line
    prev_start = text.rfind("\n", 0, prev_end)
    return 0 if prev_start < 0 else prev_start + 1


def _next_line_start(text: str, pos: int) -> int:
    """Return the start position of the line after the one containing *pos*."""
    if not text:
        return 0
    nl = text.find("\n", pos)
    if nl < 0 or nl + 1 >= len(text):
        return len(text)
    return nl + 1


def _sentence_boundaries(text: str) -> list[int]:
    """Return sorted list of sentence-start positions (including 0 and len)."""
    bounds = [0]
    for m in re.finditer(r"[.!?]+\s+", text):
        bounds.append(m.end())
    bounds.append(len(text))
    return bounds


def _prev_sentence_start(text: str, pos: int) -> int:
    """Return the start position of the sentence before the one at *pos*."""
    bounds = _sentence_boundaries(text)
    # Find which sentence contains pos
    for i in range(len(bounds) - 1):
        if bounds[i] <= pos < bounds[i + 1]:
            # Return start of previous sentence
            return bounds[max(0, i - 1)]
    return bounds[-2] if len(bounds) >= 2 else 0


def _next_sentence_start(text: str, pos: int) -> int:
    """Return the start position of the next sentence after *pos*."""
    bounds = _sentence_boundaries(text)
    for i in range(len(bounds) - 1):
        if bounds[i] <= pos < bounds[i + 1]:
            return bounds[min(i + 1, len(bounds) - 1)]
    return len(text)


def _paragraph_spans(text: str) -> list[tuple[int, int]]:
    """Return list of (start, end) for each paragraph."""
    spans: list[tuple[int, int]] = []
    start = 0
    for m in re.finditer(r"\n+", text):
        spans.append((start, m.start()))
        start = m.end()
    spans.append((start, len(text)))
    return spans


def _prev_paragraph_start(text: str, pos: int) -> int:
    """Return the start position of the paragraph before the one at *pos*."""
    spans = _paragraph_spans(text)
    for i, (s, e) in enumerate(spans):
        if s <= pos <= e:
            return spans[max(0, i - 1)][0]
    return 0


def _next_paragraph_start(text: str, pos: int) -> int:
    """Return the start position of the paragraph after the one at *pos*."""
    spans = _paragraph_spans(text)
    for i, (s, e) in enumerate(spans):
        if s <= pos <= e:
            if i + 1 < len(spans):
                return spans[i + 1][0]
            return len(text)
    return len(text)
