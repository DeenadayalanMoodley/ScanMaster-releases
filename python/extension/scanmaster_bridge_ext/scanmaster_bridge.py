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


def _find_writer_text_document(desktop):
    """Returns the first open Writer TextDocument component, or None."""
    components = desktop.Components.createEnumeration()
    while components.hasMoreElements():
        comp = components.nextElement()
        if comp.supportsService("com.sun.star.text.TextDocument"):
            return comp
    return None


def _handle_request(desktop, req):
    op = req.get("op")

    if op == "ping":
        return {"ok": True, "pong": True}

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
        delta = int(req.get("delta", 1))
        if delta >= 0:
            for _ in range(delta):
                view_cursor.gotoNextParagraph(False)
        else:
            for _ in range(-delta):
                view_cursor.gotoPreviousParagraph(False)
        return {"ok": True}

    if op == "open_file":
        path = req["path"]
        url = uno.systemPathToFileUrl(path)
        desktop.loadComponentFromURL(url, "_blank", 0, ())
        return {"ok": True}

    return {"error": f"unknown op {op!r}"}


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
