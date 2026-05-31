// Central path resolver for the ScanMaster portable distribution.
//
// Distribution layout (mirrors the Python version):
//
//   ScanMasterCS\           ← HomeDirectory
//   ├── app\                ← AppContext.BaseDirectory when running from here
//   │   ├── ScanMaster.exe
//   │   └── *.dll / runtimeconfig …
//   ├── tools\
//   │   ├── pandoc\pandoc.exe
//   │   └── tesseract\      (tesseract.exe + tessdata\)
//   ├── help\               (HTML help pages)
//   └── scan_master.db      (preferences, written at run time)
//
// When the app runs from the debug build folder, HomeDirectory == AppContext.BaseDirectory
// and tools/help are expected alongside the exe (no app\ subdirectory).

using System;
using System.IO;

namespace ScanMaster.Core;

public static class AppPaths
{
    // The "home" directory: contains tools\ and help\ and the DB.
    // In the portable dist this is the parent of the app\ subfolder.
    // In a dev/debug build it is the same as AppContext.BaseDirectory.
    public static string HomeDirectory { get; } = FindHome();

    private static string FindHome()
    {
        var appBase = AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar);

        // Check if this is the app\ subfolder: parent must have tools\ or help\.
        var parent = Path.GetFullPath(Path.Combine(appBase, ".."));
        if (Directory.Exists(Path.Combine(parent, "tools")) ||
            Directory.Exists(Path.Combine(parent, "help")) ||
            File.Exists(Path.Combine(parent, "ScanMaster.bat")))
            return parent;

        // Fall back: running in-place (debug / standalone)
        return appBase;
    }

    // Preferences database path (always at HomeDirectory level)
    public static string PreferencesDbPath
        => Path.Combine(HomeDirectory, "scan_master.db");

    // Help pages directory
    public static string HelpDirectory
        => Path.Combine(HomeDirectory, "help");

    // Locate an optional external tool (pandoc, tesseract, …).
    // Search order:
    //   1. tools\<name>\<name>.exe       (dedicated subfolder — preferred)
    //   2. tools\<name>.exe              (flat layout)
    //   3. <name>  (system PATH — callers must handle FileNotFoundException)
    public static string FindTool(string name)
    {
        var toolsDir = Path.Combine(HomeDirectory, "tools");

        // 1. tools\<name>\<name>.exe
        var subFolder = Path.Combine(toolsDir, name, $"{name}.exe");
        if (File.Exists(subFolder)) return subFolder;

        // 2. tools\<name>.exe
        var flat = Path.Combine(toolsDir, $"{name}.exe");
        if (File.Exists(flat)) return flat;

        // 3. System PATH — caller decides what to do if not found
        return name;
    }

    // Tesseract tessdata directory: tools\tesseract\tessdata\
    public static string TessDataDirectory
        => Path.Combine(HomeDirectory, "tools", "tesseract", "tessdata");

    // Hunspell dictionaries: tools\dictionaries\<lang>\
    public static string DictionaryDirectory(string lang)
        => Path.Combine(HomeDirectory, "tools", "dictionaries", lang);

    // PaddleOCR portable environment: tools\paddleocr\
    // Contains an embeddable Python distribution with paddleocr installed.
    public static string PaddleOcrDirectory
        => Path.Combine(HomeDirectory, "tools", "paddleocr");

    // Portable Python interpreter bundled with PaddleOCR; falls back to system python.
    public static string PaddlePython
    {
        get
        {
            var bundled = Path.Combine(PaddleOcrDirectory, "python.exe");
            return File.Exists(bundled) ? bundled : "python";
        }
    }

    // Shipped OCR helper script; if absent, PaddleOcrEngine writes one to %TEMP%.
    public static string PaddleHelperScript
        => Path.Combine(PaddleOcrDirectory, "sm_paddle_ocr_helper.py");
}
