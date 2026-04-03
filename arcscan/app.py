"""ArcScan application class."""

import traceback
import wx


APP_NAME    = "ArcScan"
VENDOR_NAME = "DeenadayalanMoodley"
CONFIG_PATH = f"/{APP_NAME}/"


class ArcScanApp(wx.App):
    """Top-level wx.App for ArcScan.

    Responsibilities:
    - Set app/vendor name for wx.Config key namespacing.
    - Initialise locale (enables translated wx stock button labels).
    - Create the main frame.
    """

    def OnInit(self) -> bool:
        self.SetAppName(APP_NAME)
        self.SetVendorName(VENDOR_NAME)

        # Locale -- use the system default locale so wx stock strings are
        # translated.  Errors are non-fatal; English fallback is fine.
        self._locale = wx.Locale()
        self._locale.Init(wx.LANGUAGE_DEFAULT)

        # Lazy import to avoid circular dependency at module load time.
        from arcscan.main_frame import MainFrame
        frame = MainFrame()
        frame.Show()
        self.SetTopWindow(frame)
        return True

    def OnExceptionInEventHandler(self) -> None:
        """Surface exceptions from event handlers instead of swallowing them."""
        wx.MessageBox(
            traceback.format_exc(),
            "Unhandled exception",
            wx.OK | wx.ICON_ERROR,
        )
