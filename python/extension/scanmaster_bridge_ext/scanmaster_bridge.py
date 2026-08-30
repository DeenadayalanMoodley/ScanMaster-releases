# ScanMaster LibreOffice bridge extension.
#
# Runs in-process inside soffice.exe. Three responsibilities:
#  1. `ScanMasterBridgeStartupJob` (a real `com.sun.star.task.XJob`,
#     registered in `Jobs.xcu` against the `onFirstVisibleTask` startup
#     event) starts the bridge socket server as soon as LibreOffice
#     finishes starting - NOT at module-import time, which was tried and
#     found unsafe: `unopkg` itself imports this module (a minimal,
#     non-UI/headless context) to read its `g_ImplementationHelper`
#     registration during install/update, and creating a Desktop service
#     and binding a socket THERE crashed unopkg's own internal helper
#     process ("Binary URP bridge disposed during call"). A `Job` bound
#     to a real startup event only ever fires inside a genuine, running
#     Desktop session, never during headless registration - the
#     purpose-built mechanism for exactly this need.
#  2. The socket server itself (`_run_server`) answers ScanMaster's own
#     process over a small JSON protocol - cursor/text queries, document
#     open.
#  3. `ScanMasterBridge` (a `com.sun.star.task.XJobExecutor`) registers a
#     "ScanMaster" menu entry (via `Addons.xcu`) with a diagnostic test
#     dialog - kept from the original feasibility spike as a real, live
#     way to confirm the extension is loaded and NVDA-accessible without
#     needing ScanMaster's own process running.
#
# Real, verified finding (feasibility spike, 2026-08-30): calling UNO
# document/cursor APIs directly from this socket server's own background
# thread (not LibreOffice's main/UI thread) works without issue - no
# hang, no crash, across 1000+ calls, at sub-millisecond median latency.

import json
import socket
import threading

import uno
import unohelper
from com.sun.star.task import XJob, XJobExecutor

BRIDGE_PORT = 8765

_server_started = threading.Event()

# Real, live-discovered fix: `desktop.CurrentComponent` does NOT update
# synchronously right after `loadComponentFromURL` returns - a document
# just opened/created by ScanMaster's own `open_file`/`load_document`
# call is not reliably "current" the instant a following bridge call
# (e.g. `get_cursor`) arrives, since nothing in this automation flow
# necessarily gives the new frame real OS-level focus. Tracking the
# document ScanMaster itself most recently opened/created sidesteps
# ambient LibreOffice focus-tracking entirely for the case that actually
# matters in practice.
_active_document = None


def _find_writer_text_document(desktop):
    """Returns the Writer TextDocument ScanMaster should be operating on:
    the one it most recently opened/created via `open_file`/
    `load_document`, if it's still open; otherwise falls back to
    `desktop.CurrentComponent` (a real, still-open document the user
    switched to some other way), then to "first found by enumeration"
    (last resort - not deterministic with multiple documents open, but
    better than nothing)."""
    global _active_document
    if _active_document is not None:
        try:
            # Any UNO call on a closed/disposed document raises - that's
            # the only reliable "is it still open" signal PyUNO gives us.
            if _active_document.supportsService("com.sun.star.text.TextDocument"):
                return _active_document
        except Exception:  # noqa: BLE001 - the doc was closed/disposed; fall through
            _active_document = None

    current = desktop.CurrentComponent
    if current is not None and current.supportsService("com.sun.star.text.TextDocument"):
        return current

    components = desktop.Components.createEnumeration()
    while components.hasMoreElements():
        comp = components.nextElement()
        if comp.supportsService("com.sun.star.text.TextDocument"):
            return comp
    return None


