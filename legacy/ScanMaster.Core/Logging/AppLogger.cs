// Thread-safe rotating file logger for ScanMaster.
//
// Usage:
//   AppLogger.Initialize(logDirectory);   // call once at startup
//   AppLogger.Info("Import", "Opened {0}", path);
//   AppLogger.Warn("Speech", "Voice not found: {0}", voice);
//   AppLogger.Error("Prefs", ex, "Failed to load preferences");
//   AppLogger.Shutdown();                  // flush & close on exit
//
// Rotation: on Initialize(), if scanmaster.log already exists it is
// renamed to scanmaster.old (overwriting any previous .old), then a
// fresh scanmaster.log is created for this session.

using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.Threading;

namespace ScanMaster.Core.Logging;

public static class AppLogger
{
    // Ordinal order is the verbosity ladder: IoTrace is the most verbose
    // (logs actual data flowing through an operation — e.g. per-block input
    // text and output sample counts/timing during audio export), Off is a
    // sentinel used only as a MinLevel value to disable logging entirely
    // (including errors — an explicit user choice, not a bug). The filter
    // in Log() is unchanged from before IoTrace/Off existed: an entry logs
    // if its own Level is >= MinLevel.
    public enum Level { IoTrace, Debug, Info, Warn, Error, Off }

    /// <summary>Maps the persisted prefs.log_level tag ("off"/"info"/"debug"/
    /// "iotrace") to a Level, defaulting to Info for anything unrecognised
    /// (including an absent/legacy setting — callers handle the pre-v2.15.44
    /// prefs.debug_logging bool fallback themselves before calling this).</summary>
    public static Level LevelFromTag(string? tag) => tag switch
    {
        "off"     => Level.Off,
        "debug"   => Level.Debug,
        "iotrace" => Level.IoTrace,
        _         => Level.Info,
    };

    private static BlockingCollection<string>? _queue;
    private static Thread?                     _writer;
    private static StreamWriter?               _sw;
    private static volatile bool               _running;

    /// <summary>Minimum level to write (default Info).</summary>
    public static Level MinLevel { get; set; } = Level.Info;

    // -----------------------------------------------------------------
    // Initialise — call once at application start.
    // -----------------------------------------------------------------

