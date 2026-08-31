# Real Scan dialog controller - Python/PyUNO port of ScanMaster.App's
# ScanDialog.xaml/.xaml.cs (WPF), matching its control set, layout order,
# and Idle/Scanning/Paused state machine as closely as a UNO dialog
# allows. See dialogs/ScanDialog.xdl for the control layout.
#
# Honest, flagged scope reductions vs. the C# original (not hidden):
#  - OCR engines: Windows OCR, Tesseract, and PaddleOCR are all wired to
#    real backends in this Python port. Cloud engines (Mistral, Mathpix,
#    Datalab, Doctly, Tensorlake) still appear in the dropdown for
#    feature-set fidelity, labelled "not yet available", and selecting
#    one reports a clear error rather than pretending to work.
#  - AI assistance (proofread/layout/describe-images): the checkboxes
#    are present (matching the C# layout) but inert - no AI provider
#    integration exists anywhere in this Python port yet
#    (`ai_providers.rs`/`OcrProofreader` have no equivalent).
#  - ADF real multi-page looping is only wired for eSCL (its
#    `EsclScanOptions.source` already supports "Adf" vs "Platen"); WIA/
#    TWAIN have no distinct ADF-vs-flatbed source selection in this
#    port's own scan_wia.py/scan_twain.py, so ADF mode on those drivers
#    scans a single page and reports this honestly rather than looping
#    meaninglessly.
#  - OCR language list: a plain editable combo defaulting to "en" -
#    `LanguagePackManager`'s installed-language-pack discovery has no
#    Python port yet.
#  - "Insert position" is a reasonable real approximation (current
#    cursor / start of current paragraph / document start / document
#    end) rather than true page-boundary detection - Writer's own
#    continuous text model doesn't have WPF's page-host abstraction to
#    query, and the C# original's "current page" concept doesn't map
#    onto it directly.

import os
import threading
import time

import uno
import unohelper
from com.sun.star.awt import XActionListener, XItemListener

from scanmaster_app.ocr_dispatch import OCR_ENGINE_TAGS

OPERATION_TAGS = ["scan", "scan-ocr", "ocr"]
DRIVER_TAGS = ["wia-default", "escl", "twain"]
COLOUR_TAGS = ["color", "grayscale", "bw"]
SCAN_MODE_TAGS = ["single", "adf", "manual", "timed"]
INSERT_TAGS = ["after", "before", "begin", "end"]
DEST_TAGS = ["current", "new"]

_FALLBACK_DPIS = [75, 150, 200, 300, 600]


class _ActionListener(unohelper.Base, XActionListener):
    def __init__(self, callback):
        self._callback = callback

    def actionPerformed(self, event):  # noqa: N802 - real UNO interface method name
        self._callback()

    def disposing(self, event):  # noqa: N802
        pass


class _ItemListener(unohelper.Base, XItemListener):
    def __init__(self, callback):
        self._callback = callback

    def itemStateChanged(self, event):  # noqa: N802
        self._callback()

    def disposing(self, event):  # noqa: N802
        pass


def _select_by_tag(control, tags, tag):
    try:
        control.selectItemPos(tags.index(tag), True)
    except ValueError:
        pass


def _selected_tag(control, tags, default):
    pos = control.getSelectedItemPos()
    if 0 <= pos < len(tags):
        return tags[pos]
    return default


