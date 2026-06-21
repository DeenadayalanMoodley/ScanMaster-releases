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
using System.IO;
using System.Threading;

namespace ScanMaster.Core.Logging;

public static class AppLogger
{
    public enum Level { Debug, Info, Warn, Error }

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
