# ScanMaster v2.15.x: Help tree focus + Release Notes dialog + Auto-updater

Status: implemented (v2.15.0 baseline), maintenance updates through v2.15.9 complete

## Maintenance update v2.15.9 (2026-06-25)

- Version bump completed: app, updater helper, installer metadata set to 2.15.9.
- Auto-updater reliability hardening shipped:
  - Portable updater helper is now published self-contained, avoiding dependency on a machine-wide .NET runtime.
  - Build scripts now publish the updater helper self-contained so packaged artifacts are consistent.
- Speech reliability fixes shipped:
  - Active speech profile selection is persisted when Speech Settings is confirmed.
  - SAPI speech-rate key compatibility fixed (`prefs.speech_sapi_rate` and `prefs.speech_rate` stay in sync).
  - Restart speech paths now use immediate stop to avoid delayed reset races.
- Added regression tests for speech preference/profile persistence and compatibility.

## Context

Three usability gaps reported against v2.14.11:

1. **Help TreeView loses position.** HelpDialog (Dialogs/HelpDialog.xaml{,.cs}) shows topics in a TreeView named TopicTree and a read-only RichTextBox content pane. When the user Tabs away from the tree to read a topic and Tabs back, focus lands on the first visible TreeViewItem rather than the previously selected one. For a screen-reader user this means re-navigating from the top every time.
2. **No way to browse release notes.** CHANGELOG.md (52 versions back to v2.0.0) sits at the repo root but is not surfaced inside the app. Users want a Help-menu entry that opens a TreeView of versions (newest first); expanding a version shows that release's Fixed/Added/Internal bullets. Bundled copy ships in the installer; a "Refresh from GitHub" button pulls the latest CHANGELOG.md from main on demand.
3. **No auto-updater.** Users have to watch the GitHub Releases page manually. They want a once-per-day background check on launch, an Update dialog showing the new release's notes with Update / Remind-me-later / Ignore radios + OK/Cancel, and an automatic install path that respects portable vs. installed mode and preserves settings.

User-confirmed design choices:
- Release notes: **Bundled first, then live refresh on demand**.
- Updater install (portable): **Download zip + launch a helper that swaps files and restarts**. Installed mode runs the downloaded Inno Setup installer silently.
- Check cadence: **Once per day, in background after launch**.

Portable detection already exists: `AppPaths.IsPortable` probes for `portable.marker` in the install folder. `PreferencesDb` lives at `%LocalAppData%\ScanMaster\prefs.sqlite` (installed) or `<install>\data\prefs.sqlite` (portable) -- preservation is automatic.

## Approach

### 1. Help TreeView focus retention

`HelpDialog._treeItemIndex` is already populated by `PopulateTree`. The missing piece is restoring focus to the currently selected item when the tree regains keyboard focus.

- In `HelpDialog.xaml.cs` ctor, hook `TopicTree.GotFocus += TopicTree_GotFocus`.
- Handler: if `TopicTree.SelectedItem is TreeViewItem tvi`, call `tvi.Focus()` (moves both keyboard focus and the NVDA/JAWS reading cursor). Guard with `e.OriginalSource == TopicTree` so we only re-target when focus lands on the bare tree, not on a child the user just clicked.
- No change to `DisplayTopic` or `NavigateToTopic`.

Files: `ScanMaster.App/Dialogs/HelpDialog.xaml.cs` only. ~10 added lines, no XAML change.

### 2. Release Notes dialog

New Help-menu item **"Release notes..."** opens a non-modal singleton dialog (same pattern as `ScannerDiagnosticsDialog`).

