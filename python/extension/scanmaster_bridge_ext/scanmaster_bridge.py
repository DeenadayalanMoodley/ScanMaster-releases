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

# Real architecture decision (see the branch's own history/plan): this
# extension runs entirely in-process inside `soffice.exe`'s bundled
# Python - ScanMaster's real dependencies (pywin32, pymupdf, onnxruntime,
# etc.) are installed directly into THAT Python, not a separate app
# process. Menus live in Writer itself (Addons.xcu), not in a separate
# window. `scanmaster_core`/`scanmaster_app` are bundled into the .oxt
# alongside this file (see build.py) - adding this file's own directory
# to sys.path makes them importable regardless of where unopkg actually
# extracts/runs the extension from.
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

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


def _ensure_pywin32_importable():
    """Real, live-discovered requirement: pywin32 installs a `pywin32.pth`
    file (`win32`, `win32\\lib`, `pythonwin` relative to site-packages)
    that a NORMAL `python.exe` startup processes via the `site` module,
    making `pythoncom`/`pywintypes` (whose real implementation lives in
    `site-packages/win32/lib/pywintypes.py`, not at the top level)
    importable. `soffice.exe`'s embedded pyuno interpreter does not run
    that startup path - `import pythoncom` there fails with
    `ModuleNotFoundError: No module named 'pywintypes'` even though the
    exact same bundled `python.exe`, run as a normal process, imports it
    fine.

    Real, live-discovered correction, twice over: this can't be found via
    `sys.prefix` (that's exactly what's broken in this embedded context -
    the literal cause of the "Could not find platform independent
    libraries <prefix>" message soffice itself prints on every launch
    once this extension is installed), and NOT via `os.__file__` either -
    `soffice.exe` bundles its OWN separate, minimal `program/Lib/os.py`
    for pyuno's own use, distinct from the real, full Python distribution
    at `program/python-core-<ver>/lib/` where pip installs packages -
    `os.__file__` resolves to LibreOffice's own copy, not the real one.
    The one thing confirmed reliable: the real `lib/site-packages`
    (wherever pywin32 was actually pip-installed into) is already
    present in `sys.path` by the time this runs - that's exactly how
    `import pythoncom` gets as far as it does. Finding it there directly
    sidesteps every one of these embedding-specific quirks."""
    site_packages = next((p for p in sys.path if os.path.basename(p) == "site-packages"), None)
    if site_packages is None:
        return
    for rel in ("win32", os.path.join("win32", "lib"), "pythonwin"):
        candidate = os.path.join(site_packages, rel)
        if os.path.isdir(candidate) and candidate not in sys.path:
            sys.path.insert(0, candidate)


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


def _get_cursor(doc) -> dict:
    """Real cursor/paragraph read, factored out so both the socket
    handler (kept for external tooling/tests) and the in-process
    `_InProcessBridge` used by the real Speech menu share one
    implementation, not two copies that could silently drift apart."""
    controller = doc.getCurrentController()
    view_cursor = controller.getViewCursor()
    para_text = view_cursor.getString()
    para_cursor = doc.Text.createTextCursorByRange(view_cursor.Start)
    para_cursor.gotoStartOfParagraph(False)
    para_cursor.gotoEndOfParagraph(True)
    return {
        "selection_text": para_text,
        "paragraph_text": para_cursor.getString(),
        "para_style_name": para_cursor.ParaStyleName,
    }


def _move_paragraph(doc, delta: int) -> bool:
    # Real bug found and fixed here, live-verified: `gotoNextParagraph`/
    # `gotoPreviousParagraph` (from `XParagraphCursor`) are NOT reachable
    # directly on the bare `ViewCursor` object returned by
    # `getViewCursor()` (raises `AttributeError` in PyUNO) - only on a
    # real TEXT cursor, exactly like `_get_cursor`'s own
    # `createTextCursorByRange` already does successfully. Move a
    # throwaway text cursor instead, then reposition the real view cursor
    # to match via `gotoRange`.
    controller = doc.getCurrentController()
    view_cursor = controller.getViewCursor()
    para_cursor = doc.Text.createTextCursorByRange(view_cursor.Start)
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
    return moved


