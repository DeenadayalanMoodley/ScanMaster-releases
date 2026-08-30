import time
from pathlib import Path

import pytest
import wx

from scanmaster_app.main_window import ID_READ_ALL, ID_STOP_READING, MainFrame

_REPO_ROOT = Path(__file__).resolve().parents[3]
_SOFFICE_ENV = "SCANMASTER_TEST_SOFFICE_EXE"
_OXT_ENV = "SCANMASTER_TEST_EXTENSION_OXT"


@pytest.fixture
def wx_app():
    app = wx.App()
    yield app
    app.Destroy()


def test_main_frame_constructs_with_a_real_menu_bar_and_stock_ids(wx_app):
    """Real wx object construction - not mocked. Uses deliberately
    nonexistent LibreOffice paths so the background bridge-launch thread
    fails fast and harmlessly (its exception handling is exercised for
    real here, just against a guaranteed-missing exe)."""
    frame = MainFrame(Path("does-not-exist.exe"), Path("does-not-exist.oxt"), Path("unused"))
    try:
        menu_bar = frame.GetMenuBar()
        assert menu_bar is not None
        assert menu_bar.FindItem(wx.ID_OPEN) is not None
        assert menu_bar.FindItem(wx.ID_EXIT) is not None
        assert menu_bar.FindItem(wx.ID_ABOUT) is not None
        assert menu_bar.FindItem(ID_READ_ALL) is not None
        assert menu_bar.FindItem(ID_STOP_READING) is not None
    finally:
        frame.Destroy()


def test_require_bridge_ready_reports_the_real_launch_failure(wx_app):
    frame = MainFrame(Path("does-not-exist.exe"), Path("does-not-exist.oxt"), Path("unused"))
    try:
        # Give the background launch thread a moment to actually fail.
        deadline = time.monotonic() + 5.0
        while frame._bridge_error is None and time.monotonic() < deadline:
            wx.Yield()
            time.sleep(0.05)
        assert frame._bridge_error is not None
        assert not frame._bridge_ready.is_set()
    finally:
        frame.Destroy()


def test_open_document_delegates_to_document_open_module(wx_app, monkeypatch, tmp_path):
    frame = MainFrame(Path("does-not-exist.exe"), Path("does-not-exist.oxt"), tmp_path)
    frame._bridge_ready.set()  # simulate a real, already-connected bridge

    calls = []
    monkeypatch.setattr("scanmaster_app.main_window.document_open.open_document", lambda bridge, path, home: calls.append((bridge, path, home)))

    fake_path = tmp_path / "book.txt"
    fake_path.write_text("content")
    try:
        frame._open_document(fake_path)
        assert calls == [(frame.bridge, fake_path, tmp_path)]
    finally:
        frame.Destroy()


@pytest.mark.skipif(
    not (__import__("os").environ.get(_SOFFICE_ENV) and __import__("os").environ.get(_OXT_ENV)),
    reason=f"set {_SOFFICE_ENV} and {_OXT_ENV} to a real soffice.exe/.oxt to run this live integration test",
)
def test_real_bridge_launch_through_the_gui_class_becomes_ready(wx_app):
    """Real, live end-to-end: constructs the actual MainFrame against a
    real portable LibreOffice + built extension, and confirms the
    background launch thread genuinely connects - the same bridge every
    other live test in this branch already exercises, now driven through
    the GUI class itself rather than lo_bridge directly."""
    import os

    soffice = Path(os.environ[_SOFFICE_ENV])
    oxt = Path(os.environ[_OXT_ENV])
    frame = MainFrame(soffice, oxt, _REPO_ROOT)
    try:
        deadline = time.monotonic() + 60.0
        while not frame._bridge_ready.is_set() and time.monotonic() < deadline:
            wx.Yield()
            time.sleep(0.2)
        assert frame._bridge_ready.is_set(), f"bridge never became ready: {frame._bridge_error}"
        assert frame.bridge.is_running()
    finally:
        frame.Destroy()
