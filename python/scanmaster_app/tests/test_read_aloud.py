from scanmaster_app.read_aloud import read_all
from scanmaster_app.speech_chunking import ChunkGranularity


class _FakeBridge:
    """Simulates a Writer document as a plain list of paragraph strings,
    with a cursor index - fast, no real LibreOffice needed to test the
    read_all control-flow logic itself."""

    def __init__(self, paragraphs):
        self.paragraphs = paragraphs
        self.index = 0
        # Set by the test to simulate a user moving the cursor mid-speech.
        self.interrupt_after_speak_count = None
        self._speak_count = 0

    def get_cursor(self):
        return {"paragraph_text": self.paragraphs[self.index]}

    def move_paragraph(self, delta):
        new_index = self.index + delta
        if 0 <= new_index < len(self.paragraphs):
            self.index = new_index
            return True
        return False


class _FakeSpeaker:
    def __init__(self, bridge_to_interrupt=None):
        self.spoken = []
        self._bridge = bridge_to_interrupt

    def speak_blocking(self, text):
        self.spoken.append(text)
        if self._bridge is not None and len(self.spoken) == self._bridge.interrupt_after_speak_count:
            # Simulate the user clicking elsewhere in Writer while this
            # paragraph was being "spoken".
            self._bridge.index = len(self._bridge.paragraphs) - 1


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