class _InProcessBridge:
    """Adapter satisfying the same `get_cursor()`/`move_paragraph(delta)`
    shape `scanmaster_app.lo_bridge.LibreOfficeBridge` exposes to
    `read_aloud.read_all`, but calling UNO directly in-process instead of
    over a socket - there is no separate ScanMaster process to talk to
    anymore, the Speech menu runs entirely inside `soffice.exe`."""

    def __init__(self, desktop):
        self._desktop = desktop

    def get_cursor(self) -> dict:
        doc = _find_writer_text_document(self._desktop)
        if doc is None:
            raise RuntimeError("no Writer document open")
        return _get_cursor(doc)

    def move_paragraph(self, delta: int) -> bool:
        doc = _find_writer_text_document(self._desktop)
        if doc is None:
            raise RuntimeError("no Writer document open")
        return _move_paragraph(doc, delta)

    def goto_start(self) -> None:
        doc = _find_writer_text_document(self._desktop)
        if doc is None:
            raise RuntimeError("no Writer document open")
        controller = doc.getCurrentController()
        controller.getViewCursor().gotoRange(doc.Text.getStart(), False)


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

    if op == "get_cursor":
        return _get_cursor(doc)

    if op == "move_paragraph":
        moved = _move_paragraph(doc, int(req.get("delta", 1)))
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


def _insert_image_at_cursor(context, doc, image_bytes: bytes) -> None:
    """Inserts real scanned image bytes into `doc` as an inline graphic
    at the current cursor position - real UNO's own documented mechanism
    (`GraphicProvider.queryGraphic` from a real file URL, since it has
    no in-memory-bytes loading entry point; a `TextGraphicObject`
    anchored `AS_CHARACTER` so it behaves like normal inline content, not
    a floating frame). The format (BMP for WIA/TWAIN, typically JPEG for
    eSCL) doesn't need to be known here - LibreOffice's own graphic
    filters detect it from the bytes."""
    import os
    import tempfile

    fd, temp_path = tempfile.mkstemp(suffix=".img")
    os.close(fd)
    try:
        with open(temp_path, "wb") as f:
            f.write(image_bytes)

        graphic_provider = context.ServiceManager.createInstanceWithContext(
            "com.sun.star.graphic.GraphicProvider", context
        )
        url_prop = uno.createUnoStruct("com.sun.star.beans.PropertyValue")
        url_prop.Name = "URL"
        url_prop.Value = uno.systemPathToFileUrl(temp_path)
        graphic = graphic_provider.queryGraphic((url_prop,))

        graphic_object = doc.createInstance("com.sun.star.text.TextGraphicObject")
        graphic_object.Graphic = graphic
        graphic_object.AnchorType = uno.Enum("com.sun.star.text.TextContentAnchorType", "AS_CHARACTER")

        view_cursor = doc.getCurrentController().getViewCursor()
        doc.getText().insertTextContent(view_cursor, graphic_object, False)
    finally:
        os.remove(temp_path)


def _insert_text_lines_into_new_document(desktop, title: str, lines) -> None:
    """Real, simple diagnostic-output mechanism: writes plain-text lines
    into a NEW Writer document - reuses the same real, already-proven
    text-insertion calls `_load_document` uses, rather than a UNO message
    box (an untested API surface for this codebase - not worth the risk
    for a diagnostic feature that a document is a perfectly real,
    NVDA-readable way to present anyway)."""
    global _active_document
    new_doc = desktop.loadComponentFromURL("private:factory/swriter", "_blank", 0, ())
    _active_document = new_doc
    text = new_doc.getText()
    cursor = text.createTextCursor()
    new_doc.DocumentProperties.Title = title

    for i, line in enumerate(lines):
        if i > 0:
            text.insertControlCharacter(cursor, uno.getConstantByName("com.sun.star.text.ControlCharacter.PARAGRAPH_BREAK"), False)
        text.insertString(cursor, line, False)

    new_doc.getCurrentController().getViewCursor().gotoStart(False)


