from scanmaster_app.read_aloud import StyleOverride, read_all
from scanmaster_app.speech_chunking import ChunkGranularity


class _FakeBridge:
    """Simulates a Writer document as a plain list of paragraph strings,
    with a cursor index - fast, no real LibreOffice needed to test the
    read_all control-flow logic itself."""

    def __init__(self, paragraphs, styles=None):
        self.paragraphs = paragraphs
        self.styles = styles or [""] * len(paragraphs)
        self.index = 0
        # Set by the test to simulate a user moving the cursor mid-speech.
        self.interrupt_after_speak_count = None
        self._speak_count = 0

    def get_cursor(self):
        return {"paragraph_text": self.paragraphs[self.index], "para_style_name": self.styles[self.index]}

    def move_paragraph(self, delta):
        new_index = self.index + delta
        if 0 <= new_index < len(self.paragraphs):
            self.index = new_index
            return True
        return False


class _FakeSpeaker:
    def __init__(self, bridge_to_interrupt=None):
        self.spoken = []
        self.voice_calls = []
        self.rate_calls = []
        self._bridge = bridge_to_interrupt

    def speak_blocking(self, text):
        self.spoken.append(text)
        if self._bridge is not None and len(self.spoken) == self._bridge.interrupt_after_speak_count:
            # Simulate the user clicking elsewhere in Writer while this
            # paragraph was being "spoken".
            self._bridge.index = len(self._bridge.paragraphs) - 1

    def set_voice_by_id(self, voice_id):
        self.voice_calls.append(voice_id)

    def set_rate(self, rate):
        self.rate_calls.append(rate)


class _FakeInterruptibleSpeaker:
    """A speaker with the real async+poll interruption hook - simulates
    stop becoming true PARTWAY THROUGH one "chunk" (something
    `speak_blocking` alone could never do, since it's a single opaque
    call): `should_stop` is checked `stop_after_n_calls` times before
    reporting interrupted, mirroring `Sapi5Voice.speak_interruptible`'s
    own real polling loop shape."""

    def __init__(self, stop_after_n_polls=None):
        self.spoken = []
        self.interruptible_calls = []
        self.stop_calls = 0
        self._stop_after_n_polls = stop_after_n_polls
        self._polls = 0

    def speak_blocking(self, text):  # pragma: no cover - must never be used when speak_interruptible exists
        raise AssertionError("speak_blocking should not be called when speak_interruptible is available")

    def speak_interruptible(self, text, should_stop):
        self.interruptible_calls.append(text)
        self._polls += 1
        if self._stop_after_n_polls is not None and self._polls >= self._stop_after_n_polls:
            self.stop_calls += 1
            return False
        self.spoken.append(text)
        return True


def test_read_all_speaks_every_non_empty_paragraph_in_order():
    bridge = _FakeBridge(["First.", "Second.", "Third."])
    speaker = _FakeSpeaker()
    count = read_all(bridge, speaker)
    assert speaker.spoken == ["First.", "Second.", "Third."]
    assert count == 3


def test_read_all_skips_empty_paragraphs_without_speaking_them():
    bridge = _FakeBridge(["First.", "", "   ", "Fourth."])
    speaker = _FakeSpeaker()
    count = read_all(bridge, speaker)
    assert speaker.spoken == ["First.", "Fourth."]
    assert count == 2


def test_read_all_starts_from_the_current_cursor_position_not_the_document_start():
    bridge = _FakeBridge(["First.", "Second.", "Third."])
    bridge.index = 1  # cursor already at "Second."
    speaker = _FakeSpeaker()
    read_all(bridge, speaker)
    assert speaker.spoken == ["Second.", "Third."]


def test_read_all_stops_at_the_end_of_the_document():
    bridge = _FakeBridge(["Only paragraph."])
    speaker = _FakeSpeaker()
    count = read_all(bridge, speaker)
    assert count == 1
    assert bridge.move_paragraph(1) is False  # confirms we were really at the end


def test_read_all_stops_when_should_stop_becomes_true_between_paragraphs():
    bridge = _FakeBridge(["First.", "Second.", "Third."])
    speaker = _FakeSpeaker()
    # Stop after the first paragraph has been spoken - checked only
    # BETWEEN paragraphs, so "First." must still be spoken in full.
    stop_after = {"count": 1}

    def should_stop():
        return len(speaker.spoken) >= stop_after["count"]

    count = read_all(bridge, speaker, should_stop=should_stop)
    assert speaker.spoken == ["First."]
    assert count == 1


def test_read_all_stops_when_the_user_interrupts_mid_speech():
    bridge = _FakeBridge(["First.", "Second.", "Third.", "Fourth."])
    bridge.interrupt_after_speak_count = 2  # interrupt while speaking "Second."
    speaker = _FakeSpeaker(bridge_to_interrupt=bridge)
    count = read_all(bridge, speaker)
    # "First." and "Second." get spoken; the interruption happens during
    # "Second." itself, so it must stop there, never reaching "Third."/"Fourth.".
    assert speaker.spoken == ["First.", "Second."]
    assert count == 2


def test_read_all_word_granularity_speaks_each_word_as_its_own_chunk():
    bridge = _FakeBridge(["one two three"])
    speaker = _FakeSpeaker()
    read_all(bridge, speaker, granularity=ChunkGranularity.WORD)
    assert speaker.spoken == ["one", "two", "three"]


def test_read_all_default_granularity_is_sentence_one_chunk_per_simple_paragraph():
    bridge = _FakeBridge(["A single simple sentence."])
    speaker = _FakeSpeaker()
    read_all(bridge, speaker)
    assert speaker.spoken == ["A single simple sentence."]