Files:
- `ScanMaster.Core/Help/ChangelogParser.cs` *(new)*: parses `CHANGELOG.md` into `IReadOnlyList<ReleaseEntry>`. Each `ReleaseEntry` has Version, Date, and Sections (Heading + Bullets list). Parser keyed on the existing format: lines starting `## v2.14.11 -- 2026-06-23` start entries; `### Fixed` / `### Added` / `### Internal` start sections; `- bullet` lines collect bullets.
- `ScanMaster.App/Dialogs/ReleaseNotesDialog.xaml{,.cs}` *(new)*:
  - Left: `TreeView` of versions newest first. Roots = versions, children = section headings, grandchildren = bullets. Same `IsReadOnlyCaretVisible` / `AutomationProperties.Name` conventions as `HelpDialog`.
  - Right: read-only `RichTextBox` (`IsReadOnly=True IsReadOnlyCaretVisible=True IsTabStop=True`) showing the selected version's full notes formatted with bold section headings + bulleted lists.
  - Toolbar row: **Refresh from GitHub** button + status label (e.g. "Bundled (2026-06-23)" or "Latest fetched (2026-06-24 09:12)").
  - Apply tree-focus retention pattern from section 1 here too.
- `ScanMaster.Core/Updates/ChangelogFetcher.cs` *(new)*: `FetchLatestAsync(CancellationToken)` GETs `https://raw.githubusercontent.com/<owner>/<repo>/main/CHANGELOG.md` via a shared `HttpClient`. Cache the body under `%LocalAppData%\ScanMaster\cache\CHANGELOG-remote.md` (or `<install>\data\cache\...` in portable). On dialog open prefer the cache file if newer than bundled; on Refresh, write a new cache file and re-parse.
- `installer/ScanMaster.iss`: bundle `..\CHANGELOG.md` to `{app}\help`.
- `ScanMaster.App/MainWindow.xaml`: add Help menu item bound to `ReleaseNotesCommand`.
- `ScanMaster.App/MainWindow.xaml.cs`: `ReleaseNotesCommand` opens/activates the dialog singleton; add `help.release_notes` to `BuildFeatureCommandMap` and to `FeatureRegistry` defaults so it appears in Keyboard Manager.

### 3. Auto-updater

Three pieces: a checker (runs on startup), an Update dialog, and an installer/swap step.

#### 3a. UpdateChecker (`ScanMaster.Core/Updates/UpdateChecker.cs`, new)

- `CheckAsync(CancellationToken)` returns `UpdateInfo?`:
  - Read `prefs.update.last_check_utc` and `prefs.update.ignored_version`. Skip if `(now - last_check_utc) < 24h`.
  - GET `https://api.github.com/repos/<owner>/<repo>/releases/latest` (User-Agent: `ScanMaster/<ver>`). Parse `tag_name` (e.g. `v2.15.0`), `body` (markdown), and the two asset URLs: `ScanMaster-Setup-<ver>.exe` and `ScanMaster-portable-<ver>.zip`.
  - Compare against `Assembly.GetExecutingAssembly().GetName().Version`. If newer **and** not equal to `ignored_version`, return `UpdateInfo { Version, Notes, InstallerUrl, ZipUrl }`. Always update `last_check_utc`.
- `App.xaml.cs.OnStartup` spawns this on a background task **after** `MainWindow` is shown; never blocks startup. If non-null, `Dispatcher.BeginInvoke` to `MainWindow.ShowUpdateDialog(info)`.
- New `PreferencesDb` keys: `update.last_check_utc`, `update.ignored_version`. Reuse the existing `settings` key/value table -- no schema migration.

#### 3b. UpdateDialog (`ScanMaster.App/Dialogs/UpdateDialog.xaml{,.cs}`, new)

- Header: "Update available: v2.15.0 (current v2.14.11)".
- Read-only `RichTextBox` with parsed release notes (reuse `ChangelogParser`) -- `IsReadOnlyCaretVisible=True IsTabStop=True`.
- Three radios: **Update now**, **Remind me later** (default), **Ignore this version**.
- Buttons: **OK** (`IsDefault`) and **Cancel** (`IsCancel`).
- On OK:
  - **Update now** -> `UpdateInstaller.RunAsync(info)`.
  - **Remind me later** -> write `update.last_check_utc = now` (next check tomorrow).
  - **Ignore this version** -> write `update.ignored_version = info.Version`.
- All controls get `AutomationProperties.Name`; radios share a label group.

#### 3c. UpdateInstaller (`ScanMaster.Core/Updates/UpdateInstaller.cs`, new)