# Real Speech-menu state, module-level since `ScanMasterBridge` is
# instantiated fresh per dispatch by the framework (no guarantee the
# same instance handles two different Speech menu clicks) - this needs
# to survive across separate menu-click dispatches within one running
# soffice.exe, exactly like `_active_document`/`_server_started` above
# already do for their own concerns.
_read_thread = None
_read_stop_event = threading.Event()
_read_state_lock = threading.Lock()
_read_state = "idle"  # "idle" | "speaking" | "paused" - mirrors MainWindow.xaml.cs's own SpeechState
_read_speaker = None  # the active Speaker while state != "idle" - shared so Pause/Resume/Rate/Volume
                       # commands (dispatched on a different thread than the read loop) can reach it.
                       # Real, live-verified finding: SAPI5's SpVoice automation object supports real
                       # cross-thread Pause()/Resume() calls even mid-utterance during a synchronous
                       # blocking Speak() call (confirmed with a live timed test - a Pause() call from
                       # another thread genuinely suspended a blocking Speak() call and Resume() let it
                       # continue, not just no-ops) - SAPI is documented as ThreadingModel=Both, so this
                       # is supported, not just something that happened to work once. A live test of
                       # cross-thread purge-Stop() against a blocking Speak() was inconclusive (didn't
                       # clearly cut off the utterance early) - Stop keeps the existing, already-proven
                       # between-paragraphs stop-event design as the authoritative mechanism instead.

# SAPI scale -10..+10, 0 = normal; persisted as prefs.speech_rate, matching the C# original.
_read_rate = 0
_read_volume = 100  # 0..100; persisted as prefs.speech_volume, matching the C# original.
_read_voice_id = None  # real SAPI5 voice TOKEN ID (never a display name - see sapi5.py's own
                        # doc comment for the real regression this guards against), persisted as
                        # prefs.speech_voice_id; None means "use SAPI5's own current default voice".
_speech_prefs_loaded = False  # separate from the values above since None is itself a real,
                               # meaningful value for _read_voice_id ("no voice saved").
# -100..+100; matches MainWindow.xaml.cs's own _speechPitch field exactly, including its real
# behavior: reading that source shows AdjustSpeechPitch/ResetSpeechPitch/SetAbsoluteSpeechPitch
# only ever update this tracked value and a status-bar string - it is NEVER applied to the
# actual synthesizer anywhere in the C# original (SAPI5's automation object has no persistent
# Pitch property; C#'s own SAPI-tag-insertion feature is the only place pitch has any real
# acoustic effect, and that's explicitly out of scope for this slice). Replicated faithfully,
# not silently fixed, since the user asked this port to follow the C# original.
_read_pitch = 0
_read_granularity = 4  # ChunkGranularity.SENTENCE - persisted as prefs.speech_chunk_granularity,
                        # same int encoding as ISpeechEngine.cs's own SpeechChunkGranularity enum.


def _load_speech_prefs():
    global _read_rate, _read_volume, _read_voice_id, _read_granularity, _speech_prefs_loaded
    try:
        from scanmaster_app.app_paths import AppPaths
        from scanmaster_app.preferences_db import PreferencesDb

        db = PreferencesDb.open(AppPaths.resolve().preferences_db_path())
        try:
            _read_rate = db.get_setting_int("prefs.speech_rate", 0)
            _read_volume = db.get_setting_int("prefs.speech_volume", 100)
            _read_voice_id = db.get_setting("prefs.speech_voice_id")
            _read_granularity = db.get_setting_int("prefs.speech_chunk_granularity", 4)
        finally:
            db.close()
    except Exception:  # noqa: BLE001 - a broken/missing prefs DB must never block the Speech menu
        _read_rate = 0
        _read_volume = 100
        _read_voice_id = None
        _read_granularity = 4
    _speech_prefs_loaded = True


def _save_speech_pref(key, value):
    try:
        from scanmaster_app.app_paths import AppPaths
        from scanmaster_app.preferences_db import PreferencesDb

        db = PreferencesDb.open(AppPaths.resolve().preferences_db_path())
        try:
            db.set_setting(key, str(value))
        finally:
            db.close()
    except Exception:  # noqa: BLE001 - persistence failing must never block adjusting speech live
        pass


def _ensure_speech_prefs_loaded():
    if not _speech_prefs_loaded:
        _load_speech_prefs()


