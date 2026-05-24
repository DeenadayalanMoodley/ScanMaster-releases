"""Scan Master entry point."""

import sys
import wx

# Ensure the project root is on sys.path when running as a script.
if __name__ == "__main__":
    import os
    sys.path.insert(0, os.path.dirname(__file__))

from scan_master.app import ScanMasterApp


def main() -> None:
    app = ScanMasterApp(redirect=False)
    app.MainLoop()


if __name__ == "__main__":
    main()
