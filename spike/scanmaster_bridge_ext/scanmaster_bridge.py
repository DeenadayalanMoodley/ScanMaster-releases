# ScanMaster bridge extension - feasibility spike only.
#
# Implements a single UNO JobExecutor service that:
#  1. Shows a test dialog (proving Addons.xcu menu + .xdl dialog + NVDA
#     accessibility of both, live).
#  2. Starts a small local JSON-over-TCP socket server exposing a few
#     document/cursor operations, so an external ScanMaster process can
#     drive Writer without a separate URP connection - this component
#     already runs in-process inside soffice.exe.
#
# Real, open question this spike exists to answer: can UNO document/
# cursor calls be made safely from a background Python thread (the
# socket server's own thread), or do they need to be marshaled onto
# LibreOffice's main thread? Deliberately NOT assumed away - the first
# version below calls UNO directly from the socket thread and the spike
# observes what actually happens.

import json
import socket
import threading

import uno
import unohelper
from com.sun.star.task import XJobExecutor
from com.sun.star.awt import DialogProvider2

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


def _handle_request(context, desktop, req):
    op = req.get("op")
    doc = _find_writer_text_document(desktop)
    if doc is None:
        return {"error": "no Writer document open"}

    controller = doc.getCurrentController()
    view_cursor = controller.getViewCursor()

    if op == "get_cursor":
        para_text = view_cursor.getString()
        # If the selection is empty (typical), expand a copy of the
        # cursor to the enclosing paragraph to read its text/style
        # without disturbing the user's real cursor/selection.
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


def _run_server(context, desktop):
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
                resp = _handle_request(context, desktop, req)
            except Exception as e:  # noqa: BLE001 - spike, report all errors to the client
                resp = {"error": f"{type(e).__name__}: {e}"}
            conn.sendall((json.dumps(resp) + "\n").encode("utf-8"))
        finally:
            conn.close()


class ScanMasterBridge(unohelper.Base, XJobExecutor):
    def __init__(self, context):
        self.context = context
        self.desktop = context.ServiceManager.createInstanceWithContext(
            "com.sun.star.frame.Desktop", context
        )

    def trigger(self, args):
        if args == "test":
            self._show_test_dialog()
            self._ensure_server_started()

    def _ensure_server_started(self):
        if _server_started.is_set():
            return
        _server_started.set()
        t = threading.Thread(
            target=_run_server, args=(self.context, self.desktop), daemon=True
        )
        t.start()

    def _show_test_dialog(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        dlg_url = (
            "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/TestDialog.xdl"
        )
        dialog = dialog_provider.createDialog(dlg_url)
        dialog.execute()
        dialog.dispose()


g_ImplementationHelper = unohelper.ImplementationHelper()
g_ImplementationHelper.addImplementation(
    ScanMasterBridge,
    "org.scanmaster.bridge",
    ("com.sun.star.task.JobExecutor",),
)
