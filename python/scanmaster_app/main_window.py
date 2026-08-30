"""ScanMaster's own main window - the wxPython "control panel" from the
plan's UI-split design: menus for Open/Scan/Read-Aloud/Preferences, but
no document text ever shown here. Opening or scanning a document brings
the real Writer window forward with the content in it; the user works in
Writer directly and switches back to this window (Alt+Tab) for
scan/import/read-aloud/settings actions.

Ordinary wx stock menu items/IDs are used throughout (`wx.ID_OPEN`,
`wx.ID_EXIT`, `wx.ID_ABOUT`) rather than custom controls - this project's
own history is explicit that plain wx widgets are well-supported by NVDA
via MSAA, unlike the old wxWidgets `RichTextControl` that caused the
original Python version to be abandoned; there is no rich text control
anywhere in this window.

Real NVDA verification of this window itself is still owed by the user,
matching this project's own established discipline throughout this
rewrite: this module is built and mechanically verified (launches,
background threads behave correctly, no crash), but "is it actually
accessible" needs a real screen reader, not just working code.
"""

from __future__ import annotations

import threading
from pathlib import Path
from typing import Optional

import pythoncom
import wx

from scanmaster_app import document_open
from scanmaster_app import read_aloud
from scanmaster_app import sapi5
from scanmaster_app.lo_bridge import LibreOfficeBridge

ID_READ_ALL = wx.NewIdRef()
ID_STOP_READING = wx.NewIdRef()


def _call_after_safely(*args, **kwargs) -> None:
    """`wx.CallAfter` from a background thread, tolerating the real race
    where the app has already been torn down (window closed, process
    shutting down) by the time a background thread gets around to
    reporting a result - a bare `wx.CallAfter` raises `AssertionError`
    in that case, which would otherwise surface as an unhandled
    exception in a daemon thread."""
    if wx.App.Get() is None:
        return
    try:
        wx.CallAfter(*args, **kwargs)
    except AssertionError:
        pass