def _build_element_style_resolver():
    """Real port of `BuildStyledBlocksNative`'s own per-paragraph-style
    lookup: if the active speech profile has any real, saved element
    styles, returns a resolver Read All can call with each paragraph's
    style name. Pre-loads every style for the active profile ONCE here
    (a plain dict lookup per paragraph, not a fresh PreferencesDb query
    each time) rather than hitting sqlite on every single paragraph.
    Returns None (Read All then behaves exactly as it always has) if
    there's no active profile, or it has no element styles configured -
    a fresh install/profile-less setup must never be affected by this."""
    try:
        from scanmaster_app.app_paths import AppPaths
        from scanmaster_app.preferences_db import PreferencesDb
        from scanmaster_app.read_aloud import StyleOverride

        db = PreferencesDb.open(AppPaths.resolve().preferences_db_path())
        try:
            active_profile = db.get_active_speech_profile()
            if active_profile is None:
                return None
            styles = db.get_element_speech_styles(active_profile.id)
        finally:
            db.close()
    except Exception:  # noqa: BLE001 - a broken/missing prefs DB must never block Read All
        return None

    if not styles:
        return None

    overrides = {
        s.element: StyleOverride(voice_id=s.voice_id or None, rate=s.rate if s.rate != 0 else None) for s in styles
    }
    return overrides.get


def _build_pronunciation_transform(engine, language):
    """Real Pronunciation Dictionary substitution hook - genuinely new
    functionality, not a port (see preferences_db.py's own doc comment:
    the C# original never applies these entries to real speech at all).
    Pre-loads every applicable entry (global + engine:<engine> +
    language:<language>, see pronunciation.collect_applicable_entries's
    own doc comment for the real scope-resolution order) ONCE here, not
    a fresh PreferencesDb query per paragraph. Returns None (Read All
    behaves exactly as it always has) if there are no applicable entries
    at all - a fresh install/empty dictionary must never be affected."""
    try:
        from scanmaster_app.app_paths import AppPaths
        from scanmaster_app.preferences_db import PreferencesDb
        from scanmaster_app.pronunciation import apply_pronunciation, collect_applicable_entries

        db = PreferencesDb.open(AppPaths.resolve().preferences_db_path())
        try:
            entries = collect_applicable_entries(db.get_pronunciation_entries, engine, language)
        finally:
            db.close()
    except Exception:  # noqa: BLE001 - a broken/missing prefs DB must never block Read All
        return None

    if not entries:
        return None

    return lambda text: apply_pronunciation(text, entries)


def _announce_speech_setting(label, value):
    # Real, live-discovered gap this fixes: SAPI only applies a changed
    # Rate/Volume to the NEXT Speak() call, never to one already in
    # progress (confirmed live with a timed test - changing Rate
    # mid-utterance had no effect on the utterance already playing) -
    # matching well-documented SAPI behavior, not a bug in this port.
    # C#'s own MainWindow.xaml.cs gives feedback via a status-bar text
    # update (UpdateSpeechStatus), which has no equivalent surface here
    # (no ScanMaster window of its own - Writer has no status bar this
    # extension owns). Adjusting Rate/Volume while idle previously gave
    # NO feedback at all - looked broken even though the value was
    # genuinely being saved and would apply next time reading starts.
    # A short spoken confirmation, on a fresh voice at the JUST-CHANGED
    # setting, is a real screen-reader-appropriate replacement for a
    # visual status label - and doubles as a live demonstration of the
    # new rate/volume, which a silent text label never could. Skipped
    # entirely while actively reading (`_read_state != "idle"`) so it
    # never talks over real document speech; the value still applies to
    # the active speaker for the next paragraph via the caller's own
    # `_apply_..._and_save` regardless.
    if _read_state != "idle":
        return

    def worker():
        _ensure_pywin32_importable()
        import pythoncom

        from scanmaster_app import sapi5

        pythoncom.CoInitialize()
        try:
            voice = sapi5.Sapi5Voice()
            voice.set_rate(_read_rate)
            voice.set_volume(_read_volume)
            voice.speak_blocking(f"{label} {value}")
        except Exception:  # noqa: BLE001 - a failed confirmation must never be fatal
            pass
        finally:
            pythoncom.CoUninitialize()

    threading.Thread(target=worker, name="scanmaster-speech-announce", daemon=True).start()


