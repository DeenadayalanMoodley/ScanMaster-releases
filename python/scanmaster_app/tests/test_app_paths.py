from scanmaster_app.app_paths import AppPaths
from scanmaster_core.app_paths import PORTABLE_MARKER_NAME


def test_resolve_honors_a_real_scanmaster_home_env_var_override(tmp_path, monkeypatch):
    """Real requirement this exists for: running from a raw dev venv
    (`python/.venv/Scripts/python.exe`) puts the interpreter two
    directories below the real home (`python/`), one level deeper than
    the single-directory-below-home shape `find_home` expects from a
    real frozen build - `find_home`'s own executable-based detection
    can't find `tools/` in that layout. SCANMASTER_HOME sidesteps that
    entirely."""
    (tmp_path / "tools").mkdir()
    (tmp_path / PORTABLE_MARKER_NAME).write_text("")

    monkeypatch.setenv("SCANMASTER_HOME", str(tmp_path))
    paths = AppPaths.resolve()

    assert paths.home_directory == tmp_path
    assert paths.is_portable
    assert paths.user_data_directory == tmp_path


def test_resolve_from_finds_the_real_install_root_and_detects_portable_mode(tmp_path):
    app_base = tmp_path / "app"
    app_base.mkdir()
    (tmp_path / "tools").mkdir()
    (tmp_path / PORTABLE_MARKER_NAME).write_text("")

    paths = AppPaths.resolve_from(app_base)
    assert paths.home_directory == tmp_path
    assert paths.is_portable
    assert paths.user_data_directory == tmp_path


def test_migrate_legacy_preferences_db_noop_in_portable_mode_since_paths_are_identical(tmp_path):
    app_base = tmp_path / "app"
    app_base.mkdir()
    (tmp_path / "tools").mkdir()
    (tmp_path / PORTABLE_MARKER_NAME).write_text("")
    (tmp_path / "scan_master.db").write_text("legacy sqlite bytes")

    paths = AppPaths.resolve_from(app_base)
    assert paths.is_portable  # portable: user_data == home, so legacy == target
    paths.migrate_legacy_preferences_db()
    # No copy should have happened; the original file is untouched.
    assert (tmp_path / "scan_master.db").read_text() == "legacy sqlite bytes"


def test_migrate_legacy_preferences_db_real_copy_when_user_data_diverges_from_home(tmp_path):
    home = tmp_path / "home"
    home.mkdir()
    (home / "scan_master.db").write_text("legacy bytes to migrate")
    user_data = tmp_path / "userdata"
    user_data.mkdir()

    paths = AppPaths(home_directory=home, is_portable=False, user_data_directory=user_data)
    paths.migrate_legacy_preferences_db()

    migrated = user_data / "scan_master.db"
    assert migrated.is_file()
    assert migrated.read_text() == "legacy bytes to migrate"


def test_writable_tessdata_directory_real_hardlinks_or_copies_bundled_traineddata(tmp_path):
    home = tmp_path / "home"
    bundled = home / "tools" / "tesseract" / "tessdata"
    bundled.mkdir(parents=True)
    (bundled / "eng.traineddata").write_bytes(b"fake trained model bytes")
    (bundled / "configs").mkdir()
    (bundled / "configs" / "pdf").write_text("pdf config")

    user_data = tmp_path / "userdata"
    paths = AppPaths(home_directory=home, is_portable=False, user_data_directory=user_data)

    writable = paths.writable_tessdata_directory()
    assert (writable / "eng.traineddata").is_file()
    assert (writable / "eng.traineddata").read_bytes() == b"fake trained model bytes"
    assert (writable / "configs" / "pdf").is_file()
