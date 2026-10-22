# Legacy versions (retired)

Everything in this folder is a **retired** version of ScanMaster, kept only for history and for reading the original
designs that the Rust version was ported from. **Nothing here is built, tested, released or maintained.**

The only version of ScanMaster is the Rust one in [`../rust`](../rust).

| Folder / file | What it was |
|---|---|
| `ScanMaster.App`, `ScanMaster.Core`, `ScanMaster.Accessibility`, `ScanMaster.Launcher`, `ScanMaster.UpdateHelper`, `ScanMaster.Tests`, `ScanMaster.sln` | The C# (.NET 8, WPF) version |
| `ScanMaster.WebViewSpike`, `ScanMaster.RichEditSpike` | Editor feasibility spikes (WebView2 / ProseMirror, and native RichEdit) |
| `python/` | The original Python / wxPython version |
| `build.ps1`, `build-release.ps1` | Build scripts for the C# version |

Comments in the Rust source that say "port of `ScanMaster.Core/...`" refer to the files under this folder
(`legacy/ScanMaster.Core/...`). The full history of every file is in git.