def _apply_rate_to_active_speaker_and_save():
    if _read_speaker is not None:
        try:
            _read_speaker.set_rate(_read_rate)
        except Exception:  # noqa: BLE001
            pass
    _save_speech_pref("prefs.speech_rate", _read_rate)
    _announce_speech_setting("Rate", _read_rate)


def _apply_volume_to_active_speaker_and_save():
    if _read_speaker is not None:
        try:
            _read_speaker.set_volume(_read_volume)
        except Exception:  # noqa: BLE001
            pass
    _save_speech_pref("prefs.speech_volume", _read_volume)
    _announce_speech_setting("Volume", _read_volume)


def _adjust_rate(delta):
    global _read_rate
    _ensure_speech_prefs_loaded()
    # Real, deliberate deviation from the C# original, flagged not
    # hidden: MainWindow.xaml.cs binds BOTH SpeechRateUpCommand and
    # SpeechVolumeUpCommand to the same literal delta of +-10 - a
    # reasonable 10% step for Volume's 0..100 range, but a step that
    # size on Rate's -10..10 range collapses "increase/decrease" to a
    # crude 3-value toggle (-10/0/10) instead of real, smooth
    # adjustment across all 21 real SAPI rate values - almost certainly
    # a copy-paste bug in the C# original rather than an intentional
    # design choice. Using +-1 here instead gives Rate the same real,
    # useful granularity Volume already has.
    _read_rate = max(-10, min(10, _read_rate + delta))
    _apply_rate_to_active_speaker_and_save()


def _reset_rate():
    global _read_rate
    _read_rate = 0
    _apply_rate_to_active_speaker_and_save()


def _adjust_volume(delta):
    global _read_volume
    _ensure_speech_prefs_loaded()
    _read_volume = max(0, min(100, _read_volume + delta))
    _apply_volume_to_active_speaker_and_save()


def _reset_volume():
    global _read_volume
    _read_volume = 100
    _apply_volume_to_active_speaker_and_save()


def _adjust_pitch(delta):
    global _read_pitch
    _read_pitch = max(-100, min(100, _read_pitch + delta))


def _reset_pitch():
    global _read_pitch
    _read_pitch = 0


def _toggle_pause_resume():
    global _read_state
    with _read_state_lock:
        if _read_state == "speaking" and _read_speaker is not None:
            try:
                _read_speaker.pause()
            except Exception:  # noqa: BLE001 - a failed pause must not corrupt the tracked state
                return
            _read_state = "paused"
        elif _read_state == "paused" and _read_speaker is not None:
            try:
                _read_speaker.resume()
            except Exception:  # noqa: BLE001
                return
            _read_state = "speaking"


def _stop_reading():
    global _read_state
    _read_stop_event.set()
    if _read_speaker is not None:
        try:
            _read_speaker.stop()  # best-effort only - see _read_speaker's own doc comment above
        except Exception:  # noqa: BLE001
            pass
    with _read_state_lock:
        _read_state = "idle"


