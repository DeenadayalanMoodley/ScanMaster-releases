# Generic numeric-input dialog - Python/PyUNO port of `Dialogs.InputDialog`
# (used by C#'s SetAbsoluteSpeechRate/Volume/Pitch), reused across all
# three "Set Absolute ..." Speech menu commands rather than three
# near-identical dialogs.

from typing import Optional


def show_numeric_input_dialog(context, prompt: str, title: str, initial: int, min_val: int, max_val: int) -> Optional[int]:
    """Shows a modal numeric-input dialog and returns the entered value,
    or `None` if the user cancelled. Blocks the calling thread until
    closed (matches `Dialogs.InputDialog.ShowDialog()`'s own modal
    behavior) - always call this from the menu-dispatch thread, never
    from a background worker."""
    dialog_provider = context.ServiceManager.createInstanceWithContext(
        "com.sun.star.awt.DialogProvider2", context
    )
    dialog = dialog_provider.createDialog(
        "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/NumericInput.xdl"
    )
    try:
        dialog.setTitle(title)
        dialog.getControl("PromptLabel").getModel().Label = prompt
        field = dialog.getControl("ValueField")
        field.getModel().ValueMin = min_val
        field.getModel().ValueMax = max_val
        field.setValue(initial)

        # com.sun.star.ui.dialogs.ExecutableDialogResults.OK == 1
        if dialog.execute() != 1:
            return None
        return int(field.getValue())
    finally:
        dialog.dispose()
