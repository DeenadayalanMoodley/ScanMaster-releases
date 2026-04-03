"""ArcScan entry point."""

import sys
import wx

# Ensure the project root is on sys.path when running as a script.
if __name__ == "__main__":
    import os
    sys.path.insert(0, os.path.dirname(__file__))

from arcscan.app import ArcScanApp


def main() -> None:
    app = ArcScanApp(redirect=False)
    app.MainLoop()


if __name__ == "__main__":
    main()