def _handle_request(desktop, req):
    op = req.get("op")

    # Real, necessary ordering fix: these three operations do NOT require
    # a pre-existing Writer document (two of them CREATE one) - they must
    # be dispatched before the "requires an existing doc" gate below, not
    # after it (an earlier version of this function had `open_file` AFTER
    # that gate, a latent bug masked in testing because a blank document
    # already happened to be open every time it was exercised).
    if op == "ping":
        return {"ok": True, "pong": True}

    if op == "open_file":
        global _active_document
        path = req["path"]
        url = uno.systemPathToFileUrl(path)
        _active_document = desktop.loadComponentFromURL(url, "_blank", 0, ())
        return {"ok": True}

    if op == "load_document":
        return _load_document(desktop, req["document"])

    doc = _find_writer_text_document(desktop)
    if doc is None:
        return {"error": "no Writer document open"}

    controller = doc.getCurrentController()
    view_cursor = controller.getViewCursor()

    if op == "get_cursor":
        para_text = view_cursor.getString()
        para_cursor = doc.Text.createTextCursorByRange(view_cursor.Start)
        para_cursor.gotoStartOfParagraph(False)
        para_cursor.gotoEndOfParagraph(True)
        return {
            "selection_text": para_text,
            "paragraph_text": para_cursor.getString(),
            "para_style_name": para_cursor.ParaStyleName,
        }

    if op == "move_paragraph":
        # Real bug found and fixed here, live-verified: `gotoNextParagraph`/
        # `gotoPreviousParagraph` (from `XParagraphCursor`) are NOT
        # reachable directly on the bare `ViewCursor` object returned by
        # `getViewCursor()` (raises `AttributeError` in PyUNO) - only on a
        # real TEXT cursor, exactly like `get_cursor`'s own
        # `createTextCursorByRange` already does successfully. Move a
        # throwaway text cursor instead, then reposition the real view
        # cursor to match via `gotoRange`.
        para_cursor = doc.Text.createTextCursorByRange(view_cursor.Start)
        delta = int(req.get("delta", 1))
        moved = True
        if delta >= 0:
            for _ in range(delta):
                moved = bool(para_cursor.gotoNextParagraph(False))
                if not moved:
                    break
        else:
            for _ in range(-delta):
                moved = bool(para_cursor.gotoPreviousParagraph(False))
                if not moved:
                    break
        view_cursor.gotoRange(para_cursor.Start, False)
        return {"ok": True, "moved": moved}

    return {"error": f"unknown op {op!r}"}


# Maps ScanMaster's own style names (see python/scanmaster_core/
# builtin_styles.py) to LibreOffice Writer's real, built-in English
# paragraph style names - not identical naming, so a genuine mapping
# table, not a passthrough.
_STYLE_NAME_MAP = {
    "normal": "Default Paragraph Style",
    "heading 1": "Heading 1",
    "heading 2": "Heading 2",
    "heading 3": "Heading 3",
    "heading 4": "Heading 4",
    "heading 5": "Heading 5",
    "heading 6": "Heading 6",
    "quote": "Quotations",
    "code": "Preformatted Text",
}


def _writer_style_name(scanmaster_style_name: str) -> str:
    return _STYLE_NAME_MAP.get((scanmaster_style_name or "").lower(), "Default Paragraph Style")


def _load_document(desktop, document: dict) -> dict:
    """Builds a REAL new Writer document directly via UNO text-insertion
    calls, from a ScanMaster `Document` (as produced by
    `scanmaster_core.serde.to_camel_dict`) - the hand-off mechanism for
    content ScanMaster's OWN import pipeline (PDF/EPUB/CHM) produces, in
    place of round-tripping through an intermediate DOCX file: this
    architecture already has direct, fast UNO access to Writer (proven in
    the feasibility spike, sub-millisecond per call), so building the
    document natively avoids porting an entire ~1100-line OOXML writer
    for no real benefit. Deliberately scoped for now to plain
    paragraph/heading text and page breaks - character-level run
    formatting (bold/italic/etc.) and images are not yet wired in, added
    incrementally as later phases need them, matching this project's own
    phased-porting discipline.
    """
    global _active_document
    new_doc = desktop.loadComponentFromURL("private:factory/swriter", "_blank", 0, ())
    _active_document = new_doc
    text = new_doc.getText()
    cursor = text.createTextCursor()
    view_cursor = new_doc.getCurrentController().getViewCursor()

    metadata = document.get("metadata") or {}
    if metadata.get("title"):
        new_doc.DocumentProperties.Title = metadata["title"]
    if metadata.get("author"):
        new_doc.DocumentProperties.Author = metadata["author"]

    pages = document.get("pages") or []
    first_paragraph = True
    for page in pages:
        for block in page.get("blocks") or []:
            block_kind = block.get("blockKind", "paragraph")

            if block_kind == "break":
                # A real page break, applied to the NEXT paragraph -
                # matches how UNO expresses page breaks (a paragraph
                # property, not an inserted character).
                if not first_paragraph:
                    text.insertControlCharacter(cursor, uno.getConstantByName(
                        "com.sun.star.text.ControlCharacter.PARAGRAPH_BREAK"
                    ), False)
                cursor.BreakType = uno.Enum("com.sun.star.style.BreakType", "PAGE_BEFORE")
                first_paragraph = False
                continue

            if not first_paragraph:
                text.insertControlCharacter(cursor, uno.getConstantByName(
                    "com.sun.star.text.ControlCharacter.PARAGRAPH_BREAK"
                ), False)
            first_paragraph = False

            runs = block.get("runs") or []
            block_text = "".join(r.get("text", "") for r in runs)
            text.insertString(cursor, block_text, False)
            try:
                cursor.ParaStyleName = _writer_style_name(block.get("style", "Normal"))
            except Exception:  # noqa: BLE001 - a style name Writer doesn't recognize must not abort the whole load
                pass

    # Real, live-discovered fix: the ViewCursor tracks the text cursor's
    # own end-of-document position after all these insertions, NOT the
    # document start - a fresh document handed off this way must start
    # reading from paragraph one, not accidentally resume at the last
    # paragraph.
    view_cursor.gotoStart(False)

    return {"ok": True}


