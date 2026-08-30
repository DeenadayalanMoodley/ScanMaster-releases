import pytest

from scanmaster_app import sapi5


def test_list_voices_returns_real_installed_voices():
    voices = sapi5.list_voices()
    assert len(voices) > 0, "this machine should have real SAPI5 voices installed"
    for v in voices[:5]:
        assert v.id
        assert v.name


def test_set_voice_by_id_only_accepts_the_real_token_id_not_the_display_name():
    """Real regression guard, ported from the Rust/C# history: the voice
    tree used to persist/look up a voice's DISPLAY NAME and pass that
    straight to set_voice_by_id, which only ever matches a real SAPI
    token ID - guaranteed to fail for every voice, every time."""
    voices = sapi5.list_voices()
    assert voices, "no SAPI5 voices available in this environment"
    v = voices[0]
    assert v.id != v.name, "a real voice's token ID and display name should never be identical"

    voice = sapi5.Sapi5Voice()
    voice.set_voice_by_id(v.id)  # must succeed
    with pytest.raises(ValueError):
        voice.set_voice_by_id(v.name)  # must fail - this was the actual bug


def test_speak_async_then_wait_until_done_reaches_a_real_finished_state():
    voice = sapi5.Sapi5Voice()
    voice.set_rate(0)
    voice.set_volume(100)
    voice.speak_async("test")
    voice.wait_until_done(5000)
    status = voice.get_status()
    assert not status.is_speaking


def test_stop_does_not_raise():
    voice = sapi5.Sapi5Voice()
    voice.speak_async("this is a longer utterance to make sure something is actually queued")
    voice.stop()  # must not raise


def test_set_rate_and_volume_clamp_to_the_documented_ranges():
    voice = sapi5.Sapi5Voice()
    voice.set_rate(999)
    assert voice._voice.Rate == 10
    voice.set_rate(-999)
    assert voice._voice.Rate == -10
    voice.set_volume(999)
    assert voice._voice.Volume == 100
    voice.set_volume(-999)
    assert voice._voice.Volume == 0