class MainFrame(wx.Frame):
    def __init__(self, soffice_exe: Path, extension_oxt: Path, home: Path):
        super().__init__(None, title="ScanMaster", size=(480, 260))
        self._home = home
        self.bridge = LibreOfficeBridge(soffice_exe, extension_oxt)
        self._bridge_ready = threading.Event()
        self._bridge_error: Optional[str] = None

        self._read_stop_event = threading.Event()
        self._read_thread: Optional[threading.Thread] = None

        self._build_menu_bar()
        self.CreateStatusBar()
        self.SetStatusText("Starting LibreOffice…")

        self.Bind(wx.EVT_CLOSE, self._on_close)

        threading.Thread(target=self._launch_bridge, name="scanmaster-bridge-launch", daemon=True).start()

    # ── Menu ─────────────────────────────────────────────────────────

    def _build_menu_bar(self) -> None:
        file_menu = wx.Menu()
        file_menu.Append(wx.ID_OPEN, "&Open File…\tCtrl+O")
        file_menu.AppendSeparator()
        file_menu.Append(wx.ID_EXIT, "E&xit\tAlt+F4")

        read_menu = wx.Menu()
        read_menu.Append(ID_READ_ALL, "&Read All\tCtrl+R")
        read_menu.Append(ID_STOP_READING, "&Stop Reading\tCtrl+.")

        help_menu = wx.Menu()
        help_menu.Append(wx.ID_ABOUT, "&About ScanMaster")

        menu_bar = wx.MenuBar()
        menu_bar.Append(file_menu, "&File")
        menu_bar.Append(read_menu, "&Read")
        menu_bar.Append(help_menu, "&Help")
        self.SetMenuBar(menu_bar)

        self.Bind(wx.EVT_MENU, self._on_open, id=wx.ID_OPEN)
        self.Bind(wx.EVT_MENU, self._on_exit, id=wx.ID_EXIT)
        self.Bind(wx.EVT_MENU, self._on_read_all, id=ID_READ_ALL)
        self.Bind(wx.EVT_MENU, self._on_stop_reading, id=ID_STOP_READING)
        self.Bind(wx.EVT_MENU, self._on_about, id=wx.ID_ABOUT)

    # ── Bridge lifecycle ─────────────────────────────────────────────

    def _launch_bridge(self) -> None:
        try:
            self.bridge.launch()
            self._bridge_ready.set()
            _call_after_safely(self.SetStatusText, "Ready.")
        except Exception as e:  # noqa: BLE001 - any failure to start LibreOffice must be reported, never crash this background thread silently
            self._bridge_error = str(e)
            _call_after_safely(self.SetStatusText, f"LibreOffice failed to start: {e}")

    def _require_bridge_ready(self) -> bool:
        if self._bridge_ready.is_set():
            return True
        message = "LibreOffice is still starting. Please wait a moment and try again."
        if self._bridge_error:
            message = f"LibreOffice failed to start: {self._bridge_error}"
        wx.MessageBox(message, "ScanMaster", wx.OK | wx.ICON_INFORMATION, self)
        return False

    # ── File > Open ──────────────────────────────────────────────────

    def _on_open(self, _event: wx.CommandEvent) -> None:
        if not self._require_bridge_ready():
            return

        with wx.FileDialog(
            self,
            "Open document",
            wildcard="Supported documents|*.txt;*.rtf;*.html;*.htm;*.docx;*.odt;*.doc;*.pdf;*.epub;*.chm|All files|*.*",
            style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST,
        ) as dialog:
            if dialog.ShowModal() != wx.ID_OK:
                return
            path = Path(dialog.GetPath())

        self.SetStatusText(f"Opening {path.name}…")
        threading.Thread(target=self._open_document, args=(path,), name="scanmaster-open-document", daemon=True).start()

    def _open_document(self, path: Path) -> None:
        try:
            document_open.open_document(self.bridge, path, self._home)
            _call_after_safely(self.SetStatusText, f"Opened {path.name}.")
        except Exception as e:  # noqa: BLE001 - surface every import failure to the user, never crash the UI thread
            _call_after_safely(self.SetStatusText, "Ready.")
            _call_after_safely(wx.MessageBox, f"Could not open {path.name}:\n{e}", "ScanMaster", wx.OK | wx.ICON_ERROR, self)

    # ── Read > Read All / Stop Reading ──────────────────────────────

    def _on_read_all(self, _event: wx.CommandEvent) -> None:
        if not self._require_bridge_ready():
            return
        if self._read_thread is not None and self._read_thread.is_alive():
            return  # already reading

        self._read_stop_event.clear()
        self.SetStatusText("Reading…")
        self._read_thread = threading.Thread(target=self._read_all_worker, name="scanmaster-read-all", daemon=True)
        self._read_thread.start()

    def _read_all_worker(self) -> None:
        # The SAPI5 COM voice is created and used exclusively on this
        # worker thread - see read_aloud.read_all's own doc comment on
        # why should_stop is checked only between paragraphs, never used
        # to reach into a speaker's engine from another thread. Real,
        # live-discovered requirement: a plain `threading.Thread` has no
        # COM apartment of its own - creating the SAPI5 COM object here
        # without an explicit CoInitialize first fails with "CoInitialize
        # has not been called." every time, not intermittently.
        pythoncom.CoInitialize()
        try:
            voice = sapi5.Sapi5Voice()
            count = read_aloud.read_all(self.bridge, voice, should_stop=self._read_stop_event.is_set)
            _call_after_safely(self.SetStatusText, f"Finished reading ({count} paragraph(s)).")
        except Exception as e:  # noqa: BLE001 - never crash the UI thread over a speech failure
            _call_after_safely(self.SetStatusText, "Ready.")
            _call_after_safely(wx.MessageBox, f"Reading failed:\n{e}", "ScanMaster", wx.OK | wx.ICON_ERROR, self)
        finally:
            pythoncom.CoUninitialize()

    def _on_stop_reading(self, _event: wx.CommandEvent) -> None:
        self._read_stop_event.set()

    # ── Help > About ─────────────────────────────────────────────────

    def _on_about(self, _event: wx.CommandEvent) -> None:
        wx.MessageBox(
            "ScanMaster\n\nDocument scanning, OCR, and reading, "
            "using LibreOffice Writer as the editing surface.",
            "About ScanMaster",
            wx.OK | wx.ICON_INFORMATION,
            self,
        )

    # ── Shutdown ─────────────────────────────────────────────────────

    def _on_exit(self, _event: wx.CommandEvent) -> None:
        self.Close()

    def _on_close(self, event: wx.CloseEvent) -> None:
        self._read_stop_event.set()
        # Deliberately does not terminate soffice.exe - per the plan's
        # process-lifecycle design, closing ScanMaster should leave the
        # user's real Writer document open, not close it out from under
        # them.
        self.bridge.close()
        event.Skip()
