// Pre-downloads every PaddleOCR language model into a target directory so the
// Inno Setup installer can ship them. Mirrors the language list used by
// ScanMaster.Core.Ocr.LanguagePackManager.
//
// Usage:
//   dotnet run --project installer/stage-paddle-models -- <destination-dir>

using Sdcb.PaddleOCR.Models.Online;

var dest = args.Length > 0
    ? args[0]
    : Path.Combine(AppContext.BaseDirectory, "models");
Directory.CreateDirectory(dest);
Settings.GlobalModelDirectory = dest;
Console.WriteLine($"Staging PaddleOCR models into: {dest}");

(string Code, OnlineFullModels Model)[] all =
{
    ("en",          OnlineFullModels.EnglishV5),
    ("ch",          OnlineFullModels.ChineseV5),
    ("chinese_cht", OnlineFullModels.TraditionalChineseV3),
    ("japan",       OnlineFullModels.JapanV4),
    ("korean",      OnlineFullModels.KoreanV5),
    ("arabic",      OnlineFullModels.ArabicV5),
    ("latin",       OnlineFullModels.LatinV5),
    ("cyrillic",    OnlineFullModels.CyrillicV5),
    ("eslav",       OnlineFullModels.EastSlavicV5),
    ("devanagari",  OnlineFullModels.DevanagariV5),
    ("greek",       OnlineFullModels.GreekV5),
    ("tamil",       OnlineFullModels.TamilV5),
    ("telugu",      OnlineFullModels.TeluguV5),
    ("thai",        OnlineFullModels.ThaiV5),
    ("kannadda",    OnlineFullModels.KannadaV4),
};

int ok = 0, fail = 0;
foreach (var (code, model) in all)
{
    Console.Write($"[{++ok + fail}/{all.Length}] {code,-12} ... ");
    try
    {
        _ = await model.DownloadAsync();
        Console.WriteLine("done");
    }
    catch (Exception ex)
    {
        fail++; ok--;
        Console.WriteLine($"FAILED ({ex.Message})");
    }
}
Console.WriteLine($"\nStaged {ok} / {all.Length} model bundles. Failures: {fail}");
return fail == 0 ? 0 : 1;
