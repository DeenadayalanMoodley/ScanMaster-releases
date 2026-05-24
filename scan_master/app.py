"""Scan Master application class."""

import sys
import traceback
from pathlib import Path

import wx


APP_NAME    = "Scan Master"
VENDOR_NAME = "Deenadayalan Moodley"


def _app_dir() -> Path:
    """Return the directory that contains the running executable (or script)."""
    if getattr(sys, "frozen", False):
        return Path(sys.executable).parent
    return Path(__file__).parent.parent


class ScanMasterApp(wx.App):
    """Top-level wx.App for Scan Master."""

    def OnInit(self) -> bool:
        self.SetAppName(APP_NAME)
        self.SetVendorName(VENDOR_NAME)

        self._locale = wx.Locale()
        self._locale.Init(wx.LANGUAGE_DEFAULT)

        # Show splash screen while the rest of startup loads.
        from scan_master.splash import show_splash
        show_splash()

        # Initialise SQLite database before creating any UI.
        app_dir = _app_dir()
        db_path = app_dir / "preferences.db"
        from scan_master.db import init_db
        db = init_db(str(db_path))

        # One-time migration from legacy scan_master.ini if it exists.
        ini_path = app_dir / "scan_master.ini"
        db.migrate_from_ini(str(ini_path))

        from scan_master.main_frame import MainFrame
        frame = MainFrame()
        frame.Show()
        self.SetTopWindow(frame)
        return True

    def OnExceptionInEventHandler(self) -> None:
        wx.MessageBox(
            traceback.format_exc(),
            "Unhandled exception",
            wx.OK | wx.ICON_ERROR,
        )
