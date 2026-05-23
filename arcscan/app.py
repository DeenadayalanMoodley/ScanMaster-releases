"""ArcScan application class."""

import sys
import traceback
from pathlib import Path

import wx


APP_NAME    = "ArcScan"
VENDOR_NAME = "Deenadayalan Moodley"


def _app_dir() -> Path:
    """Return the directory that contains the running executable (or script)."""
    if getattr(sys, "frozen", False):
        return Path(sys.executable).parent
    return Path(__file__).parent.parent


class ArcScanApp(wx.App):
    """Top-level wx.App for ArcScan."""

    def OnInit(self) -> bool:
        self.SetAppName(APP_NAME)
        self.SetVendorName(VENDOR_NAME)

        self._locale = wx.Locale()
        self._locale.Init(wx.LANGUAGE_DEFAULT)

        # Show splash screen while the rest of startup loads.
        from arcscan.splash import show_splash
        show_splash()

        # Initialise SQLite database before creating any UI.
        app_dir = _app_dir()
        db_path = app_dir / "preferences.db"
        from arcscan.db import init_db
        db = init_db(str(db_path))

        # One-time migration from legacy arcscan.ini if it exists.
        ini_path = app_dir / "arcscan.ini"
        db.migrate_from_ini(str(ini_path))

        from arcscan.main_frame import MainFrame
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