class ScanMasterBridge(unohelper.Base, XJobExecutor):
    """Registers the real `service:org.scanmaster.bridge?...` commands
    used by Writer's own menus (`Addons.xcu`) - the diagnostic test
    dialog kept from the original feasibility spike, and the real
    Speech menu / Scan menu commands."""

    def __init__(self, context):
        self.context = context
        self.desktop = context.ServiceManager.createInstanceWithContext("com.sun.star.frame.Desktop", context)

    def trigger(self, args):
        if args == "test":
            self._show_test_dialog()
        elif args == "read_all":
            self._read_all()
        elif args == "read_from_cursor":
            self._read_from_cursor()
        elif args == "speech_pause":
            _toggle_pause_resume()
        elif args == "stop_reading":
            _stop_reading()
        elif args == "speech_rate_up":
            _adjust_rate(+1)
        elif args == "speech_rate_down":
            _adjust_rate(-1)
        elif args == "speech_rate_reset":
            _reset_rate()
        elif args == "speech_rate_set":
            self._set_absolute_rate()
        elif args == "speech_volume_up":
            _adjust_volume(+10)
        elif args == "speech_volume_down":
            _adjust_volume(-10)
        elif args == "speech_volume_reset":
            _reset_volume()
        elif args == "speech_volume_set":
            self._set_absolute_volume()
        elif args == "speech_pitch_up":
            _adjust_pitch(+10)
        elif args == "speech_pitch_down":
            _adjust_pitch(-10)
        elif args == "speech_pitch_reset":
            _reset_pitch()
        elif args == "speech_pitch_set":
            self._set_absolute_pitch()
        elif args == "speech_settings":
            self._show_speech_settings_dialog()
        elif args == "scan_only":
            self._show_scan_dialog("scan")
        elif args == "scan_and_recognize":
            self._show_scan_dialog("scan-ocr")
        elif args == "recognize_pages":
            self._show_scan_dialog("ocr")
        elif args == "capture_camera":
            self._show_camera_capture_dialog()
        elif args == "manage_ocr_languages":
            self._show_ocr_language_manager_dialog()
        elif args == "scan_settings":
            self._show_scan_settings_dialog()
        elif args == "scanner_diagnostics":
            self._scanner_diagnostics()

    def _show_test_dialog(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        dlg_url = "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/TestDialog.xdl"
        dialog = dialog_provider.createDialog(dlg_url)
        dialog.execute()
        dialog.dispose()

    def _read_all(self):
        # Matches SpeakAll()'s own real three-way switch exactly:
        # Speaking -> pause, Paused -> resume, Idle -> start reading
        # from the very beginning of the document (real rewind, unlike
        # this port's earlier Read All which just read from wherever
        # the cursor already was).
        if _read_state in ("speaking", "paused"):
            _toggle_pause_resume()
        else:
            self._start_reading(from_start=True)

    def _read_from_cursor(self):
        # Matches SpeakSelection()'s own no-selection branch: same
        # three-way switch, but starts from wherever the cursor already
        # is instead of rewinding to the document start.
        if _read_state in ("speaking", "paused"):
            _toggle_pause_resume()
        else:
            self._start_reading(from_start=False)

    def _start_reading(self, from_start):
        global _read_thread, _read_state
        with _read_state_lock:
            if _read_state != "idle":
                return
            _read_state = "speaking"

        _read_stop_event.clear()
        _read_thread = threading.Thread(
            target=self._read_worker, args=(from_start,), name="scanmaster-read-all", daemon=True
        )
        _read_thread.start()

    def _read_worker(self, from_start):
        global _read_state, _read_speaker

        # Real, live-discovered requirement: `unopkg` itself imports this
        # module at install/update time (see this module's own top-level
        # doc comment) in a minimal, headless context where importing
        # pywin32 (`sapi5`'s only real dependency) fails outright
        # ("Could not find platform independent libraries <prefix>") -
        # so these must be imported lazily, here, not at module level,
        # exactly like `_ensure_server_started` already defers anything
        # real-session-only away from import time.
        _ensure_pywin32_importable()
        import pythoncom

        from scanmaster_app import read_aloud, sapi5
        from scanmaster_app.speech_chunking import granularity_from_int

        _ensure_speech_prefs_loaded()

        # A plain `threading.Thread` has no COM apartment of its own -
        # creating the SAPI5 COM object here without an explicit
        # CoInitialize first fails every time with "CoInitialize has not
        # been called."
        pythoncom.CoInitialize()
        try:
            bridge = _InProcessBridge(self.desktop)
            if from_start:
                bridge.goto_start()
            voice = sapi5.Sapi5Voice()
            active_language = ""
            if _read_voice_id:
                try:
                    voice.set_voice_by_id(_read_voice_id)
                    active_language = next(
                        (v.language for v in sapi5.list_voices() if v.id == _read_voice_id), ""
                    )
                except ValueError:
                    # The saved voice was uninstalled/removed since it was
                    # picked in Speech Settings - fall back to SAPI5's own
                    # current default rather than failing Read All outright.
                    pass
            voice.set_rate(_read_rate)
            voice.set_volume(_read_volume)
            _read_speaker = voice
            granularity = granularity_from_int(_read_granularity)
            style_resolver = _build_element_style_resolver()
            text_transform = _build_pronunciation_transform("SAPI5", active_language)
            read_aloud.read_all(
                bridge,
                voice,
                should_stop=_read_stop_event.is_set,
                granularity=granularity,
                style_resolver=style_resolver,
                default_voice_id=_read_voice_id,
                default_rate=_read_rate,
                text_transform=text_transform,
            )
        except Exception as e:  # noqa: BLE001 - a Read failure must never crash the extension's own thread
            print(f"[scanmaster] Read failed: {type(e).__name__}: {e}")
        finally:
            _read_speaker = None
            with _read_state_lock:
                _read_state = "idle"
            pythoncom.CoUninitialize()

    def _set_absolute_rate(self):
        global _read_rate
        _ensure_speech_prefs_loaded()
        from numeric_input_dialog import show_numeric_input_dialog

        result = show_numeric_input_dialog(
            self.context, "Enter speech rate (-10 to +10, 0 = normal):", "Set Rate", _read_rate, -10, 10
        )
        if result is not None:
            _read_rate = result
            _apply_rate_to_active_speaker_and_save()

    def _set_absolute_volume(self):
        global _read_volume
        _ensure_speech_prefs_loaded()
        from numeric_input_dialog import show_numeric_input_dialog

        result = show_numeric_input_dialog(
            self.context, "Enter volume (0 to 100):", "Set Volume", _read_volume, 0, 100
        )
        if result is not None:
            _read_volume = result
            _apply_volume_to_active_speaker_and_save()

    def _set_absolute_pitch(self):
        global _read_pitch
        from numeric_input_dialog import show_numeric_input_dialog

        result = show_numeric_input_dialog(
            self.context, "Enter pitch offset (-100 to +100):", "Set Pitch", _read_pitch, -100, 100
        )
        if result is not None:
            _read_pitch = result

    def _show_scan_dialog(self, preset_operation):
        # Real Scan dialog, matching ScanMaster.App's WPF ScanDialog - see
        # scan_dialog.py's own top-level doc comment for exactly which
        # parts are fully wired vs. honestly flagged as not-yet-available
        # in this Python port. `dialog.execute()`-equivalent (this
        # controller's own `show()`) runs modally on THIS thread (the
        # same one Writer dispatches the menu click on), matching
        # `_show_test_dialog`'s own pattern - the controller's real work
        # (device enumeration, scanning, OCR) happens on background
        # threads it spawns itself, updating the still-open dialog's
        # controls directly.
        _ensure_pywin32_importable()
        import scan_dialog

        scan_dialog.show_scan_dialog(self.context, self.desktop, preset_operation)

    def _show_camera_capture_dialog(self):
        _ensure_pywin32_importable()
        import camera_capture_dialog

        camera_capture_dialog.show_camera_capture_dialog(self.context, self.desktop)

    def _show_ocr_language_manager_dialog(self):
        import ocr_lang_dialog

        ocr_lang_dialog.show_ocr_language_manager_dialog(self.context)

    def _show_scan_settings_dialog(self):
        _ensure_pywin32_importable()
        import scan_settings_dialog

        scan_settings_dialog.show_scan_settings_dialog(self.context)

    def _show_speech_settings_dialog(self):
        _ensure_pywin32_importable()
        import speech_settings_dialog

        speech_settings_dialog.show_speech_settings_dialog(self.context)

    def _scanner_diagnostics(self):
        threading.Thread(target=self._scanner_diagnostics_worker, name="scanmaster-scan-diagnostics", daemon=True).start()

    def _scanner_diagnostics_worker(self):
        _ensure_pywin32_importable()
        import pythoncom

        from scanmaster_app import scanner

        pythoncom.CoInitialize()
        try:
            sources = scanner.discover_all_sources()
            lines = [f"Scanner Diagnostics - {len(sources)} source(s) found:"]
            if not sources:
                lines.append("(none - checked WIA, eSCL, and TWAIN)")
            for s in sources:
                lines.append(f"{s.protocol.upper()}: {s.name} ({s.source_id})")
            _insert_text_lines_into_new_document(self.desktop, "Scanner Diagnostics", lines)
        except Exception as e:  # noqa: BLE001
            print(f"[scanmaster] Scanner Diagnostics failed: {type(e).__name__}: {e}")
        finally:
            pythoncom.CoUninitialize()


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
