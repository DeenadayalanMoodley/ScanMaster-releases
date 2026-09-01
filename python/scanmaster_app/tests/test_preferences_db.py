import sqlite3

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
    db.upsert_pronunciation("global", "SQLite", "ess cue lite")
    entries = db.get_pronunciation_entries("global")
    assert len(entries) == 1
    assert entries[0].word == "SQLite"
    assert entries[0].replacement == "ess cue lite"
    assert entries[0].scope == "global"
    # Real default: every match-type flag starts False.
    assert entries[0].whole_word is False
    assert entries[0].is_regex is False
    assert entries[0].match_begin is False
    assert entries[0].match_middle is False
    assert entries[0].match_end is False


def test_pronunciation_entries_are_scoped_independently():
    db = PreferencesDb.open_in_memory()
    db.upsert_pronunciation("global", "Word", "global-pron")
    db.upsert_pronunciation("language:en-GB", "Word", "gb-pron")
    assert db.get_pronunciation_entries("global")[0].replacement == "global-pron"
    assert db.get_pronunciation_entries("language:en-GB")[0].replacement == "gb-pron"
    assert db.get_pronunciation_entries("language:fr-FR") == []


def test_upsert_pronunciation_by_scope_and_word_overwrites_not_duplicates():
    db = PreferencesDb.open_in_memory()
    db.upsert_pronunciation("global", "Word", "first")
    db.upsert_pronunciation("global", "Word", "second")
    entries = db.get_pronunciation_entries("global")
    assert len(entries) == 1
    assert entries[0].replacement == "second"


def test_upsert_pronunciation_persists_match_type_flags():
    db = PreferencesDb.open_in_memory()
    db.upsert_pronunciation(
        "global", "re", "reading", whole_word=True, is_regex=False, match_begin=True, match_middle=False, match_end=False
    )
    entry = db.get_pronunciation_entries("global")[0]
    assert entry.whole_word is True
    assert entry.match_begin is True
    assert entry.match_middle is False
    assert entry.match_end is False
    assert entry.is_regex is False


def test_upsert_pronunciation_overwrite_replaces_match_type_flags_too():
    db = PreferencesDb.open_in_memory()
    db.upsert_pronunciation("global", "Word", "first", whole_word=True)
    db.upsert_pronunciation("global", "Word", "second", whole_word=False, is_regex=True)
    entry = db.get_pronunciation_entries("global")[0]
    assert entry.replacement == "second"
    assert entry.whole_word is False
    assert entry.is_regex is True


def test_delete_pronunciation_removes_it():
    db = PreferencesDb.open_in_memory()
    db.upsert_pronunciation("global", "Word", "pron")
    entry_id = db.get_pronunciation_entries("global")[0].id
    db.delete_pronunciation(entry_id)
    assert db.get_pronunciation_entries("global") == []


def test_pronunciation_dict_migration_adds_match_type_columns_to_an_existing_table():
    """Real regression guard for the idempotent ALTER TABLE migration:
    an existing pronunciation_dict table (pre-dating whole_word/is_regex/
    match_begin/match_middle/match_end) must gain the new columns
    without losing existing rows or raising, and a second schema init
    over the same connection must not error either (duplicate-column
    errors are the whole point of the try/except there)."""
    conn = sqlite3.connect(":memory:")
    conn.execute(
        "CREATE TABLE pronunciation_dict (id INTEGER PRIMARY KEY AUTOINCREMENT, scope TEXT NOT NULL, "
        "word TEXT NOT NULL, replace TEXT, UNIQUE(scope, word))"
    )
    conn.execute("INSERT INTO pronunciation_dict (scope, word, replace) VALUES ('global', 'Old', 'entry')")
    conn.commit()

    db = PreferencesDb(conn)  # runs _init_schema, including the migration, over the pre-existing table
    entries = db.get_pronunciation_entries("global")
    assert len(entries) == 1
    assert entries[0].word == "Old"
    assert entries[0].replacement == "entry"
    assert entries[0].whole_word is False  # migrated column defaults to 0/False

    db2 = PreferencesDb(conn)  # a second init over the SAME connection must not raise
    assert db2.get_pronunciation_entries("global")[0].word == "Old"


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


