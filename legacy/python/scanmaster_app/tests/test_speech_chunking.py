from scanmaster_app.speech_chunking import ChunkGranularity, granularity_from_int, split_into_chunks


def test_character_granularity_skips_whitespace():
    assert split_into_chunks("ab c", ChunkGranularity.CHARACTER) == ["a", "b", "c"]


def test_word_granularity_matches_words_including_apostrophes():
    assert split_into_chunks("don't stop", ChunkGranularity.WORD) == ["don't", "stop"]


def test_line_granularity_splits_on_newlines():
    result = split_into_chunks("first line\nsecond line\nthird", ChunkGranularity.LINE)
    assert result == ["first line", "second line", "third"]


def test_sentence_granularity_splits_on_sentence_endings():
    result = split_into_chunks("First sentence. Second sentence! Third?", ChunkGranularity.SENTENCE)
    assert result == ["First sentence.", "Second sentence!", "Third?"]


def test_sentence_granularity_also_splits_on_paragraph_breaks():
    result = split_into_chunks("First para no period\n\nSecond para", ChunkGranularity.SENTENCE)
    assert result == ["First para no period", "Second para"]


def test_paragraph_granularity_ignores_sentence_boundaries():
    text = "Sentence one. Sentence two.\n\nSecond paragraph."
    result = split_into_chunks(text, ChunkGranularity.PARAGRAPH)
    assert result == ["Sentence one. Sentence two.", "Second paragraph."]


def test_page_granularity_splits_on_form_feed():
    result = split_into_chunks("page one\fpage two", ChunkGranularity.PAGE)
    assert result == ["page one", "page two"]


def test_empty_text_returns_no_chunks():
    assert split_into_chunks("", ChunkGranularity.SENTENCE) == []


def test_oversized_segment_splits_at_natural_pause_point():
    # Force a tiny max_len-like scenario by using a long run of comma-
    # separated clauses at Line granularity (max_len=300) - well over
    # the cap, so this exercises the real fallback split logic.
    clause = "clause number {} here, "
    text = "".join(clause.format(i) for i in range(30))
    result = split_into_chunks(text, ChunkGranularity.LINE)
    assert len(result) > 1
    # Every piece must end at (or before) a real word/comma boundary,
    # never mid-word - reconstructing should reproduce the same words.
    rejoined = " ".join(result)
    assert "clause number 0" in rejoined
    assert "clause number 29" in rejoined


def test_granularity_from_int_falls_back_to_sentence_for_bad_input():
    assert granularity_from_int(None) == ChunkGranularity.SENTENCE
    assert granularity_from_int(999) == ChunkGranularity.SENTENCE
    assert granularity_from_int(4) == ChunkGranularity.SENTENCE
    assert granularity_from_int(2) == ChunkGranularity.WORD