- Decide mode via existing `AppPaths.IsPortable`.
- **Installed mode**: download `ScanMaster-Setup-<ver>.exe` to `%TEMP%`. Launch with `/SILENT /CLOSEAPPLICATIONS /RESTARTAPPLICATIONS` (Inno Setup flags) and `Application.Current.Shutdown()`. Inno Setup handles the swap and re-launches ScanMaster; `PreferencesDb` lives in `%LocalAppData%\ScanMaster\` so it survives untouched.
- **Portable mode**: download the zip + SHA256 to `<install>\..\update-staging\`. Verify hash. Write a small JSON manifest (`source-zip`, `target-folder`, `restart-exe`, `pid`). Launch `ScanMaster.UpdateHelper.exe` with the manifest path and exit immediately.
- All downloads via the shared `HttpClient`. Show a small progress window while downloading (cancellable). On failure, log and surface a `MessageBox` -- leave the existing install untouched.

#### 3d. UpdateHelper project (`ScanMaster.UpdateHelper/`, new)

Tiny standalone .NET 8 console exe (single-file publish). Bundled by the installer **and** included in the portable zip so it is always present.

Logic:
1. Wait up to 10s for ScanMaster process exit (poll by PID from manifest).
2. Move current `<install>\app\` to `<install>\app.old\` (rename, instant).
3. Extract zip to `<install>\app\`. Preserve `data\` (portable settings), `tools\dictionaries\`, `tools\paddle-models\`, `portable.marker`, and any existing `*.log` files.
4. Re-launch `<install>\app\ScanMaster.exe`. On success, delete `app.old\`. On failure, swap back and surface a small WPF MessageBox.

Files:
- `ScanMaster.UpdateHelper/ScanMaster.UpdateHelper.csproj`
- `ScanMaster.UpdateHelper/Program.cs`
- `installer/ScanMaster.iss`: bundle `update-helper.exe` next to `ScanMaster.exe`.
- Portable build script: include `update-helper.exe` in the zip.

#### 3e. Help-menu wiring + Keyboard Manager

- Help menu: add **"Check for updates..."** invoking `UpdateChecker.CheckAsync` synchronously (UI-blocking with a spinner) and showing the dialog regardless of `last_check_utc`. Adds `help.check_for_updates` to `FeatureRegistry`/`BuildFeatureCommandMap`.

## Verification

1. **Help focus**: open Help -> arrow-down to topic 3 -> Tab to content pane -> Shift+Tab back -> confirm focus lands on topic 3 (visually and via NVDA "topic 3").
2. **Release Notes**:
   - Help -> Release notes -> confirm `v2.14.11 -- 2026-06-23` is the first node, expanding shows Fixed/Added/Internal bullets.
   - Click Refresh from GitHub -> status label updates -> re-parse picks up any newer entries (test by temporarily editing the cache file).
3. **Updater (installed)**: temporarily stamp `AssemblyVersion=0.1.0`, launch a build, confirm the dialog opens with current GitHub release notes; choose **Update now**; confirm Inno Setup runs silently and ScanMaster relaunches at the new version with prefs preserved.
4. **Updater (portable)**: repeat with a `portable.marker` in the install folder; confirm `update-helper.exe` runs, `app\` is swapped, `data\prefs.sqlite` and `tools\dictionaries\` survive intact.
5. **Daily cadence**: set `update.last_check_utc = now`, restart -- checker must not hit the network. Set it to 25h ago, restart -- checker fetches.
6. **Ignore**: pick Ignore; restart next day -- no dialog. Manually run `help.check_for_updates` -- dialog appears (manual check overrides ignore).
7. **NVDA pass**: tab through both new dialogs, confirm every control has a Name and the read-only RichTextBoxes have a visible caret.

## Release checklist (standing rule)

- Bump `Directory.Build.props` to `2.15.0`; update `CHANGELOG.md` with Fixed/Added sections.
- `dotnet publish` ScanMaster + UpdateHelper, verify `[FileVersionInfo]` on staged DLLs matches.
- Rebuild installer with iscc; build portable zip including `update-helper.exe`.
- Update README + in-app help topics for the two new Help-menu entries.
- Commit, push, verify, tag `v2.15.0`, `gh release create` with both assets.

---

## Additional issues (added 2026-06-23)

### 4. Speech synthesizer fails to stop

**Symptom:** invoking Stop sometimes leaves the active engine still speaking — Ctrl+. and the toolbar Stop button become no-ops.

**Root cause analysis:** today every engine implements `Stop()` as a single best-effort call (`_synth.SpeakAsyncCancelAll()` for SAPI at [SpeechEngines.cs:253](ScanMaster.Core/Speech/SpeechEngines.cs:253), MediaPlayer teardown for [WinRtEngine.cs:200](ScanMaster.Core/Speech/WinRtEngine.cs:200), ORT-session abort for [SupertonicEngine.cs:338](ScanMaster.Core/Speech/SupertonicEngine.cs:338)). SAPI silently ignores `SpeakAsyncCancelAll` when the COM thread is mid-prompt; WinRT MediaPlayer keeps draining its buffer; Supertonic's ORT session waits for the current inference window to finish. There is no second-stage hard-stop and no audible feedback that Stop was honored.

**Fix (new helper `ScanMaster.Core/Speech/RobustSpeechStopper.cs`):**

- `StopAsync(ISpeechEngine engine)` does a three-stage stop:
  1. Call `engine.Stop()`. Wait 150 ms.
  2. If still speaking (`engine.IsSpeaking` — add to `ISpeechEngine`), call `Stop()` again and `_synth.SpeakAsync(string.Empty)` / `mediaPlayer.PlaybackSession.PlaybackRate = 0` to force a state-machine flush.
  3. If still speaking after another 150 ms, **dispose and recreate the engine** in place (the dispatcher already wraps Stop on the UI thread). The user gets silence within ~300 ms guaranteed.
- Wire `MainWindow.StopSpeechCommand` to `RobustSpeechStopper.StopAsync(_engine)`.
- Add `IsSpeaking` to `ISpeechEngine` (back each impl with a `volatile bool _isSpeaking` set in Speak* and cleared in the completion/cancel handlers).
- Log every Stop with elapsed-ms + which stage finally silenced it, so future bug reports point at the right engine.

Files: `ScanMaster.Core/Speech/ISpeechEngine.cs`, `SpeechEngines.cs`, `WinRtEngine.cs`, `SupertonicEngine.cs`, new `RobustSpeechStopper.cs`, `ScanMaster.App/MainWindow.xaml.cs`.

### 5. Offline Dictionary (WordNet) tool

`DefinitionService` at [Spelling/DefinitionService.cs:18](ScanMaster.Core/Spelling/DefinitionService.cs:18) already opens the bundled WordNet 3.x files (`tools/wordnet/dict/`) for one-line meanings in the spell-suggestions menu. Extend it to drive a full **Tools > _Dictionary…** dialog.

**Backend (`ScanMaster.Core/Spelling/WordNetLookup.cs`, new):**

- Reuses `DefinitionService`'s index file parsing.
- Returns `WordEntry { Word, Pronunciation?, Senses: List<Sense> }` where `Sense = { Pos, Definition, Examples, Synonyms, Antonyms, Hypernyms, Hyponyms }`.
- WordNet pointer symbols mapped: `!` = antonym, `@` = hypernym, `~` = hyponym, `&` = similar-to (adjectives). Synonyms come from the synset's own `w_cnt` word list.
- Caches per word like `DefinitionService` does.

**Dialog (`ScanMaster.App/Dialogs/DictionaryDialog.xaml{,.cs}`, new):**

- Header: search box (defaults to the current word at the editor caret) + Lookup button. Enter key triggers Lookup. `AutomationProperties.Name="Word to look up"`.
- Tabs: **Definitions** | **Synonyms** | **Antonyms** | **Examples** | **Related** (hypernyms/hyponyms).
- Each tab is a read-only `RichTextBox` with `IsReadOnlyCaretVisible=True IsTabStop=True` listing the entries grouped by part of speech.
- Double-click / Enter on a synonym or related word does an in-place lookup (history stack with Back button).
- **Insert** button replaces the selected editor text with the highlighted synonym; **Copy** button copies it.
- F1 binds via `HelpDialog.BindF1(this, "dictionary")`.

**Wiring:**

- `MainWindow.xaml`: add Tools > Dictionary… menu item (`Command="{Binding DictionaryCommand}"`).
- `FeatureRegistry`: add `tools.dictionary` with a sensible default chord (e.g. `Ctrl+Shift+D`); `BuildFeatureCommandMap` maps it.
- Context menu in `RichTextBoxEditor` already has "Define…" linked to `DefinitionService.ShortMeaning`; extend that menu item to instead open `DictionaryDialog` pre-filled with the right-clicked word.
- `installer/ScanMaster.iss` already bundles `tools\wordnet\dict\` (per `tools-src/fetch-tools.ps1`), no change needed there.

### 6. Installed app cannot find SQLite database

**Symptom:** after running the Inno Setup installer, ScanMaster fails on first launch with a SQLite "unable to open database file" error.

**Root cause:** [AppPaths.cs:46-47](ScanMaster.Core/AppPaths.cs:46) builds `PreferencesDbPath = Path.Combine(HomeDirectory, "scan_master.db")`. In a portable install `HomeDirectory` is a user-writable folder (the parent of `app\`), so writing works. In an Inno Setup install `HomeDirectory` resolves to `C:\Program Files\ScanMaster\`, where standard-user writes are blocked by UAC. `Microsoft.Data.Sqlite` then fails to create or open the database.

This is also a precondition for the §3 auto-updater plan: the updater assumes prefs already live in `%LocalAppData%\ScanMaster\` for installed mode. Fixing it here is the prerequisite, not an extra item.

**Fix (in `AppPaths.cs`):**

- Add `public static bool IsPortable { get; }` — true when `portable.marker` exists alongside the exe (the installer already drops a marker for portable builds; see [v2-14-scanner-diagnostics](v2-14-scanner-diagnostics) memory).
- Add `public static string UserDataDirectory { get; }`:
  - Portable → `HomeDirectory` (existing behavior).
  - Installed → `Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "ScanMaster")`, created on first use via `Directory.CreateDirectory`.
- Change `PreferencesDbPath` to `Path.Combine(UserDataDirectory, "scan_master.db")`.
- Apply the same split to any other writable artifact that today lives at `HomeDirectory`: the cache folder added in §2 (Release Notes), `ocr_debug.log`, `debug_page_1.png` ([ScannedPdfImporter.cs:142,219](ScanMaster.Core/Import/ScannedPdfImporter.cs:142)), and the Tesseract download target in [LanguagePackManager.cs:281-329](ScanMaster.Core/Ocr/LanguagePackManager.cs:281). Read-only assets (`tools/`, `help/`, bundled CHANGELOG.md) stay at `HomeDirectory`.
- One-time migration: on first launch, if `<HomeDirectory>/scan_master.db` exists and `<UserDataDirectory>/scan_master.db` does not, copy it over. This protects users upgrading from a v2.14.x portable that happened to be installed under a writable path.

**Installer change (`installer/ScanMaster.iss`):**

- Add `[Dirs] Name: "{localappdata}\ScanMaster"; Flags: uninsneveruninstall` so the folder is pre-created with the right ACLs and survives uninstall.

### Verification (additions)

8. **Stop reliability**: start a long passage, hit Stop, confirm silence within 300 ms; repeat 10× across SAPI, WinRT, Supertonic engines. Log shows which stage silenced each (Stage 1 should win the vast majority).
9. **Dictionary**: Tools -> Dictionary on the word "run" — confirm Definitions tab lists noun & verb senses, Synonyms shows "operate, function...", Antonyms shows entries for the verb sense; Insert replaces selection in the editor; F1 opens the dictionary help topic.
10. **Installed-mode DB**: run the v2.15 installer on a clean account, launch ScanMaster, confirm no SQLite error, confirm `%LocalAppData%\ScanMaster\scan_master.db` is created. Verify uninstall leaves it intact. Verify portable build still writes to `<install>\scan_master.db`.
11. **Migration**: copy an existing `scan_master.db` to `C:\Program Files\ScanMaster\` before launch — confirm it gets copied to `%LocalAppData%\ScanMaster\` and prefs (recent files, dictionaries) are preserved.