def _run_server(desktop):
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", BRIDGE_PORT))
    srv.listen(5)
    while True:
        conn, _addr = srv.accept()
        try:
            data = b""
            while not data.endswith(b"\n"):
                chunk = conn.recv(4096)
                if not chunk:
                    break
                data += chunk
            if not data:
                continue
            req = json.loads(data.decode("utf-8"))
            try:
                resp = _handle_request(desktop, req)
            except Exception as e:  # noqa: BLE001 - report all errors to the client, never crash the server
                resp = {"error": f"{type(e).__name__}: {e}"}
            conn.sendall((json.dumps(resp) + "\n").encode("utf-8"))
        finally:
            conn.close()


def _ensure_server_started(desktop):
    """Starts the bridge socket server (idempotent - safe to call from
    every real trigger point). NOT called at module-import time: that
    was tried and live-verified UNSAFE - `unopkg` itself imports this
    module (a minimal, non-UI/headless context) to read its
    `g_ImplementationHelper` registration during install/update, and
    creating a Desktop service and binding a socket THERE crashed
    unopkg's own internal helper process ("Binary URP bridge disposed
    during call"). Started instead from `ScanMasterBridgeStartupJob`
    below, a real `com.sun.star.task.Job` registered to fire on a
    genuine LibreOffice startup event - which, unlike module import,
    only ever happens inside a real, running Desktop session."""
    if _server_started.is_set():
        return
    _server_started.set()
    t = threading.Thread(target=_run_server, args=(desktop,), daemon=True)
    t.start()


class ScanMasterBridge(unohelper.Base, XJobExecutor):
    """Registers the `service:org.scanmaster.bridge?test` command used by
    the `Addons.xcu` "ScanMaster" menu entry - a live, NVDA-testable
    diagnostic dialog, independent of the bridge socket server above
    (which is already running by the time any menu click could happen)."""

    def __init__(self, context):
        self.context = context
        self.desktop = context.ServiceManager.createInstanceWithContext("com.sun.star.frame.Desktop", context)

    def trigger(self, args):
        if args == "test":
            self._show_test_dialog()

    def _show_test_dialog(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        dlg_url = "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/TestDialog.xdl"
        dialog = dialog_provider.createDialog(dlg_url)
        dialog.execute()
        dialog.dispose()


class ScanMasterBridgeStartupJob(unohelper.Base, XJob):
    """Real `com.sun.star.task.XJob` bound to the `onFirstVisibleTask`
    startup event via `Jobs.xcu` - see this module's top-level doc
    comment for why this, not module-import time, is the safe place to
    start the bridge socket server."""

    def __init__(self, context):
        self.context = context

    def execute(self, _args):
        desktop = self.context.ServiceManager.createInstanceWithContext("com.sun.star.frame.Desktop", self.context)
        _ensure_server_started(desktop)
        return None


g_ImplementationHelper = unohelper.ImplementationHelper()
g_ImplementationHelper.addImplementation(
    ScanMasterBridge,
    "org.scanmaster.bridge",
    ("com.sun.star.task.JobExecutor",),
)
g_ImplementationHelper.addImplementation(
    ScanMasterBridgeStartupJob,
    "org.scanmaster.bridge.StartupJob",
    ("com.sun.star.task.Job",),
)
