# Phase 0 spike — native RichEdit + custom UIA provider

Throwaway research project. Not part of `ScanMaster.sln`, not referenced by
any shipping project. Exists only to answer the five feasibility questions
in the plan before committing to the real editor rewrite (Phases 1-5).

## How to run

```
dotnet build ScanMaster.RichEditSpike\ScanMaster.RichEditSpike.csproj
dotnet run --project ScanMaster.RichEditSpike
```

Set `SCANMASTER_SPIKE_AUTOCLOSE=1` in the environment first to run Checks
1/2/4 unattended and auto-exit (useful for capturing console output without
a human at the keyboard — this is how the checks below were verified).
Leave it unset for a normal interactive run so the window stays open for
the manual Inspect.exe/NVDA steps.

## Results (run on the dev machine, this session)

| # | Check | Result | How verified |
|---|-------|--------|---------------|
| 1 | Host `RICHEDIT50W` (msftedit.dll) inside WPF via `HwndHost` | **PASS** | Program output: `OK (Check 1): RICHEDIT50W child window created, hwnd=0x23068A` |
| 2 | `ITextDocument2` (TOM2) is queryable | **PASS** | Program output: `PASS (Check 2): ITextDocument2 (TOM2) is queryable from this RichEdit instance.` — confirms `IID_ITextDocument2 = {01C25500-4268-11D1-883A-3C8B00C10000}` is correct on this machine's in-box `msftedit.dll` |
| 3 | OS's generic Win32 UIA proxy attaches with zero custom code | **NOT YET VERIFIED** | Needs a human running Inspect.exe / Accessibility Insights against the window *before* clicking "Run TOM + provider checks" — see Manual steps below |
| 4 | Insert/format text via TOM, read it back | **PASS** | Program output: `PASS (Check 4): TOM insert/format/read-back round-tripped correctly. Window text after insert: "Spike paragraph one.\rSpike paragraph two.\r"` — both `Font.Bold` and `Para.Alignment` round-tripped too |
| 5 | Custom server-side `IRawElementProviderSimple`/`ITextProvider` overrides the OS proxy; `GetAttributeValue` can answer `StyleName` | **PARTLY VERIFIED** | The `WM_GETOBJECT` handler and provider registration compile and run without throwing (see `RichEditHwndHost.WndProc`), so the server-side plumbing is sound. Whether an actual AT client sees *our* provider instead of the generic one, and whether it reads back `"SpikeStyle"` for `StyleName`, needs Inspect.exe/NVDA — see Manual steps below |

**3 of 5 checks are concretely proven on real hardware, not simulated.** The
two outstanding ones (3 and the AT-client-visible half of 5) are exactly the
ones that need an actual accessibility inspection tool attached — something
this text-only environment cannot drive. They're the last gate before
declaring Phase 0 fully green.

## Manual steps to close out Checks 3 and 5

1. Run the spike **without** `SCANMASTER_SPIKE_AUTOCLOSE` set, so the window
   stays open.
2. Open Inspect.exe (ships with the Windows SDK) or Accessibility Insights
   for Windows.
3. Hover/select the RichEdit box in the spike window **before** clicking
   "Run TOM + provider checks". Note the `ProviderDescription` — it should
   show some Win32 proxy already answering with zero custom code from us.
   This is Check 3.
4. Click "Run TOM + provider checks" in the spike window.
5. Re-inspect the same control. If `ProviderDescription` now mentions
   `ScanMaster.RichEditSpike` (our assembly) instead of the generic Win32
   proxy, the server-side override worked.
6. In Inspect's Text pattern view (or Accessibility Insights' equivalent),
   read the `StyleName` text attribute off the document range. It should
   read `"SpikeStyle"` — the hardcoded proof-of-concept value from
   `SpikeTextRangeProvider.GetAttributeValue`.
7. If you have NVDA installed, as a bonus real-world check: turn on NVDA's
   "Report style" formatting setting, focus the RichEdit box, and see
   whether NVDA speaks anything related to style when the caret is in it.
   (The spike doesn't wire up caret-driven attribute changes — that's
   Phase 3 — so don't expect NVDA to say "SpikeStyle" specifically; the
   goal here is just confirming NVDA's own provider discovery finds our
   custom provider at all, the same way Inspect.exe does in step 5.)

## Scoping notes / things a future session should know

- **TOM interop uses `dynamic` (IDispatch late-binding)**, not hand-declared
  `[ComImport]` interfaces for `ITextDocument`/`ITextRange`/`ITextFont`/
  `ITextPara`. Those are large dual interfaces (`ITextRange` alone has
  ~90 members) — transcribing every vtable slot's exact signature from
  memory for a feasibility spike was judged too risky (a single wrong slot
  silently corrupts every call after it). `dynamic` sidesteps that entirely
  by resolving members by name via `IDispatch::Invoke`. This is measurably
  slower than early-bound interop and **should not carry over to the real
  Phase 1 implementation** — use a verified `.tlb`-based interop assembly
  or carefully cross-checked `[ComImport]` declarations there instead.
- **`UIA_StyleNameAttributeId` (40034) has no named field on the managed
  `TextPatternIdentifiers` class** — confirmed while building this spike
  (compile error until switched to the raw numeric ID). Only the more
  common attributes (`FontNameAttribute`, `IsItalicAttribute`, etc.) have
  named wrappers. Phase 3 needs to use the raw ID the same way.
  `SpikeTextRangeProvider.cs` documents this.
- **Only `ITextDocument`/`ITextDocument2` were verified**, not
  `ITextRange2`/`ITextFont2`/`ITextPara2` specifically (the spike stayed on
  TOM v1's `ITextRange`/`ITextFont`/`ITextPara` for the actual
  insert/format/read-back, since those are simpler and well documented; TOM2
  was only checked for queryability). Phase 1 should confirm which TOM2-only
  members (if any) are actually needed before assuming full TOM2 method
  parity — per the earlier research, full TOM2 is technically an
  Office-2013-era ("RichEdit 8") feature, and in-box `msftedit.dll` v4.1 only
  guarantees "basic" TOM2.