    public static void Initialize(string logDirectory)
    {
        try
        {
            Directory.CreateDirectory(logDirectory);
            var logPath = Path.Combine(logDirectory, "scanmaster.log");
            var oldPath = Path.Combine(logDirectory, "scanmaster.old");

            // Rotate: previous session's log becomes .old
            if (File.Exists(logPath))
            {
                if (File.Exists(oldPath)) File.Delete(oldPath);
                File.Move(logPath, oldPath);
            }

            _sw = new StreamWriter(logPath, append: false) { AutoFlush = false };
        }
        catch
        {
            // If we can't open the log file, fall back to Console so we
            // still get output without crashing the application.
            _sw = null;
        }

        _queue   = new BlockingCollection<string>(4096);
        _running = true;

        _writer = new Thread(WriterLoop)
        {
            Name         = "AppLogger",
            IsBackground = true,  // won't prevent process exit
        };
        _writer.Start();

        Info("Logger", "──── ScanMaster started  {0}  ────", DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss"));
    }

    // -----------------------------------------------------------------
    // Shutdown — flush the queue and close the file.
    // -----------------------------------------------------------------

    public static void Shutdown()
    {
        if (_queue is null) return;
        Info("Logger", "──── ScanMaster shutting down ────");
        _queue.CompleteAdding();
        _writer?.Join(TimeSpan.FromSeconds(3));
        _sw?.Flush();
        _sw?.Dispose();
        _sw      = null;
        _running = false;
    }

    // -----------------------------------------------------------------
    // Logging methods
    // -----------------------------------------------------------------

    public static void IoTrace(string category, string message, params object?[] args)
        => Log(Level.IoTrace, category, null, message, args);

    public static void Debug(string category, string message, params object?[] args)
        => Log(Level.Debug, category, null, message, args);

    public static void Info(string category, string message, params object?[] args)
        => Log(Level.Info, category, null, message, args);

    public static void Warn(string category, string message, params object?[] args)
        => Log(Level.Warn, category, null, message, args);

    public static void Error(string category, string message, params object?[] args)
        => Log(Level.Error, category, null, message, args);

    public static void Error(string category, Exception ex, string message, params object?[] args)
        => Log(Level.Error, category, ex, message, args);

    public static void Warn(string category, Exception ex, string message, params object?[] args)
        => Log(Level.Warn, category, ex, message, args);

    // -----------------------------------------------------------------
    // Timing — wraps a unit of work and logs its elapsed time on Dispose.
    // Used to answer "what is taking so long" for slow operations (e.g.
    // per-block audio rendering) without littering call sites with manual
    // Stopwatch code. Skips starting the Stopwatch entirely when the level
    // wouldn't pass the current filter, so it's cheap to leave wrapped
    // around a hot per-block loop even when tracing is off.
    // -----------------------------------------------------------------

    public static IDisposable TimeScope(string category, string label, Level level = Level.IoTrace)
        => level >= MinLevel ? new TimingScope(category, label, level) : NullScope.Instance;

    private sealed class TimingScope : IDisposable
    {
        private readonly string _category;
        private readonly string _label;
        private readonly Level  _level;
        private readonly Stopwatch _sw = Stopwatch.StartNew();

        public TimingScope(string category, string label, Level level)
        {
            _category = category;
            _label    = label;
            _level    = level;
        }

        public void Dispose()
        {
            _sw.Stop();
            Log(_level, _category, null, "{0} took {1}ms", new object?[] { _label, _sw.ElapsedMilliseconds });
        }
    }

    private sealed class NullScope : IDisposable
    {
        public static readonly NullScope Instance = new();
        public void Dispose() { }
    }

    // -----------------------------------------------------------------
    // Core
    // -----------------------------------------------------------------

    private static void Log(Level level, string category, Exception? ex,
                            string message, object?[] args)
    {
        if (level < MinLevel) return;
        if (_queue is null || _queue.IsAddingCompleted) return;

        try
        {
            var text = args.Length > 0
                ? string.Format(message, args)
                : message;

            var line = $"{DateTime.Now:yyyy-MM-dd HH:mm:ss.fff}  {LevelTag(level)}  [{category}]  {text}";

            if (ex is not null)
            {
                // Append the full exception chain on subsequent lines, indented.
                var sb = new System.Text.StringBuilder();
                sb.AppendLine(line);
                var e = ex;
                while (e is not null)
                {
                    sb.AppendLine($"    {e.GetType().Name}: {e.Message}");
                    if (!string.IsNullOrEmpty(e.StackTrace))
                        foreach (var l in e.StackTrace.Split('\n'))
                            sb.AppendLine($"      {l.TrimEnd()}");
                    e = e.InnerException;
                    if (e is not null) sb.AppendLine("    --- caused by ---");
                }
                _queue.TryAdd(sb.ToString().TrimEnd());
            }
            else
            {
                _queue.TryAdd(line);
            }
        }
        catch { /* never throw from logger */ }
    }

    private static string LevelTag(Level l) => l switch
    {
        Level.Debug => "DBG",
        Level.Info  => "INF",
        Level.Warn  => "WRN",
        Level.Error => "ERR",
        _           => "   ",
    };

    // -----------------------------------------------------------------
    // Background writer loop
    // -----------------------------------------------------------------

    private static void WriterLoop()
    {
        try
        {
            foreach (var line in _queue!.GetConsumingEnumerable())
            {
                try
                {
                    if (_sw is not null)
                    {
                        _sw.WriteLine(line);
                        // Flush after every line so a UI-thread freeze never strands
                        // the most recent log entries in the StreamWriter's buffer.
                        // Each line is small; flush cost is negligible vs the value
                        // of seeing exactly where the app got stuck.
                        _sw.Flush();
                    }
                    else
                    {
                        Console.WriteLine(line);
                    }
                }
                catch { /* ignore individual write failures */ }
            }
        }
        catch { /* queue disposed */ }
        finally
        {
            try { _sw?.Flush(); } catch { }
        }
    }
}