def test_effect_presets_are_seeded_on_first_run():
    db = PreferencesDb.open_in_memory()
    reverb_presets = {p.name for p in db.get_effect_presets("Reverb")}
    assert reverb_presets == {"Small Room", "Large Room", "Hall", "Church", "Stadium"}
    eq_presets = {p.name for p in db.get_effect_presets("Equalizer")}
    assert eq_presets == {"Flat", "Bass Boost", "Treble Boost", "Telephone", "Warm"}


def test_effect_presets_round_trip_and_overwrite():
    db = PreferencesDb.open_in_memory()
    db.upsert_effect_preset("Echo", "My Echo", '{"DelayMs":123,"Feedback":0.5,"Mix":0.5}')
    preset = db.get_effect_preset("Echo", "My Echo")
    assert preset.params_json == '{"DelayMs":123,"Feedback":0.5,"Mix":0.5}'

    db.upsert_effect_preset("Echo", "My Echo", '{"DelayMs":999,"Feedback":0.1,"Mix":0.1}')
    preset = db.get_effect_preset("Echo", "My Echo")
    assert preset.params_json == '{"DelayMs":999,"Feedback":0.1,"Mix":0.1}'
    assert len([p for p in db.get_effect_presets("Echo") if p.name == "My Echo"]) == 1


def test_effect_presets_are_scoped_per_effect_type():
    db = PreferencesDb.open_in_memory()
    db.upsert_effect_preset("Echo", "Custom", '{"DelayMs":1,"Feedback":0,"Mix":0}')
    db.upsert_effect_preset("Chorus", "Custom", '{"Mix":1,"DepthMs":1,"RateHz":1,"Feedback":0}')
    assert db.get_effect_preset("Echo", "Custom").params_json != db.get_effect_preset("Chorus", "Custom").params_json
    assert db.get_effect_preset("Reverb", "Custom") is None


def test_delete_effect_preset_removes_only_that_one():
    db = PreferencesDb.open_in_memory()
    db.upsert_effect_preset("Echo", "Temp", '{"DelayMs":1,"Feedback":0,"Mix":0}')
    db.delete_effect_preset("Echo", "Temp")
    assert db.get_effect_preset("Echo", "Temp") is None
    # Seeded built-ins for the same effect type must survive.
    assert len(db.get_effect_presets("Echo")) == 3


def test_seeding_is_idempotent_when_some_presets_of_a_type_already_exist():
    db = PreferencesDb.open_in_memory()
    db.delete_effect_preset("Gargle", "Robot")
    db._seed_built_in_effect_presets()  # simulates a fresh PreferencesDb() over the same connection
    # "Underwater" survived the delete, so count > 0 - the real C# original's
    # own per-effect-type count check skips reseeding entirely here, so the
    # deliberately-deleted "Robot" preset must NOT come back.
    assert {p.name for p in db.get_effect_presets("Gargle")} == {"Underwater"}


def test_deleting_every_preset_of_a_type_causes_reseeding_on_next_schema_init():
    """Real, faithfully-ported quirk from PreferencesDb.cs's own
    SeedBuiltInEffectPresets: its "seeded already?" check is just
    `COUNT(*) > 0` per effect type, so a user who deletes EVERY preset of
    one type (count back to 0) does get it reseeded on the next
    PreferencesDb construction - despite that method's own doc comment
    claiming otherwise. Documented here as the real, observed behavior
    to port faithfully, not silently "fixed" into what the comment
    describes."""
    db = PreferencesDb.open_in_memory()
    for p in db.get_effect_presets("Gargle"):
        db.delete_effect_preset("Gargle", p.name)
    assert db.get_effect_presets("Gargle") == []
    db._seed_built_in_effect_presets()
    assert {p.name for p in db.get_effect_presets("Gargle")} == {"Robot", "Underwater"}
