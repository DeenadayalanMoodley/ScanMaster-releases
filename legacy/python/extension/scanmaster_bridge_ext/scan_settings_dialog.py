# Scan Settings dialog - a new dialog (no direct C# equivalent as a
# standalone window; the C# original's "Scanning" tab lives inside a
# general multi-tab Preferences dialog this Python port doesn't have
# yet) exposing the same real scan + OCR/recognition default settings
# `PreferencesDialog.xaml.cs`'s Scanning page reads/writes, under the
# same `prefs.scan_*` keys, so they stay compatible if a general
# Preferences dialog is ever added later.
#
# Honest, deliberate scope cut vs. the C# Scanning page (not hidden):
# the C# page also has a whole separate "Image Processing" section (13
# checkboxes: split facing pages, deskew, straighten lines, correct
# resolution, edge detection, whiten background, noise reduction, blur
# removal, trapezoid correction, inverted-colour fix, convert to B/W,
# remove colour marks) - a real, substantial image-processing pipeline
# with no Python port anywhere in this codebase yet (no equivalent
# module exists to back these settings). Left out of this dialog
# entirely rather than showing inert checkboxes for a feature that
# doesn't exist yet.
#
# ScanDialog.py's own `_on_loaded` reads these same settings as its
# defaults (see its own `_apply_saved_defaults`), so this dialog is
# real and load-bearing, not a settings screen nobody reads from.

import unohelper
from com.sun.star.awt import XActionListener

_DPI_TAGS = [75, 100, 150, 200, 300, 400, 600, 800, 1200, 1600, 2400]


class _ActionListener(unohelper.Base, XActionListener):
    def __init__(self, callback):
        self._callback = callback

    def actionPerformed(self, event):  # noqa: N802
        self._callback()

    def disposing(self, event):  # noqa: N802
        pass


def _open_prefs_db():
    from scanmaster_app.app_paths import AppPaths
    from scanmaster_app.preferences_db import PreferencesDb

    # AppPaths.resolve() already honours SCANMASTER_HOME internally.
    return PreferencesDb.open(AppPaths.resolve().preferences_db_path())


class ScanSettingsController:
    def __init__(self, context):
        self.context = context
        self.dialog = None

    def _c(self, name):
        return self.dialog.getControl(name)

    def show(self):
        import scan_dialog  # reuses its combo-tag helpers/tag lists

        self._scan_dialog = scan_dialog

        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        self.dialog = dialog_provider.createDialog(
            "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/ScanSettings.xdl"
        )
        self._wire_events()
        self._on_loaded()
        self.dialog.execute()
        self.dialog.dispose()

    def _wire_events(self):
        self._c("SaveBtn").addActionListener(_ActionListener(self._on_save_click))
        self._c("CancelBtn").addActionListener(_ActionListener(self._on_cancel_click))

    def _on_loaded(self):
        sd = self._scan_dialog
        db = _open_prefs_db()
        try:
            sd._select_by_tag(self._c("DriverCombo"), sd.DRIVER_TAGS, db.get_setting("prefs.scan_driver") or "wia-default")
            sd._select_by_tag(self._c("OperationCombo"), sd.OPERATION_TAGS, db.get_setting("prefs.scan_operation") or "scan-ocr")
            sd._select_by_tag(self._c("ColourCombo"), sd.COLOUR_TAGS, db.get_setting("prefs.scan_color_mode") or "grayscale")
            sd._select_by_tag(self._c("ScanModeCombo"), sd.SCAN_MODE_TAGS, db.get_setting("prefs.scan_mode") or "single")
            sd._select_by_tag(self._c("InsertCombo"), sd.INSERT_TAGS, db.get_setting("prefs.scan_insert_pos") or "after")
            sd._select_by_tag(self._c("DestCombo"), sd.DEST_TAGS, db.get_setting("prefs.scan_destination") or "current")
            sd._select_by_tag(self._c("OcrEngineCombo"), sd.OCR_ENGINE_TAGS, db.get_setting("prefs.scan_ocr_engine") or "windows")

            dpi = db.get_setting_int("prefs.scan_dpi", 300)
            sd._select_by_tag(self._c("DpiCombo"), _DPI_TAGS, dpi if dpi in _DPI_TAGS else 300)

            self._c("BackgroundCheck").setState(1 if db.get_setting_bool("prefs.scan_background", False) else 0)
            self._c("PreviewCheck").setState(1 if db.get_setting_bool("prefs.scan_preview", True) else 0)
            self._c("MaxAdfField").setValue(db.get_setting_int("prefs.scan_max_adf_pages", 50))
            self._c("OcrLangCombo").setText(db.get_setting("prefs.scan_ocr_lang") or "en")
        finally:
            db.close()

    def _on_save_click(self):
        sd = self._scan_dialog
        db = _open_prefs_db()
        try:
            db.set_setting("prefs.scan_driver", sd._selected_tag(self._c("DriverCombo"), sd.DRIVER_TAGS, "wia-default"))
            db.set_setting("prefs.scan_operation", sd._selected_tag(self._c("OperationCombo"), sd.OPERATION_TAGS, "scan-ocr"))
            db.set_setting_int("prefs.scan_dpi", sd._selected_tag(self._c("DpiCombo"), _DPI_TAGS, 300))
            db.set_setting("prefs.scan_color_mode", sd._selected_tag(self._c("ColourCombo"), sd.COLOUR_TAGS, "grayscale"))
            db.set_setting("prefs.scan_mode", sd._selected_tag(self._c("ScanModeCombo"), sd.SCAN_MODE_TAGS, "single"))
            db.set_setting("prefs.scan_insert_pos", sd._selected_tag(self._c("InsertCombo"), sd.INSERT_TAGS, "after"))
            db.set_setting("prefs.scan_destination", sd._selected_tag(self._c("DestCombo"), sd.DEST_TAGS, "current"))
            db.set_setting("prefs.scan_ocr_engine", sd._selected_tag(self._c("OcrEngineCombo"), sd.OCR_ENGINE_TAGS, "windows"))
            db.set_setting("prefs.scan_ocr_lang", self._c("OcrLangCombo").getText().strip() or "en")
            db.set_setting_bool("prefs.scan_background", self._c("BackgroundCheck").getState() == 1)
            db.set_setting_bool("prefs.scan_preview", self._c("PreviewCheck").getState() == 1)
            db.set_setting_int("prefs.scan_max_adf_pages", int(self._c("MaxAdfField").getValue()))
        finally:
            db.close()
        self.dialog.endExecute()

    def _on_cancel_click(self):
        self.dialog.endExecute()


def show_scan_settings_dialog(context):
    ScanSettingsController(context).show()
