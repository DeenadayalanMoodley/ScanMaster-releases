# Window and dialog visibility audit, December 2026

Goal: nothing in ScanMaster is hidden, cut off, overlapping or off screen for a person who can see.

## How to check

```
python scripts\layout-check.py --dist <built folder> --out <folder> --home <scratch folder>
```

Options: `--dpi 150`, `--screen 1366x728`, `--text 150`, `--contrast`, `--only <name>`, `--list`.
It runs its own portable copy, opens every dialog and Preferences page by posting messages to it,
reports controls that are outside their window, overlapping or too small for their text, and saves a
picture of every window. The exit code is the number of windows with problems.

The app reads these only for the check: `SCANMASTER_TEST_DPI`, `SCANMASTER_TEST_TEXT_SCALE`,
`SCANMASTER_TEST_WORKAREA`, `SCANMASTER_TEST_HIGH_CONTRAST`.

## Found in 2.74.0 and fixed

Pictures of each, before and after, are in `docs/layout-audit-2026-12/`.

| Window | Problem | Fix |
|---|---|---|
| Every dialog | Did not follow display scaling after moving between screens, large system text, or a screen too small for it | Shared dialog code rescales, keeps the window on the visible desktop and adds scroll bars |
| Main window | Toolbar buttons cut off in a narrow window | Toolbars wrap onto more rows; the window has a smallest size |
| Main window | Styles pane showed a black area under the list | Uses the system window colours |
| Page view | Buttons cut off in a narrow pane | Buttons flow onto more rows |
| Print Preview | Texts drawn over each other | Page picture fitted to its box |
| Find | Help text cut off | Taller label |
| Font | Font names cut off | Wider list |
| Bullets and Numbering | A choice overlapped the group box | Taller group |
| Save as Audio, Scan, Preferences (Scanning, Speech) | Voice and language lists cut long names | Lists open at the width of their longest entry |
| Speech Settings | Controls ran past the tab | Wider tab |
| Preferences, Earcons | List entries cut off | Wider list |
| Preferences, AI | Status text over other controls | Moved |
| Add an online library | "Address of the catalogue" cut at 175% | Taller label |
| Main window with Navigation and Styles | Side panes left too little for the text and page view | Each side pane takes at most a quarter of the width |

The window now has a smallest size of 640 by 480 (at 100% scaling). Dialogs taller than the screen
(for example Preferences or Manage Clips at 150% on a 768-line screen) scroll, and follow keyboard focus.

Checked clean: 100%, 125%, 150%, 175% and 200% scaling, screens of 1366x728 and 1280x680 (taskbar
taken off), 150% text size, and high contrast.

Tab order, labels, access keys and accessible names are unchanged.

## Not checked

- A screen reader (NVDA, JAWS, Narrator).
- Real display scaling settings and more than one monitor: both are imitated by the test variables.
- Windows' own file, folder, print and colour dialogs, and system message boxes.
- Camera capture (opening it turns the camera on).
- Windows that only open for a particular file or event: PDF and image import, the zip file chooser,
  PDF progress and the update window. They use the shared dialog code but were not opened.
- Some second-level dialogs (key capture, engine settings, voice effects, language packs).

## Re-run on 2 January 2027 (2.97.0)

124 windows at 1920x1040, 1366x728 at 125%, 1280x680 at 150%, 1024x728, 1920x1040 at 200%, and 1366x728 with 150% text and high contrast.
Fixed: "Hide picture" cut off in page and text view at 640x480 and 150%; sound pack file type name cut off.
Saved pictures of Preferences pages can show stale parts of other pages beyond the real screen edge (this PC is 640x480); the shown controls are correct.
Not checked: Picture Properties, Compare OCR Results and Batch Report with real content (only their "no picture" messages), camera, equation web window, update window, Windows common dialogs other than sound pack import, real multi-monitor, screen readers.
