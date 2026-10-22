from pathlib import Path

from scanmaster_core.app_paths import (
    PORTABLE_MARKER_NAME,
    bundled_extension_path,
    cache_directory,
    dictionary_directory,
    find_home,
    find_tool,
    help_directory,
    is_portable,
    legacy_preferences_db_path,
    libreoffice_directory,
    log_file_path,
    paddle_model_cache_directory,
    paddleocr_directory,
    preferences_db_path,
    resolve_user_data,
    soffice_exe_path,
    tessdata_directory,
    writable_tessdata_directory,
)


def test_find_home_returns_parent_when_sibling_tools_folder_exists(tmp_path):
    app_base = tmp_path / "app"
    app_base.mkdir()
    (tmp_path / "tools").mkdir()
    assert find_home(app_base) == tmp_path


def test_find_home_returns_parent_when_portable_marker_present(tmp_path):
    app_base = tmp_path / "app"
    app_base.mkdir()
    (tmp_path / PORTABLE_MARKER_NAME).write_text("")
    assert find_home(app_base) == tmp_path


def test_find_home_falls_back_to_app_base_when_running_in_place(tmp_path):
    app_base = tmp_path / "app"
    app_base.mkdir()
    # No tools/, help/, ScanMaster.bat, or portable.marker sibling.
    assert find_home(app_base) == app_base


def test_is_portable_reflects_the_real_marker_file(tmp_path):
    assert not is_portable(tmp_path)
    (tmp_path / PORTABLE_MARKER_NAME).write_text("")
    assert is_portable(tmp_path)


def test_resolve_user_data_uses_home_when_portable_regardless_of_local_app_data():
    home = Path("C:/ScanMaster")
    lad = Path("C:/Users/test/AppData/Local/ScanMaster")
    assert resolve_user_data(home, True, lad) == home


def test_resolve_user_data_uses_local_app_data_when_installed_and_available():
    home = Path("C:/Program Files/ScanMaster")
    lad = Path("C:/Users/test/AppData/Local/ScanMaster")
    assert resolve_user_data(home, False, lad) == lad


def test_resolve_user_data_falls_back_to_home_when_installed_and_local_app_data_unavailable():
    home = Path("C:/Program Files/ScanMaster")
    assert resolve_user_data(home, False, None) == home


def test_derived_paths_join_correctly():
    home = Path("C:/ScanMaster")
    user_data = Path("C:/Users/test/AppData/Local/ScanMaster")
    assert preferences_db_path(user_data) == user_data / "scan_master.db"
    assert cache_directory(user_data) == user_data / "cache"
    assert log_file_path(user_data) == user_data / "scanmaster.log"
    assert help_directory(home) == home / "help"
    assert tessdata_directory(home) == home / "tools" / "tesseract" / "tessdata"
    assert dictionary_directory(home, "en-US") == home / "tools" / "dictionaries" / "en-US"
    assert paddleocr_directory(home) == home / "tools" / "paddleocr"
    assert paddle_model_cache_directory(home) == home / "tools" / "paddleocr" / "models"
    assert legacy_preferences_db_path(home) == home / "scan_master.db"
    assert libreoffice_directory(home) == home / "tools" / "libreoffice"
    assert soffice_exe_path(home) == home / "tools" / "libreoffice" / "program" / "soffice.exe"
    assert bundled_extension_path(home) == home / "tools" / "scanmaster_bridge.oxt"


def test_writable_tessdata_directory_matches_bundled_when_portable_and_diverges_when_installed():
    home = Path("C:/ScanMaster")
    user_data = Path("C:/Users/test/AppData/Local/ScanMaster")
    assert writable_tessdata_directory(home, user_data, True) == tessdata_directory(home)
    assert writable_tessdata_directory(home, user_data, False) == user_data / "tessdata"


def test_find_tool_prefers_the_dedicated_subfolder_over_the_flat_layout(tmp_path):
    sub = tmp_path / "tools" / "pandoc"
    sub.mkdir(parents=True)
    (sub / "pandoc.exe").write_text("")
    (tmp_path / "tools" / "pandoc.exe").write_text("")

    assert find_tool(tmp_path, "pandoc") == sub / "pandoc.exe"


def test_find_tool_falls_back_to_flat_layout_when_no_subfolder_exists(tmp_path):
    (tmp_path / "tools").mkdir()
    (tmp_path / "tools" / "pandoc.exe").write_text("")

    assert find_tool(tmp_path, "pandoc") == tmp_path / "tools" / "pandoc.exe"


def test_find_tool_returns_none_when_nothing_is_found(tmp_path):
    assert find_tool(tmp_path, "pandoc") is None
