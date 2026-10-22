# Shared UNO dialog helpers - factored out once a second real call site
# needed them (speech_settings_dialog.py's own delete-profile
# confirmation, now also the pronunciation dictionary's Add/Edit/Delete
# flow), matching this project's own established discipline of not
# duplicating logic across dialogs.

from typing import Optional


def confirm(context, dialog, message: str, title: str) -> bool:
    """Real native Yes/No confirmation via
    `com.sun.star.awt.Toolkit.createMessageBox` against `dialog`'s own
    peer - direct equivalent of WPF's `MessageBox.Show(..., YesNo,
    Question)`. Live-verified: a genuine native message box is created,
    and real `com.sun.star.awt.XToolkitRobot` key/mouse automation
    confirmed each real button produces the expected
    `MessageBoxResults` value this checks against."""
    from com.sun.star.awt.MessageBoxButtons import BUTTONS_YES_NO
    from com.sun.star.awt.MessageBoxResults import YES
    from com.sun.star.awt.MessageBoxType import QUERYBOX

    toolkit = context.ServiceManager.createInstanceWithContext("com.sun.star.awt.Toolkit", context)
    box = toolkit.createMessageBox(dialog.getPeer(), QUERYBOX, BUTTONS_YES_NO, title, message)
    try:
        return box.execute() == YES
    finally:
        box.dispose()


def prompt_text(context, prompt: str, title: str, initial: str = "") -> Optional[str]:
    """Shows a modal single-line text-input dialog and returns the
    entered text, or `None` if the user cancelled - direct equivalent
    of WPF's `Dialogs.InputDialog` used by `PronAdd_Click`/`PronEdit_Click`
    (`PromptText`). Blocks the calling thread until closed - always call
    from the menu-dispatch/dialog-event thread, never a background
    worker, matching `numeric_input_dialog.show_numeric_input_dialog`'s
    own real usage rule."""
    dialog_provider = context.ServiceManager.createInstanceWithContext(
        "com.sun.star.awt.DialogProvider2", context
    )
    dialog = dialog_provider.createDialog(
        "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/TextInput.xdl"
    )
    try:
        dialog.setTitle(title)
        dialog.getControl("PromptLabel").getModel().Label = prompt
        field = dialog.getControl("ValueField")
        field.setText(initial)

        # com.sun.star.ui.dialogs.ExecutableDialogResults.OK == 1
        if dialog.execute() != 1:
            return None
        return field.getText()
    finally:
        dialog.dispose()
