# Plan — v2.16 Piper + Kokoro neural TTS engines

> **Update (v2.16.0, shipped)**: the plan below is superseded in three ways.
>
> 1. The "Voice Manager dialog" in Phase 3 became a generic **Plugin
>    Manager** (`ScanMaster.App/Dialogs/PluginManagerDialog.xaml`, `Tools ▸
>    Plugin Manager…`) driven by `ScanMaster.Core/Addons/AddonCatalog.cs` +
>    `AddonManager.cs` — built to be expandable beyond speech engines, not
>    speech-specific.
> 2. **Supertonic is now also a Plugin Manager download** (removed from the
>    installer entirely, ~415 MB), converted using the exact download/verify
>    pattern this plan already called for, and end-to-end tested against a
>    real download.
> 3. **Kokoro's model files are downloadable today** (`kokoro-v1.0.onnx` +
>    `voices-v1.0.bin`, mirrored via `thewh1teagle/kokoro-onnx`'s GitHub
>    releases since huggingface.co itself wasn't reachable from the build
>    sandbox — both files were downloaded and hashed directly to pin real
>    SHA-256 values, and the whole download/verify/remove flow was exercised
>    end-to-end against these live URLs, not just reviewed by eye). **But no
>    engine consumes them yet** — this is the more important finding:
>    Kokoro's raw ONNX model expects phoneme ids, not text, and its own
>    maintainers point to the "misaki" G2P package or espeak-ng for that.
>    ScanMaster has no phonemizer wired in. That's a real, separate
>    integration task independent of internet access — comparable in scope
>    to Piper's native-library problem — not something that unblocks itself
>    once the model file is on disk. No `KokoroEngine`/`KokoroInference` was
>    written for this reason.
>
> Piper is unaffected by the above and still blocked purely on tooling: no
> CMake/MSVC on the build machine to compile `libpiper.dll` (Phase 1).
> `PiperInterop.cs` (P/Invoke bindings transcribed from the real `piper.h`)
> exists but is unused — no `PiperEngine` was written against it, since an
> untested `ISpeechEngine` implementation with this much behavior
> (word-boundary events, styled-block chunking) would be worse than not
> shipping one. Note Piper's native library bundles its own phonemization
> (espeak-ng) internally — once built, Piper's C# integration is actually
> simpler than Kokoro's, which needs ScanMaster to phonemize text itself.
> Phases below are otherwise still the intended path once a session has the
> native toolchain and (for Kokoro) a phonemizer strategy.