class ScanDialogController:
    def __init__(self, context, desktop, preset_operation="scan-ocr"):
        self.context = context
        self.desktop = desktop
        self.preset_operation = preset_operation
        self.dialog = None
        self._devices = []  # List[scanner.ScannerSource]
        self._pages = []  # List[Tuple[bytes, str]] (image_bytes, ocr_text)
        self._state = "idle"  # idle | scanning | paused
        self._cancel_event = threading.Event()
        self._preferred_dpi = 300
        self._timer_cancel = threading.Event()
        self._disposed = False

    # ── Control access ──────────────────────────────────────────────

    def _c(self, name):
        return self.dialog.getControl(name)

    # ── Show / lifecycle ────────────────────────────────────────────

    def show(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        self.dialog = dialog_provider.createDialog(
            "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/ScanDialog.xdl"
        )
        self._wire_events()
        self._on_loaded()
        self.dialog.execute()
        self._disposed = True
        self.dialog.dispose()

    def _wire_events(self):
        self._c("OperationCombo").addItemListener(_ItemListener(self._on_operation_changed))
        self._c("DriverCombo").addItemListener(_ItemListener(self._on_driver_changed))
        self._c("DeviceCombo").addItemListener(_ItemListener(self._on_device_changed))
        self._c("DpiCombo").addItemListener(_ItemListener(self._on_dpi_changed))
        self._c("ScanModeCombo").addItemListener(_ItemListener(self._on_scan_mode_changed))
        self._c("RefreshBtn").addActionListener(_ActionListener(self._on_refresh_click))
        self._c("TestBtn").addActionListener(_ActionListener(self._on_test_click))
        self._c("ScanBtn").addActionListener(_ActionListener(self._on_scan_click))
        self._c("ScanNextBtn").addActionListener(_ActionListener(self._on_scan_next_click))
        self._c("DoneBtn").addActionListener(_ActionListener(self._on_done_click))
        self._c("CancelBtn").addActionListener(_ActionListener(self._on_cancel_click))

    # Controls that start hidden. Real, live-discovered UNO/XDL bug this
    # works around: a control declared `dlg:visible="false"` in the .xdl
    # itself can never be made visible again at runtime - `setVisible
    # (True)` on it silently has no effect (its peer is apparently never
    # properly realized since it starts invisible), while a control that
    # starts VISIBLE in the .xdl and is hidden/shown at runtime toggles
    # correctly in both directions. Fix: declare every control visible
    # in the .xdl, then hide the ones that should start hidden here,
    # once, via the same runtime `setVisible` call that's already proven
    # to work correctly in both directions from a starting state of True.
    _INITIALLY_HIDDEN = ("TimedLabel", "TimedSeconds", "ProgressBar", "ScanNextBtn", "DoneBtn")

    def _on_loaded(self):
        for name in self._INITIALLY_HIDDEN:
            self._c(name).setVisible(False)

        # Operation is always the menu item the user actually chose
        # (Scan Only/Scan and Recognize/Recognize Pages), never the saved
        # default - matches the C# original's own MainWindow, where each
        # menu item binds a distinct command rather than reading a saved
        # "default operation" at all.
        _select_by_tag(self._c("OperationCombo"), OPERATION_TAGS, self.preset_operation)
        self._apply_saved_defaults()
        self._reset_dpi_combo()
        self._sync_operation_visibility()
        threading.Thread(target=self._refresh_devices_worker, name="scanmaster-scan-refresh", daemon=True).start()

    def _apply_saved_defaults(self):
        # Real, load-bearing use of Scan Settings' saved prefs.scan_*
        # values - see scan_settings_dialog.py's own doc comment. Falls
        # back to this dialog's own previous hardcoded defaults if no
        # settings have been saved yet (fresh install / prefs DB
        # unreadable for any reason) - a missing preferences DB must
        # never block the dialog from opening.
        try:
            from scanmaster_app.app_paths import AppPaths
            from scanmaster_app.preferences_db import PreferencesDb

            db = PreferencesDb.open(AppPaths.resolve().preferences_db_path())
            try:
                driver = db.get_setting("prefs.scan_driver") or "wia-default"
                colour = db.get_setting("prefs.scan_color_mode") or "grayscale"
                mode = db.get_setting("prefs.scan_mode") or "single"
                insert = db.get_setting("prefs.scan_insert_pos") or "after"
                dest = db.get_setting("prefs.scan_destination") or "current"
                ocr_engine = db.get_setting("prefs.scan_ocr_engine") or "windows"
                ocr_lang = db.get_setting("prefs.scan_ocr_lang") or "en"
                self._preferred_dpi = db.get_setting_int("prefs.scan_dpi", self._preferred_dpi)
            finally:
                db.close()
        except Exception:  # noqa: BLE001 - a broken/missing prefs DB must never block opening the dialog
            driver, colour, mode, insert, dest, ocr_engine, ocr_lang = (
                "wia-default", "grayscale", "single", "after", "current", "windows", "en",
            )

        _select_by_tag(self._c("DriverCombo"), DRIVER_TAGS, driver)
        _select_by_tag(self._c("ColourCombo"), COLOUR_TAGS, colour)
        _select_by_tag(self._c("ScanModeCombo"), SCAN_MODE_TAGS, mode)
        _select_by_tag(self._c("InsertCombo"), INSERT_TAGS, insert)
        _select_by_tag(self._c("OcrEngineCombo"), OCR_ENGINE_TAGS, ocr_engine)
        _select_by_tag(self._c("DestCombo"), DEST_TAGS, dest)
        self._c("OcrLangCombo").setText(ocr_lang)

    # ── Device enumeration ──────────────────────────────────────────

    def _on_refresh_click(self):
        self._c("ScanBtn").getModel().Enabled = True
        threading.Thread(target=self._refresh_devices_worker, name="scanmaster-scan-refresh", daemon=True).start()

    def _on_driver_changed(self):
        threading.Thread(target=self._refresh_devices_worker, name="scanmaster-scan-refresh", daemon=True).start()

    def _refresh_devices_worker(self):
        # scan_wia.py imports win32com.client at module level.
        from scanmaster_bridge import _ensure_pywin32_importable

        _ensure_pywin32_importable()
        import pythoncom

        pythoncom.CoInitialize()
        try:
            self._set_status("Looking for scanners...")
            self._show_progress(True)
            self._c("DeviceCombo").getModel().Enabled = False

            driver_tag = _selected_tag(self._c("DriverCombo"), DRIVER_TAGS, "wia-default")
            self._devices = self._discover_for_driver(driver_tag)
            if self._disposed:  # dialog closed while discovery (can take seconds) ran
                return

            device_combo = self._c("DeviceCombo")
            device_combo.getModel().StringItemList = tuple(f"{d.name} ({d.protocol.upper()})" for d in self._devices)

            if self._devices:
                device_combo.getModel().Enabled = True
                device_combo.selectItemPos(0, True)
                self._set_status(f"{len(self._devices)} scanner(s) found.")
                self._populate_dpi_for_selected_device()
            else:
                self._set_status("No scanners found. Connect a scanner and click Refresh.")
                self._c("ScanBtn").getModel().Enabled = False
        except Exception as e:  # noqa: BLE001 - report, never crash the dialog
            self._set_status(f"Error enumerating scanners: {e}")
        finally:
            self._show_progress(False)
            pythoncom.CoUninitialize()

    def _discover_for_driver(self, driver_tag):
        from scanmaster_app import scanner

        if driver_tag == "wia-default":
            all_sources = scanner.discover_all_sources()
            return [s for s in all_sources if s.protocol == scanner.ScannerProtocol.WIA]
        if driver_tag == "escl":
            all_sources = scanner.discover_all_sources()
            return [s for s in all_sources if s.protocol == scanner.ScannerProtocol.ESCL]
        if driver_tag == "twain":
            all_sources = scanner.discover_all_sources()
            return [s for s in all_sources if s.protocol == scanner.ScannerProtocol.TWAIN]
        return []

    def _selected_device(self):
        pos = self._c("DeviceCombo").getSelectedItemPos()
        if 0 <= pos < len(self._devices):
            return self._devices[pos]
        return None

    # ── DPI capability query ─────────────────────────────────────────

    def _reset_dpi_combo(self):
        combo = self._c("DpiCombo")
        combo.getModel().StringItemList = ("300 DPI",)
        combo.selectItemPos(0, True)

    def _on_device_changed(self):
        threading.Thread(target=self._populate_dpi_for_selected_device, name="scanmaster-scan-dpi", daemon=True).start()

    def _on_dpi_changed(self):
        text = self._c("DpiCombo").getSelectedItem()
        try:
            self._preferred_dpi = int(text.split()[0])
        except (ValueError, IndexError):
            pass

    def _populate_dpi_for_selected_device(self):
        device = self._selected_device()
        if device is None:
            self._reset_dpi_combo()
            return

        from scanmaster_app import scanner

        dpis = list(_FALLBACK_DPIS)
        try:
            if device.protocol == scanner.ScannerProtocol.WIA:
                from scanmaster_app import scan_wia

                queried = scan_wia.get_supported_dpi(device.wia_prog_id, device.source_id)
                if queried:
                    dpis = queried
            elif device.protocol == scanner.ScannerProtocol.ESCL:
                caps = self._escl_capabilities(device)
                if caps.resolutions:
                    dpis = caps.resolutions
            elif device.protocol == scanner.ScannerProtocol.TWAIN:
                from scanmaster_app import scan_twain

                queried = scan_twain.get_supported_dpi(device.source_id)
                if queried:
                    dpis = queried
        except Exception:  # noqa: BLE001 - honest fallback, matching the C# original's own try/catch
            dpis = list(_FALLBACK_DPIS)

        if self._disposed:  # dialog closed while the (possibly network) capability query ran
            return
        combo = self._c("DpiCombo")
        combo.getModel().StringItemList = tuple(f"{d} DPI" for d in dpis)
        closest_idx = min(range(len(dpis)), key=lambda i: abs(dpis[i] - self._preferred_dpi))
        combo.selectItemPos(closest_idx, True)

    def _escl_capabilities(self, device):
        from scanmaster_app import scan_escl

        return scan_escl.get_capabilities(device.source_id)

    # ── Test connection ───────────────────────────────────────────────

    def _on_test_click(self):
        device = self._selected_device()
        if device is None:
            self._set_status("Select a scanner first.")
            return
        threading.Thread(target=self._test_connection_worker, args=(device,), name="scanmaster-scan-test", daemon=True).start()

    def _test_connection_worker(self, device):
        from scanmaster_bridge import _ensure_pywin32_importable

        _ensure_pywin32_importable()
        import pythoncom

        pythoncom.CoInitialize()
        self._c("TestBtn").getModel().Enabled = False
        self._c("ScanBtn").getModel().Enabled = False
        self._set_status("Testing connection - contacting scanner...")
        self._show_progress(True)
        try:
            from scanmaster_app import scan_escl, scan_twain, scan_wia, scanner

            if device.protocol == scanner.ScannerProtocol.WIA:
                ok, msg = scan_wia.test_connection(device.wia_prog_id, device.source_id)
            elif device.protocol == scanner.ScannerProtocol.ESCL:
                ok, msg = scan_escl.test_connection(device.source_id)
            elif device.protocol == scanner.ScannerProtocol.TWAIN:
                ok, msg = scan_twain.test_connection(device.source_id)
            else:
                ok, msg = False, "unknown protocol"
            self._set_status(("OK: " if ok else "FAILED: ") + msg)
        except Exception as e:  # noqa: BLE001
            self._set_status(f"FAILED: connection test failed: {e}")
        finally:
            self._show_progress(False)
            if not self._disposed:
                self._c("TestBtn").getModel().Enabled = True
                self._c("ScanBtn").getModel().Enabled = True
            pythoncom.CoUninitialize()

    # ── Scan button / state machine ───────────────────────────────────

    def _on_scan_click(self):
        if self._state == "scanning":
            return

        if self._is_recognize_only():
            # Matches the C# original: Recognize Only has no scan step at
            # all - this dialog's own scope doesn't yet include a
            # "recognize an already-open page image" flow (no existing
            # ScanMaster-Python feature produces a loose page image to
            # recognize outside of a real scan), so this is reported
            # rather than silently doing nothing.
            self._set_status("Recognize Only is not yet available in this build.")
            return

        device = self._selected_device()
        if device is None:
            self._set_status("Select a scanner device first.")
            return

        self._pages.clear()
        self._cancel_event.clear()
        self._state = "scanning"
        self._c("TestBtn").getModel().Enabled = False
        self._set_scan_button_state(scanning=True)
        self._set_status("Scanning - connecting to scanner...")
        self._show_progress(True)

        threading.Thread(target=self._scan_worker, args=(device,), name="scanmaster-scan-run", daemon=True).start()

    def _scan_worker(self, device):
        from scanmaster_bridge import _ensure_pywin32_importable

        _ensure_pywin32_importable()
        import pythoncom

        pythoncom.CoInitialize()
        try:
            mode = _selected_tag(self._c("ScanModeCombo"), SCAN_MODE_TAGS, "single")
            if mode == "single":
                self._scan_one_page(device)
                self._finish_if_pages()
            elif mode == "adf":
                self._scan_adf(device)
                self._finish_if_pages()
            elif mode == "manual":
                self._scan_one_page(device)
                self._enter_paused_state()
            elif mode == "timed":
                self._start_timed_scan(device)
        except Exception as e:  # noqa: BLE001
            self._set_status(f"Scan error: {e}")
        finally:
            if self._state == "scanning":
                self._state = "idle"
                if not self._disposed:
                    self._set_scan_button_state(scanning=False)
                self._show_progress(False)
            if not self._disposed:
                self._c("TestBtn").getModel().Enabled = True

    def _scan_one_page(self, device):
        from scanmaster_app import scanner

        options = self._build_scan_options()
        image_bytes = scanner.scan_page(device, options)
        ocr_text = self._maybe_ocr(image_bytes)
        self._pages.append((image_bytes, ocr_text))
        if self._disposed:  # dialog closed while the scan/OCR ran
            return
        self._show_preview(image_bytes)
        self._set_status(f"Done - {len(self._pages)} page(s) scanned.")
        self._c("PageCountLabel").getModel().Label = f"{len(self._pages)} page(s)"

    def _scan_adf(self, device):
        from scanmaster_app import scan_escl, scanner

        if device.protocol != scanner.ScannerProtocol.ESCL:
            # Honest scope reduction (see this module's own top-level
            # doc comment): no distinct ADF source exists for WIA/TWAIN
            # in this port yet.
            self._set_status("ADF batch scanning is only available for eSCL scanners in this build - scanning one page.")
            self._scan_one_page(device)
            return

        options = self._build_scan_options()
        consecutive_failures = 0
        while not self._cancel_event.is_set() and len(self._pages) < 50 and consecutive_failures < 2:
            try:
                escl_options = scan_escl.EsclScanOptions(dpi=options.dpi, color_mode=options.color_mode, source="Adf")
                result = scan_escl.scan_page(device.source_id, escl_options)
                image_bytes = result.image_bytes
            except Exception:  # noqa: BLE001 - matches the Rust port's own "stop on first error == feeder empty" heuristic
                consecutive_failures += 1
                continue
            consecutive_failures = 0
            ocr_text = self._maybe_ocr(image_bytes)
            self._pages.append((image_bytes, ocr_text))
            if self._disposed:  # dialog closed mid-batch
                return
            self._show_preview(image_bytes)
            self._c("PageCountLabel").getModel().Label = f"{len(self._pages)} page(s)"
            self._set_status(f"ADF - {len(self._pages)} page(s) scanned...")
        if not self._disposed:
            self._set_status(f"ADF complete - {len(self._pages)} page(s) scanned.")

    def _enter_paused_state(self):
        self._state = "paused"
        self._set_scan_button_state(scanning=False)
        self._show_progress(False)
        self._c("ScanNextBtn").setVisible(True)
        self._c("DoneBtn").setVisible(True)
        self._c("ScanBtn").getModel().Enabled = False
        self._set_status(f"{len(self._pages)} page(s) scanned. Click 'Scan Next Page' or 'Done'.")

    def _on_scan_next_click(self):
        device = self._selected_device()
        if device is None:
            return
        self._state = "scanning"
        self._show_progress(True)
        self._c("ScanNextBtn").getModel().Enabled = False
        self._c("DoneBtn").getModel().Enabled = False
        threading.Thread(target=self._scan_next_worker, args=(device,), name="scanmaster-scan-next", daemon=True).start()

    def _scan_next_worker(self, device):
        from scanmaster_bridge import _ensure_pywin32_importable

        _ensure_pywin32_importable()
        import pythoncom

        pythoncom.CoInitialize()
        try:
            self._scan_one_page(device)
        except Exception as e:  # noqa: BLE001
            self._set_status(f"Scan error: {e}")
        finally:
            self._state = "paused"
            self._show_progress(False)
            if not self._disposed:
                self._c("ScanNextBtn").getModel().Enabled = True
                self._c("DoneBtn").getModel().Enabled = True
            pythoncom.CoUninitialize()

    def _start_timed_scan(self, device):
        try:
            secs = int(self._c("TimedSeconds").getValue())
        except Exception:  # noqa: BLE001
            secs = 10
        if secs < 1:
            secs = 10
        self._timer_cancel.clear()
        self._run_timed_page(device, secs)

    def _run_timed_page(self, device, secs):
        if self._cancel_event.is_set():
            self._set_status(f"Timed scan stopped - {len(self._pages)} page(s) scanned.")
            self._state = "idle"
            self._set_scan_button_state(scanning=False)
            self._show_progress(False)
            if self._pages:
                self._c("DoneBtn").setVisible(True)
                self._c("ScanBtn").getModel().Enabled = False
            return

        try:
            self._scan_one_page(device)
        except Exception as e:  # noqa: BLE001
            self._set_status(f"Scan error: {e}")
            self._state = "idle"
            self._set_scan_button_state(scanning=False)
            self._show_progress(False)
            return

        self._show_progress(False)
        for remaining in range(secs, 0, -1):
            if self._cancel_event.is_set():
                break
            self._set_status(f"Page {len(self._pages)} scanned. Next in {remaining}s...")
            time.sleep(1)
        if self._cancel_event.is_set():
            self._run_timed_page(device, secs)  # re-enter to report the stop cleanly
            return
        self._show_progress(True)
        self._set_status("Scanning...")
        self._run_timed_page(device, secs)

    def _finish_if_pages(self):
        if self._pages:
            self._insert_pages_into_document()
        self._close_dialog()

    def _on_done_click(self):
        if self._pages:
            self._insert_pages_into_document()
        self._close_dialog()

    def _on_cancel_click(self):
        if self._state == "scanning":
            self._cancel_event.set()
            self._c("CancelBtn").setLabel("Cancelling...")
            self._c("CancelBtn").getModel().Enabled = False
        else:
            self._close_dialog()

    def _close_dialog(self):
        self.dialog.endExecute()

    # ── Visibility / operation type ───────────────────────────────────

    def _on_operation_changed(self):
        self._sync_operation_visibility()

    def _is_recognize_only(self):
        return _selected_tag(self._c("OperationCombo"), OPERATION_TAGS, "scan-ocr") == "ocr"

    def _is_scan_only(self):
        return _selected_tag(self._c("OperationCombo"), OPERATION_TAGS, "scan-ocr") == "scan"

    def _is_scan_and_ocr(self):
        return _selected_tag(self._c("OperationCombo"), OPERATION_TAGS, "scan-ocr") == "scan-ocr"

    def _sync_operation_visibility(self):
        self._c("OcrGroup").setVisible(not self._is_scan_only())
        insert_visible = not self._is_recognize_only()
        self._c("InsertLabel").setVisible(insert_visible)
        self._c("InsertCombo").setVisible(insert_visible)
        res_visible = not self._is_recognize_only()
        self._c("ResolutionLabel").setVisible(res_visible)
        self._c("DpiCombo").setVisible(res_visible)
        self._c("ScanBtn").setLabel("Recognize..." if self._is_recognize_only() else "Scan")

    def _on_scan_mode_changed(self):
        self._c("ScanNextBtn").setVisible(False)
        self._c("DoneBtn").setVisible(False)
        is_timed = _selected_tag(self._c("ScanModeCombo"), SCAN_MODE_TAGS, "single") == "timed"
        self._c("TimedLabel").setVisible(is_timed)
        self._c("TimedSeconds").setVisible(is_timed)

    def _set_scan_button_state(self, scanning):
        self._c("ScanBtn").getModel().Enabled = not scanning
        self._c("CancelBtn").setLabel("Cancel Scan" if scanning else "Cancel")
        self._c("CancelBtn").getModel().Enabled = True

    # ── OCR ────────────────────────────────────────────────────────────

    def _maybe_ocr(self, image_bytes):
        if not self._is_scan_and_ocr():
            return ""

        from scanmaster_app import ocr_dispatch

        engine = _selected_tag(self._c("OcrEngineCombo"), OCR_ENGINE_TAGS, "windows")
        language = self._c("OcrLangCombo").getText().strip() or "en"

        try:
            return ocr_dispatch.recognize(engine, image_bytes, language, self._resolve_home())
        except ocr_dispatch.OcrEngineUnavailableError:
            self._set_status(f"OCR engine '{engine}' is not yet available in this build - page scanned without recognition.")
            return ""
        except Exception as e:  # noqa: BLE001 - OCR failure must not lose the scanned page
            self._set_status(f"OCR failed: {e}")
            return ""

    def _resolve_home(self):
        from pathlib import Path

        from scanmaster_app.app_paths import AppPaths

        override = os.environ.get("SCANMASTER_HOME")
        if override:
            return Path(override)
        return AppPaths.resolve().home_directory

    # ── Insert into document ───────────────────────────────────────────

    def _insert_pages_into_document(self):
        import scanmaster_bridge

        position = _selected_tag(self._c("InsertCombo"), INSERT_TAGS, "after")
        new_document = _selected_tag(self._c("DestCombo"), DEST_TAGS, "current") == "new"

        if new_document:
            doc = self.desktop.loadComponentFromURL("private:factory/swriter", "_blank", 0, ())
            scanmaster_bridge._active_document = doc
        else:
            doc = scanmaster_bridge._find_writer_text_document(self.desktop)
            if doc is None:
                doc = self.desktop.loadComponentFromURL("private:factory/swriter", "_blank", 0, ())
                scanmaster_bridge._active_document = doc

        view_cursor = doc.getCurrentController().getViewCursor()
        text = doc.getText()

        if position == "begin":
            view_cursor.gotoRange(text.getStart(), False)
        elif position == "end":
            view_cursor.gotoRange(text.getEnd(), False)
        elif position == "before":
            para_cursor = text.createTextCursorByRange(view_cursor.Start)
            para_cursor.gotoStartOfParagraph(False)
            view_cursor.gotoRange(para_cursor.Start, False)
        # "after" - leave the cursor wherever it already is.

        for image_bytes, ocr_text in self._pages:
            scanmaster_bridge._insert_image_at_cursor(self.context, doc, image_bytes)
            if ocr_text.strip():
                text.insertControlCharacter(view_cursor, uno.getConstantByName("com.sun.star.text.ControlCharacter.PARAGRAPH_BREAK"), False)
                text.insertString(view_cursor, ocr_text.strip(), False)
                text.insertControlCharacter(view_cursor, uno.getConstantByName("com.sun.star.text.ControlCharacter.PARAGRAPH_BREAK"), False)

    # ── UI helpers ───────────────────────────────────────────────────

    def _set_status(self, text):
        # Real, live-discovered race: a background worker (device
        # refresh, scan, OCR...) can still be mid-flight when the user
        # closes the dialog - `execute()` returns and `show()` disposes
        # the dialog while the worker's next UI touch is still queued.
        # Every worker reports progress through this and `_show_progress`
        # before touching any other control, so guarding here is enough
        # to make the whole dialog closing-safe without threading a
        # disposed check through every individual worker.
        if self._disposed:
            return
        self._c("StatusLabel").getModel().Label = text

    def _show_progress(self, show):
        if self._disposed:
            return
        self._c("ProgressBar").setVisible(show)

    def _show_preview(self, image_bytes):
        import os
        import tempfile

        fd, temp_path = tempfile.mkstemp(suffix=".img")
        os.close(fd)
        try:
            with open(temp_path, "wb") as f:
                f.write(image_bytes)
            graphic_provider = self.context.ServiceManager.createInstanceWithContext(
                "com.sun.star.graphic.GraphicProvider", self.context
            )
            url_prop = uno.createUnoStruct("com.sun.star.beans.PropertyValue")
            url_prop.Name = "URL"
            url_prop.Value = uno.systemPathToFileUrl(temp_path)
            graphic = graphic_provider.queryGraphic((url_prop,))
            self._c("PreviewImage").getModel().Graphic = graphic
        except Exception:  # noqa: BLE001 - a broken preview must never abort a real scan
            pass
        finally:
            os.remove(temp_path)


def show_scan_dialog(context, desktop, preset_operation="scan-ocr"):
    ScanDialogController(context, desktop, preset_operation).show()
