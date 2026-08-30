"""ScanMaster's real entry point - resolves real install paths via
`AppPaths`, then shows the main control-panel window."""

from __future__ import annotations

import wx

from scanmaster_app.app_paths import AppPaths
from scanmaster_app.main_window import MainFrame


def main() -> None:
    paths = AppPaths.resolve()
    app = wx.App()
    frame = MainFrame(paths.soffice_exe_path(), paths.bundled_extension_path(), paths.home_directory)
    frame.Show()
    app.MainLoop()


if __name__ == "__main__":
    main()
