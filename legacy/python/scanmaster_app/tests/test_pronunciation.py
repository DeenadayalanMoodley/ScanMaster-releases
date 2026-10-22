from scanmaster_app.preferences_db import PronunciationEntry
from scanmaster_app.pronunciation import apply_pronunciation, build_pattern, collect_applicable_entries


def _entry(word, replacement, **flags):
    return PronunciationEntry(id=0, scope="global", word=word, replacement=replacement, **flags)


def test_plain_word_matches_anywhere_including_mid_word_when_no_flags_set():
    entry = _entry("cat", "kitty")
    assert apply_pronunciation("concatenate", [entry]) == "conkittyenate"


def test_whole_word_only_matches_the_exact_standalone_word():
    entry = _entry("cat", "kitty", whole_word=True)
    assert apply_pronunciation("concatenate the cat", [entry]) == "concatenate the kitty"


def test_match_begin_matches_only_at_the_start_of_a_word():
    entry = _entry("cat", "X", match_begin=True)
    assert apply_pronunciation("cats concatenate scatter", [entry]) == "Xs concatenate scatter"


def test_match_end_matches_only_at_the_end_of_a_word():
    entry = _entry("cat", "X", match_end=True)
    assert apply_pronunciation("bobcat cats concatenate", [entry]) == "bobX cats concatenate"


def test_match_middle_matches_only_strictly_inside_a_word():
    entry = _entry("cat", "X", match_middle=True)
    assert apply_pronunciation("cat concatenate bobcat", [entry]) == "cat conXenate bobcat"


def test_regex_entry_uses_word_as_a_raw_pattern_and_replacement_is_literal_not_a_backreference_template():
    entry = _entry(r"\d+", r"\1 number", is_regex=True)
    # \1 in the replacement must be sent LITERALLY, never interpreted as
    # a backreference - there's no capture group in the pattern at all,
    # so re.sub would raise on an unescaped \1 template if this were wrong.
    assert apply_pronunciation("I have 42 apples", [entry]) == r"I have \1 number apples"


def test_invalid_regex_entry_is_skipped_not_raised():
    entry = _entry("(unclosed", "X", is_regex=True)
    assert apply_pronunciation("(unclosed text", [entry]) == "(unclosed text"


def test_multiple_entries_apply_in_order():
    entries = [_entry("cat", "kitty"), _entry("dog", "puppy")]
    assert apply_pronunciation("cat and dog", entries) == "kitty and puppy"


def test_apply_pronunciation_with_no_entries_returns_text_unchanged():
    assert apply_pronunciation("hello world", []) == "hello world"


def test_build_pattern_whole_word_and_match_begin_together_is_redundant_but_harmless():
    entry = _entry("cat", "X", whole_word=True, match_begin=True)
    assert apply_pronunciation("the cat sat", [entry]) == "the X sat"


def test_collect_applicable_entries_combines_global_engine_and_language_scopes():
    calls = []

    def get_entries_for_scope(scope):
        calls.append(scope)
        return [_entry(scope, scope)]  # one distinguishable fake entry per scope

    entries = collect_applicable_entries(get_entries_for_scope, engine="SAPI5", language="en-US")
    assert calls == ["global", "engine:SAPI5", "language:en-US"]
    assert [e.word for e in entries] == ["global", "engine:SAPI5", "language:en-US"]


def test_collect_applicable_entries_skips_engine_and_language_scopes_when_not_given():
    calls = []

    def get_entries_for_scope(scope):
        calls.append(scope)
        return []

    collect_applicable_entries(get_entries_for_scope, engine="", language="")
    assert calls == ["global"]
