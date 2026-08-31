import pytest

from scanmaster_app.preferences_db import (
    ElementSpeechStyle,
    PreferencesDb,
    PronunciationEntry,
    SpeechProfile,
    _ENCRYPTED_PREFIX,
)


def test_settings_round_trip_through_real_dpapi_encryption():
    db = PreferencesDb.open_in_memory()
    db.set_setting("greeting", "hello world")
    assert db.get_setting("greeting") == "hello world"
    # Confirm the stored value on disk/in-DB is genuinely encrypted, not
    # plaintext - a real DPAPI round-trip, not a stub.
    raw = db._conn.execute("SELECT value FROM settings WHERE key = 'greeting'").fetchone()[0]
    assert raw.startswith(_ENCRYPTED_PREFIX)
    assert "hello world" not in raw


def test_legacy_plaintext_settings_are_migrated_on_read():
    db = PreferencesDb.open_in_memory()
    db._conn.execute("INSERT INTO settings (key, value) VALUES ('legacy', 'plain value')")
    db._conn.commit()
    assert db.get_setting("legacy") == "plain value"
    raw = db._conn.execute("SELECT value FROM settings WHERE key = 'legacy'").fetchone()[0]
    assert raw.startswith(_ENCRYPTED_PREFIX), "expected legacy row to be migrated to encrypted form"


def test_get_setting_int_and_bool_parse_correctly():
    db = PreferencesDb.open_in_memory()
    db.set_setting_int("count", 42)
    assert db.get_setting_int("count", -1) == 42
    assert db.get_setting_int("missing", -1) == -1

    db.set_setting_bool("flag", True)
    assert db.get_setting_bool("flag", False) is True
    assert db.get_setting_bool("missing_flag", False) is False


def test_open_creates_the_db_file_and_parent_directories(tmp_path):
    db_path = tmp_path / "nested" / "scan_master.db"
    db = PreferencesDb.open(db_path)
    db.set_setting("k", "v")
    assert db_path.is_file()
    assert db.get_setting("k") == "v"


def test_close_releases_the_underlying_connection():
    db = PreferencesDb.open_in_memory()
    db.set_setting("k", "v")
    db.close()
    with pytest.raises(Exception):  # noqa: BLE001 - sqlite3's own ProgrammingError on a closed connection
        db.get_setting("k")


def test_speech_profiles_round_trip():
    db = PreferencesDb.open_in_memory()
    assert db.get_speech_profiles() == []
    assert db.get_active_speech_profile() is None

    db.upsert_speech_profile(
        SpeechProfile(id=0, name="Default", engine="sapi5", voice="tok1", rate=2, volume=90, is_active=True)
    )
    profiles = db.get_speech_profiles()
    assert len(profiles) == 1
    assert profiles[0].name == "Default"
    assert profiles[0].id != 0  # real autoincrement id assigned
    assert db.get_active_speech_profile().name == "Default"


def test_upsert_speech_profile_by_name_overwrites_not_duplicates():
    db = PreferencesDb.open_in_memory()
    db.upsert_speech_profile(SpeechProfile(id=0, name="Work", engine="sapi5", voice="a", rate=0, volume=100, is_active=True))
    db.upsert_speech_profile(SpeechProfile(id=0, name="Work", engine="sapi5", voice="b", rate=5, volume=80, is_active=True))
    profiles = db.get_speech_profiles()
    assert len(profiles) == 1
    assert profiles[0].voice == "b"
    assert profiles[0].rate == 5


def test_only_one_speech_profile_can_be_active_at_a_time():
    db = PreferencesDb.open_in_memory()
    db.upsert_speech_profile(SpeechProfile(id=0, name="A", engine="sapi5", voice="a", rate=0, volume=100, is_active=True))
    db.upsert_speech_profile(SpeechProfile(id=0, name="B", engine="sapi5", voice="b", rate=0, volume=100, is_active=True))
    profiles = {p.name: p for p in db.get_speech_profiles()}
    assert profiles["A"].is_active is False
    assert profiles["B"].is_active is True
    assert db.get_active_speech_profile().name == "B"


def test_delete_speech_profile_removes_it():
    db = PreferencesDb.open_in_memory()
    db.upsert_speech_profile(SpeechProfile(id=0, name="Temp", engine="sapi5", voice="a", rate=0, volume=100, is_active=True))
    profile_id = db.get_speech_profiles()[0].id
    db.delete_speech_profile(profile_id)
    assert db.get_speech_profiles() == []


def test_speech_profile_output_device_and_pan_persist():
    db = PreferencesDb.open_in_memory()
    db.upsert_speech_profile(
        SpeechProfile(
            id=0, name="Custom", engine="sapi5", voice="a", rate=0, volume=100, is_active=True,
            output_device_id="Speakers", pan=0.5,
        )
    )
    saved = db.get_speech_profiles()[0]
    assert saved.output_device_id == "Speakers"
    assert saved.pan == 0.5