def test_read_all_stops_mid_paragraph_at_word_granularity():
    bridge = _FakeBridge(["one two three four", "next paragraph"])
    speaker = _FakeSpeaker()
    # Stop after the 2nd word chunk is spoken - a real, finer-than-
    # paragraph interruption only possible now that chunking is real.
    stop_after = {"count": 2}

    def should_stop():
        return len(speaker.spoken) >= stop_after["count"]

    read_all(bridge, speaker, should_stop=should_stop, granularity=ChunkGranularity.WORD)
    assert speaker.spoken == ["one", "two"]


def test_read_all_applies_a_style_override_for_a_matching_paragraph():
    bridge = _FakeBridge(
        ["A heading.", "Normal body text."],
        styles=["Heading 1", "Standard"],
    )
    speaker = _FakeSpeaker()

    def style_resolver(style_name):
        if style_name == "Heading 1":
            return StyleOverride(voice_id="heading-voice", rate=5)
        return None

    read_all(bridge, speaker, style_resolver=style_resolver, default_voice_id="default-voice", default_rate=0)
    # Heading paragraph uses the override; the Standard paragraph falls
    # back to the caller's own known defaults, not silently keeping the
    # heading's voice/rate.
    assert speaker.voice_calls == ["heading-voice", "default-voice"]
    assert speaker.rate_calls == [5, 0]


def test_read_all_does_not_reapply_an_unchanged_style_override_per_paragraph():
    bridge = _FakeBridge(
        ["First heading para.", "Second heading para."],
        styles=["Heading 1", "Heading 1"],
    )
    speaker = _FakeSpeaker()

    def style_resolver(style_name):
        return StyleOverride(voice_id="heading-voice", rate=5) if style_name == "Heading 1" else None

    read_all(bridge, speaker, style_resolver=style_resolver, default_voice_id="default-voice", default_rate=0)
    # Same override for both paragraphs - applied exactly once, not per paragraph.
    assert speaker.voice_calls == ["heading-voice"]
    assert speaker.rate_calls == [5]


def test_read_all_style_override_rate_zero_means_no_override_matching_c_sharp_sentinel():
    bridge = _FakeBridge(["Heading text."], styles=["Heading 1"])
    speaker = _FakeSpeaker()

    def style_resolver(style_name):
        return StyleOverride(voice_id="heading-voice", rate=None)

    read_all(bridge, speaker, style_resolver=style_resolver, default_voice_id="default-voice", default_rate=7)
    assert speaker.voice_calls == ["heading-voice"]
    assert speaker.rate_calls == [7]  # falls back to the default rate, not 0


def test_read_all_without_a_style_resolver_never_touches_voice_or_rate():
    bridge = _FakeBridge(["Some text."], styles=["Heading 1"])
    speaker = _FakeSpeaker()
    read_all(bridge, speaker, default_voice_id="default-voice", default_rate=0)
    assert speaker.voice_calls == []
    assert speaker.rate_calls == []


def test_read_all_uses_speak_interruptible_instead_of_speak_blocking_when_available():
    bridge = _FakeBridge(["First.", "Second."])
    speaker = _FakeInterruptibleSpeaker()
    read_all(bridge, speaker)
    assert speaker.interruptible_calls == ["First.", "Second."]
    assert speaker.spoken == ["First.", "Second."]


def test_read_all_speaks_the_text_transform_output_not_the_original_text():
    bridge = _FakeBridge(["I love SQLite databases."])
    speaker = _FakeSpeaker()
    read_all(bridge, speaker, text_transform=lambda t: t.replace("SQLite", "ess cue lite"))
    assert speaker.spoken == ["I love ess cue lite databases."]


def test_read_all_without_a_text_transform_speaks_the_original_text_unchanged():
    bridge = _FakeBridge(["I love SQLite databases."])
    speaker = _FakeSpeaker()
    read_all(bridge, speaker)
    assert speaker.spoken == ["I love SQLite databases."]


def test_read_all_interruption_detection_compares_the_real_untransformed_document_text():
    """The pronunciation substitution must never be mistaken for the
    user moving the cursor - the before/after comparison that detects a
    real interruption has to use the actual document text, not whatever
    text_transform produced for speaking."""
    bridge = _FakeBridge(["SQLite is great.", "Second paragraph."])
    speaker = _FakeSpeaker()
    count = read_all(bridge, speaker, text_transform=lambda t: t.replace("SQLite", "ess cue lite"))
    assert speaker.spoken == ["ess cue lite is great.", "Second paragraph."]
    assert count == 2


def test_read_all_stops_mid_chunk_when_speak_interruptible_reports_interrupted():
    """The real bug this fixes: a single-chunk paragraph (one sentence,
    the default granularity) previously could not be interrupted until
    speak_blocking's one opaque call returned - Stop Reading had to wait
    out the WHOLE paragraph. speak_interruptible can now report
    "interrupted" from partway through a single chunk, and read_all must
    stop immediately, never speaking the next paragraph."""
    bridge = _FakeBridge(["First paragraph.", "Second paragraph."])
    speaker = _FakeInterruptibleSpeaker(stop_after_n_polls=1)
    count = read_all(bridge, speaker)
    assert speaker.stop_calls == 1
    assert speaker.spoken == []  # interrupted before the first chunk was reported as spoken
    assert count == 1  # the paragraph is still counted as "attempted", matching the pre-existing count semantics
    assert speaker.interruptible_calls == ["First paragraph."]  # never reached the second paragraph
