# Manage OCR Languages dialog - Python/PyUNO port of
# OcrLanguageManagerDialog.xaml/.xaml.cs: lists installed Tesseract
# .traineddata language packs, lets the user add (via a real UNO file
# picker) or remove them, and open the tessdata folder directly.
#
# Scope note: manages Tesseract's own tessdata directory only, matching
# the C# original exactly - PaddleOCR/Windows OCR have their own,
# separate model-cache/language mechanisms (see ocr_paddle.py's
# cache_dir()/download_with_progress(), and ocr_windows.py, which uses
# whatever OCR language packs are already installed at the Windows
# level) with no equivalent "add a language pack file" UI in the C#
# original either.

import os

import unohelper
from com.sun.star.awt import XActionListener, XItemListener


class _ActionListener(unohelper.Base, XActionListener):
    def __init__(self, callback):
        self._callback = callback

    def actionPerformed(self, event):  # noqa: N802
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


def _tessdata_dir():
    from scanmaster_app.app_paths import AppPaths
    from scanmaster_core.app_paths import find_tool

    # AppPaths.resolve() already honours SCANMASTER_HOME internally.
    home = AppPaths.resolve().home_directory
    exe = find_tool(home, "tesseract")
    if exe is not None:
        return exe.parent / "tessdata"
    # No bundled tesseract found - still give the user a real, sensible
    # location to drop language packs into rather than a dead end.
    return home / "tools" / "tesseract" / "tessdata"


class OcrLanguageManagerController:
    def __init__(self, context):
        self.context = context
        self.dialog = None
        self._tessdata_dir = _tessdata_dir()
        self._files = []  # List[Path] - matches LanguageList row order
        self._disposed = False

    def _c(self, name):
        return self.dialog.getControl(name)

    def show(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        self.dialog = dialog_provider.createDialog(
            "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/OcrLangManager.xdl"
        )
        self._wire_events()
        self._on_loaded()
        self.dialog.execute()
        self._disposed = True
        self.dialog.dispose()

    def _wire_events(self):
        self._c("LanguageList").addItemListener(_ItemListener(self._selection_changed))
        self._c("AddBtn").addActionListener(_ActionListener(self._on_add_click))
        self._c("RemoveBtn").addActionListener(_ActionListener(self._on_remove_click))
        self._c("OpenFolderBtn").addActionListener(_ActionListener(self._on_open_folder_click))
        self._c("CloseBtn").addActionListener(_ActionListener(self._on_close_click))

    def _on_loaded(self):
        self._c("TessdataPath").getModel().Label = str(self._tessdata_dir)
        self._refresh_languages()

    # ── Language list ────────────────────────────────────────────────

    def _refresh_languages(self):
        self._c("RemoveBtn").getModel().Enabled = False

        if not self._tessdata_dir.is_dir():
            self._files = []
            self._c("LanguageList").getModel().StringItemList = ()
            self._set_status("Tessdata directory does not exist. It will be created when you add a language.")
            return

        self._files = sorted(self._tessdata_dir.glob("*.traineddata"))
        rows = []
        for path in self._files:
            size = path.stat().st_size
            size_str = f"{size / 1_048_576:.1f} MB" if size > 1_048_576 else f"{size / 1024:.0f} KB"
            rows.append(f"{path.stem} ({size_str})")

        self._c("LanguageList").getModel().StringItemList = tuple(rows)
        self._set_status(
            "No language packs installed. Add .traineddata files to use Tesseract OCR."
            if not self._files
            else f"{len(self._files)} language pack(s) installed."
        )

    def _selected_file(self):
        pos = self._c("LanguageList").getSelectedItemPos()
        if 0 <= pos < len(self._files):
            return self._files[pos]
        return None

    # ── Add ──────────────────────────────────────────────────────────

    def _on_add_click(self):
        file_picker = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.ui.dialogs.FilePicker", self.context
        )
        file_picker.setTitle("Add Tesseract Language Pack")
        file_picker.appendFilter("Tesseract traineddata (*.traineddata)", "*.traineddata")
        file_picker.appendFilter("All files", "*.*")
        file_picker.setMultiSelectionMode(True)

        # com.sun.star.ui.dialogs.ExecutableDialogResults.OK == 1 (CANCEL == 0)
        if file_picker.execute() != 1:
            return

        import uno

        selected_urls = file_picker.getSelectedFiles()
        try:
            self._tessdata_dir.mkdir(parents=True, exist_ok=True)
            count = 0
            for url in selected_urls:
                src_path = uno.fileUrlToSystemPath(url)
                import shutil
                from pathlib import Path

                src = Path(src_path)
                dest = self._tessdata_dir / src.name
                shutil.copyfile(src, dest)
                count += 1
            self._set_status(f"Added {count} language pack(s).")
        except Exception as e:  # noqa: BLE001
            self._set_status(f"Failed to copy: {e}")
        self._refresh_languages()

    # ── Remove ───────────────────────────────────────────────────────

    def _on_remove_click(self):
        path = self._selected_file()
        if path is None:
            return
        try:
            path.unlink()
        except Exception as e:  # noqa: BLE001
            self._set_status(f"Cannot remove: {e}")
            return
        self._refresh_languages()

    def _selection_changed(self):
        self._c("RemoveBtn").getModel().Enabled = self._selected_file() is not None

    # ── Open folder ──────────────────────────────────────────────────

    def _on_open_folder_click(self):
        try:
            self._tessdata_dir.mkdir(parents=True, exist_ok=True)
            os.startfile(str(self._tessdata_dir))  # noqa: S606 - matches the C# original's own Explorer-open behavior
        except Exception as e:  # noqa: BLE001
            self._set_status(f"Cannot open folder: {e}")

    def _on_close_click(self):
        self.dialog.endExecute()

    def _set_status(self, text):
        if self._disposed:
            return
        self._c("StatusLabel").getModel().Label = text


def show_ocr_language_manager_dialog(context):
    OcrLanguageManagerController(context).show()