def test_pronunciation_entries_round_trip():
    db = PreferencesDb.open_in_memory()
    assert db.get_pronunciation_entries("global") == []
    db.upsert_pronunciation("global", "SQLite", "ES-Q-L-lite")
    entries = db.get_pronunciation_entries("global")
    assert len(entries) == 1
    assert entries[0].word == "SQLite"
    assert entries[0].phoneme == "ES-Q-L-lite"
    assert entries[0].scope == "global"


def test_pronunciation_entries_are_scoped_independently():
    db = PreferencesDb.open_in_memory()
    db.upsert_pronunciation("global", "Word", "global-pron")
    db.upsert_pronunciation("language:en-GB", "Word", "gb-pron")
    assert db.get_pronunciation_entries("global")[0].phoneme == "global-pron"
    assert db.get_pronunciation_entries("language:en-GB")[0].phoneme == "gb-pron"
    assert db.get_pronunciation_entries("language:fr-FR") == []


def test_upsert_pronunciation_by_scope_and_word_overwrites_not_duplicates():
    db = PreferencesDb.open_in_memory()
    db.upsert_pronunciation("global", "Word", "first")
    db.upsert_pronunciation("global", "Word", "second")
    entries = db.get_pronunciation_entries("global")
    assert len(entries) == 1
    assert entries[0].phoneme == "second"


def test_delete_pronunciation_removes_it():
    db = PreferencesDb.open_in_memory()
    db.upsert_pronunciation("global", "Word", "pron")
    entry_id = db.get_pronunciation_entries("global")[0].id
    db.delete_pronunciation(entry_id)
    assert db.get_pronunciation_entries("global") == []


def _make_profile(db, name="Default"):
    db.upsert_speech_profile(SpeechProfile(id=0, name=name, engine="sapi5", voice="", rate=0, volume=100, is_active=True))
    return next(p.id for p in db.get_speech_profiles() if p.name == name)


def test_element_speech_styles_round_trip():
    db = PreferencesDb.open_in_memory()
    profile_id = _make_profile(db)
    assert db.get_element_speech_styles(profile_id) == []
    assert db.get_element_speech_style(profile_id, "Heading 1") is None

    db.upsert_element_speech_style(profile_id, "Heading 1", voice_id="tok1", rate=3, volume=90, pitch=10, pan=0.2)
    styles = db.get_element_speech_styles(profile_id)
    assert len(styles) == 1
    assert styles[0].element == "Heading 1"
    assert styles[0].voice_id == "tok1"
    assert styles[0].rate == 3
    assert styles[0].pitch == 10
    assert styles[0].pan == 0.2

    fetched = db.get_element_speech_style(profile_id, "Heading 1")
    assert fetched.voice_id == "tok1"


def test_upsert_element_speech_style_by_profile_and_element_overwrites():
    db = PreferencesDb.open_in_memory()
    profile_id = _make_profile(db)
    db.upsert_element_speech_style(profile_id, "Standard", voice_id="a", rate=0, volume=100, pitch=0)
    db.upsert_element_speech_style(profile_id, "Standard", voice_id="b", rate=5, volume=80, pitch=0)
    styles = db.get_element_speech_styles(profile_id)
    assert len(styles) == 1
    assert styles[0].voice_id == "b"
    assert styles[0].rate == 5


def test_element_speech_styles_are_scoped_per_profile():
    db = PreferencesDb.open_in_memory()
    p1 = _make_profile(db, "One")
    p2 = _make_profile(db, "Two")
    db.upsert_element_speech_style(p1, "Heading 1", voice_id="a", rate=0, volume=100, pitch=0)
    db.upsert_element_speech_style(p2, "Heading 1", voice_id="b", rate=0, volume=100, pitch=0)
    assert db.get_element_speech_style(p1, "Heading 1").voice_id == "a"
    assert db.get_element_speech_style(p2, "Heading 1").voice_id == "b"


def test_delete_element_speech_style_removes_it():
    db = PreferencesDb.open_in_memory()
    profile_id = _make_profile(db)
    db.upsert_element_speech_style(profile_id, "Caption", voice_id="a", rate=0, volume=100, pitch=0)
    db.delete_element_speech_style(profile_id, "Caption")
    assert db.get_element_speech_styles(profile_id) == []


def test_deleting_a_speech_profile_cascades_to_its_element_styles():
    db = PreferencesDb.open_in_memory()
    profile_id = _make_profile(db)
    db.upsert_element_speech_style(profile_id, "Heading 1", voice_id="a", rate=0, volume=100, pitch=0)
    db.delete_speech_profile(profile_id)
    assert db.get_element_speech_styles(profile_id) == []