> User scope decisions (recorded so we don't re-litigate next session):
> - **License**: Kokoro (Apache-2.0) ships *inside* the installer. Piper
>   (GPLv3) is an *optional download* triggered from a Voice Manager dialog
>   — never bundled, so ScanMaster's MIT licence is preserved.
> - **Bundle size**: ship ENGINES ONLY in the installer (no voices).
>   Voices download on demand via the new Voice Manager. Installer stays
>   under ~1.5 GB.
> - **Scope**: not implemented in this session — too large. Implementation
>   starts in a fresh session against this plan.

---

## Context

ScanMaster currently ships three TTS engines: SAPI5, WinRT, and Supertonic. Piper and Kokoro both produce dramatically more natural neural voices than SAPI5/WinRT, and Kokoro covers ~50 languages with a single 350 MB base model. Users have asked for them.

The legal twist: piper1-gpl (the source on the build machine at `d:\projects\piper1-gpl`) is GPLv3. ScanMaster is MIT. Bundling Piper into the installer would force the combined work under GPLv3. Per the scope decision, Piper is therefore a *user-initiated download* — Piper.exe and its voices land on the user's disk only when they explicitly install it via the Voice Manager dialog. The user's voluntary download is their own act of combination; ScanMaster's distribution stays MIT.

---

## Implementation phases

Each phase is self-contained and independently shippable. Status markers: **TODO** / **IN PROGRESS** / **DONE**.

### Phase 1 — Build libpiper.dll (Piper's C++ inference library)  *[TODO]*

`d:\projects\piper1-gpl\libpiper\` contains a CMake project that builds a C++ shared library wrapping piper's ONNX runtime + espeak-ng phonemizer + audio output. Output: `libpiper.dll` (+ deps: `onnxruntime.dll`, `espeak-ng.dll`, `libtashkeel_model.ort`).

**Build steps (one-time, performed on the dev machine):**

1. Install prerequisites: CMake 3.13+, Visual Studio 2022 Desktop C++ workload, vcpkg.
2. `cd d:\projects\piper1-gpl\libpiper && mkdir build && cd build`
3. `cmake .. -A x64 -DCMAKE_BUILD_TYPE=Release`
4. `cmake --build . --config Release`
5. Output DLLs land in `build/Release/`.

**Not bundled** in v2.16 installer. Per the license decision, libpiper.dll only lands on the user's disk after they download Piper via the Voice Manager — it's part of `piper-engine-<version>.zip` hosted on a separate release repo (e.g. `DeenadayalanMoodley/ScanMaster-piper-engine` or external mirror). The installer ships no Piper binaries.

### Phase 2 — Kokoro engine (Apache-2.0 — bundle inside installer)  *[TODO]*

Kokoro is a ~350 MB ONNX model (`kokoro-v0_19.onnx`) plus per-voice style tensors (~10 MB each, ~50 voices). Apache-2.0 licence, no conflict with MIT.

**Bundle decision per user scope**: ship the ONNX model + ENGINE ONLY in the installer (~350 MB). Voices download on demand via the Voice Manager. Installer grows from 1.25 GB to ~1.6 GB.

**Files (new):**

- `ScanMaster.Core/Speech/KokoroEngine.cs` — implements `ISpeechEngine`, mirrors `SupertonicEngine`'s chunked pipeline (sub-second time-to-first-audio).
- `ScanMaster.Core/Speech/KokoroInference.cs` — Microsoft.ML.OnnxRuntime wrapper. Reuses the existing onnxruntime.dll v1.20.1 isolation pattern (`speech/supertonic/native/` is already there for Supertonic; add `speech/kokoro/native/` with the same DLL).
- `ScanMaster.Core/Speech/KokoroVoiceCatalog.cs` — static list of all 50 voice IDs with display names + language + sample rate.
- Hook into `SpeechManager` constructor:

  ```csharp
  Kokoro = KokoroEngine.TryCreate(...);   // null when model file missing
  ```

  …and add `"kokoro"` case to `UseEngine(string)` dispatch.

**Files (modified):**

- `ScanMaster.App/ScanMaster.App.csproj` — copy `kokoro-v0_19.onnx` into `speech/kokoro/` at publish time (mirrors existing Supertonic Content blocks).
- `installer/ScanMaster.iss` — new `[Files]` block with `Components: kokoro\base` for the ONNX model, `Components: kokoro\voices\af` etc. (initially empty — populated by Voice Manager downloads).
- `SpeechSettingsDialog.xaml.cs` — add Kokoro to the engine combo and populate the voice list from `KokoroVoiceCatalog` filtered by what's installed locally.

### Phase 3 — Voice Manager dialog  *[TODO]*

Single new dialog (`Tools ▸ Voice Manager…`) that handles BOTH Piper and Kokoro voice downloads, plus the Piper engine install itself. Uses `NativeListView<VoiceRow>` (the helper pattern from v2.15.24).

**Tabs:**

- **Kokoro** — table of (name, language, status: Installed / Available). Install/Remove buttons.
- **Piper** — table of (name, language, quality, size, status). If `libpiper.dll` not present locally, top of the tab shows an *"Install Piper engine"* card with a Download button (~80 MB download for engine + deps). Once installed, voice rows become actionable.

**Download URLs** (will need to verify before implementation):

- **Kokoro voices**: `https://huggingface.co/hexgrad/Kokoro-82M/resolve/main/voices/<id>.pt`
- **Piper voices**: `https://huggingface.co/rhasspy/piper-voices/resolve/main/<lang>/<lang>_<locale>/<voice>/<quality>/<voice>.onnx` plus `.onnx.json`
- **Piper engine**: a custom release we host at `DeenadayalanMoodley/ScanMaster-piper-engine/releases/v1.0/piper-engine-windows-x64.zip` containing libpiper.dll + onnxruntime.dll + espeak-ng-data/

All downloads land under `<install>\speech\<engine>\voices\<voice>\` or `<install>\speech\piper\native\`. SHA-256 checksums verified per download.

**Files (new):**

- `ScanMaster.App/Dialogs/VoiceManagerDialog.xaml/.cs`
- `ScanMaster.Core/Speech/VoiceCatalog.cs` — shared metadata model + remote-manifest fetcher.
- `ScanMaster.Core/Speech/VoiceDownloader.cs` — progress-reported HTTP download with checksum verification.

### Phase 4 — Piper engine (loaded only when user has installed it)  *[TODO]*

Depends on Phase 3 (user must have downloaded the engine first). The `PiperEngine` checks for `<install>\speech\piper\native\libpiper.dll` on construction; if absent, `Available` returns false and the engine is hidden from the engine combo.

**Files (new):**

- `ScanMaster.Core/Speech/PiperEngine.cs` — `ISpeechEngine` implementation.
- `ScanMaster.Core/Speech/PiperInterop.cs` — P/Invoke signatures for `libpiper.dll`. The libpiper public API is in `d:\projects\piper1-gpl\libpiper\include\piper.h` — check there for the actual surface.

**Files (modified):**

- `SpeechManager` — add `Piper = PiperEngine.TryCreate(...)` and `"piper"` case.
- `SpeechSettingsDialog.xaml.cs` — show Piper in the engine combo only when `Available`.

### Phase 5 — Integration test + ship v2.16  *[TODO]*

- F5 reads through a paragraph using Kokoro `af_bella` cleanly.
- Voice Manager downloads a Kokoro voice + a Piper voice (after Piper engine install).
- Speech Settings shows installed voices grouped by engine.
- Update CHANGELOG, README accessibility section, help/preferences.html (Speech section).
- Bump to v2.16.0 (not v2.15.X — this is a feature milestone).

---

## License posture (sign-off needed before shipping any Piper code)

Add to README + installer:

> **Kokoro TTS** © 2024 Hexgrad, licensed under Apache-2.0. Model files
> distributed with ScanMaster under the same licence.
>
> **Piper TTS** © Michael Hansen and contributors, licensed under GPLv3.
> Piper is NOT distributed with the ScanMaster installer. Users who choose
> to install Piper via the Voice Manager combine ScanMaster (MIT) with
> Piper (GPLv3) on their own machine — that combination on the user's
> disk is the user's act, not Anthropic's distribution. ScanMaster itself
> remains MIT-licensed; the Piper download is hosted separately.

The "separately hosted" wording is important — bundling the download URL inside ScanMaster's source is fine; auto-downloading on first run is also fine (the GPL is triggered by the user's voluntary download).

---

## Open questions for next session

1. **Piper engine hosting**: where does `piper-engine-windows-x64.zip` live? New GitHub release repo `DeenadayalanMoodley/ScanMaster-piper-engine` (separately licensed GPLv3)? Or rehost from upstream piper releases?
2. **Build pipeline**: can we automate libpiper.dll build on the dev machine, or is it a one-time manual step whose output we check into the engine-zip release?
3. **Voice catalog source of truth**: hardcode the voice list in `VoiceCatalog.cs`, or fetch a `voices.json` manifest from the hosting repo? Latter is more flexible (add voices without a ScanMaster release) but adds a network dependency at dialog open.
4. **Per-voice license display**: some Piper voices have specific contributor licences. Show them in the Voice Manager before download?

---

## What ships v2.15.32 first (this session, not part of this plan)

In-flight fixes accumulated during the session that should ship before v2.16 work begins:

- Mathpix / Mistral OCR error-surfacing (no more silent "203 blank pages").
- Update dialog caret visible in version edit boxes.
- Update helper now shows a WPF progress window with live status + progress bar.
- Active speech profile is authoritative on startup; Save mirrors prefs.*.
- AI Assistant: free-form questions without selection; status is a live region.
- Editor context menu: Synonyms / Antonyms submenus + Thesaurus launcher.
