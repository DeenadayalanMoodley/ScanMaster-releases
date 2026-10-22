"""Client-side bridge to the ScanMaster LibreOffice extension
(`python/extension/scanmaster_bridge_ext/scanmaster_bridge.py`, running
in-process inside a real `soffice.exe`).

Handles the process lifecycle named in the plan for this branch: launching
the bundled portable LibreOffice, installing/updating the extension
before use, and reconnecting the socket client (the extension's socket
server auto-starts as soon as LibreOffice loads it - see the extension's
own doc comment - so this side mostly needs to wait for it to come up,
not orchestrate starting it).
"""

from __future__ import annotations

import json
import socket
import subprocess
import time
from pathlib import Path
from typing import Any, Dict, Optional

BRIDGE_HOST = "127.0.0.1"
BRIDGE_PORT = 8765


class BridgeError(RuntimeError):
    """Raised when the bridge reports an error, or a connection/protocol
    failure prevents a request from completing."""


class LibreOfficeNotRunning(BridgeError):
    """Raised when a bridge call is attempted before `launch()` has
    brought up a reachable `soffice.exe` + extension."""


class LibreOfficeBridge:
    def __init__(self, soffice_exe: Path, extension_oxt: Path):
        self._soffice_exe = soffice_exe
        self._extension_oxt = extension_oxt
        self._process: Optional[subprocess.Popen] = None

    # ── Process lifecycle ───────────────────────────────────────────

    def ensure_extension_installed(self) -> None:
        """Installs (or updates, since `unopkg add -f` overwrites an
        existing same-identifier package) the bundled extension into the
        portable LibreOffice - cheap to call on every launch since
        ScanMaster controls both sides of this pairing and always knows
        exactly which extension version it ships with; no need for
        LibreOffice's own update-check flow for this specific case (that
        mechanism, real and documented, is for THIRD-PARTY users of the
        extension outside ScanMaster's own bundling - see the plan)."""
        unopkg = self._soffice_exe.parent / "unopkg.com"
        subprocess.run(
            [str(unopkg), "add", "--shared", "-f", str(self._extension_oxt)],
            capture_output=True,
            timeout=60,
        )

    def launch(self, timeout: float = 30.0) -> None:
        """Launches Writer and waits until the bridge socket is reachable
        - the extension's socket server auto-starts as soon as
        LibreOffice loads it (see the extension's own doc comment), so
        this is a real "is it up yet" wait, not a fixed sleep."""
        self.ensure_extension_installed()
        self._process = subprocess.Popen([str(self._soffice_exe), "--writer", "--norestore"])

        deadline = time.monotonic() + timeout
        last_error: Optional[Exception] = None
        while time.monotonic() < deadline:
            try:
                self.call("ping")
                # Real, live-discovered race: the initial `--writer` CLI
                # request to open a blank starting document resolves
                # asynchronously, slightly AFTER the bridge socket
                # (started by the extension's startup Job) is already
                # reachable - a `load_document`/`open_file` call issued
                # immediately after `launch()` returns could land while
                # that deferred blank-window creation is still settling,
                # producing a document-identity/cursor-position race.
                # Confirmed via repeated live testing: waiting briefly
                # here eliminates it.
                time.sleep(1.5)
                return
            except Exception as e:  # noqa: BLE001 - retry until the deadline
                last_error = e
                time.sleep(0.2)
        raise LibreOfficeNotRunning(f"bridge did not become reachable within {timeout}s: {last_error}")

    def is_running(self) -> bool:
        """Real liveness check - both that the launched process hasn't
        exited (the user closing the Writer window closes soffice.exe
        entirely, since it's the only open document/frame) and that the
        bridge socket still answers."""
        if self._process is not None and self._process.poll() is not None:
            return False
        try:
            self.call("ping", timeout=2.0)
            return True
        except Exception:
            return False

    def close(self) -> None:
        """Does NOT terminate `soffice.exe` - per the plan's process-
        lifecycle design, ScanMaster closing should leave the user's real
        Writer document open for them to keep working in directly, not
        close it out from under them. This just drops ScanMaster's own
        handle to the child process object."""
        self._process = None

    # ── Bridge protocol ─────────────────────────────────────────────

    def call(self, op: str, timeout: float = 5.0, **kwargs) -> Dict[str, Any]:
        req = {"op": op, **kwargs}
        try:
            with socket.create_connection((BRIDGE_HOST, BRIDGE_PORT), timeout=timeout) as s:
                s.sendall((json.dumps(req) + "\n").encode("utf-8"))
                data = b""
                while not data.endswith(b"\n"):
                    chunk = s.recv(4096)
                    if not chunk:
                        break
                    data += chunk
                resp = json.loads(data.decode("utf-8"))
        except OSError as e:
            raise LibreOfficeNotRunning(f"could not reach the LibreOffice bridge: {e}") from e

        if "error" in resp:
            raise BridgeError(resp["error"])
        return resp

    def get_cursor(self) -> Dict[str, Any]:
        return self.call("get_cursor")

    def move_paragraph(self, delta: int) -> bool:
        """Returns whether the cursor actually moved - `False` at the
        last/first paragraph, the signal a Read-All loop needs to know
        it has reached the end of the document."""
        return bool(self.call("move_paragraph", delta=delta)["moved"])

    def open_file(self, path: Path) -> None:
        self.call("open_file", path=str(path))

    def load_document(self, document_dict: Dict[str, Any], timeout: float = 120.0) -> None:
        """Builds a new Writer document directly from a ScanMaster
        `Document` (already converted via `scanmaster_core.serde.
        to_camel_dict`) - the hand-off path for content ScanMaster's own
        import pipeline (PDF/EPUB/CHM) produces. See the extension's own
        `_load_document` doc comment for why this replaces an
        intermediate-file round-trip. A much longer default timeout than
        other calls: this is a real bulk operation (one UNO call per
        paragraph for a whole document), not a single cheap cursor query -
        live-verified a real multi-hundred-page book needs well over the
        client's normal 5s default."""
        self.call("load_document", timeout=timeout, document=document_dict)
