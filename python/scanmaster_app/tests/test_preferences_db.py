import pytest

from scanmaster_app.preferences_db import PreferencesDb, _ENCRYPTED_PREFIX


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
