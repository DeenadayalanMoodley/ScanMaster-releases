// IDisposable wrapper around Process.PriorityClass + Thread.Priority so the
// previous values are always restored on every exit path — including
// unhandled exceptions, abandoned dialog closes, and Task.Run scheduling
// failures. Replaces the older try/finally dance in AudioExporter callers
// that could leave the whole process stuck at Idle / High if anything
// threw before the finally ran.
//
// Usage:
//
//     using var _ = ProcessPriorityScope.Apply(tuning);
//     exporter.Export(...);
//
// On Dispose() the original PriorityClass and ThreadPriority captured at
// Apply() are restored. Disposal is idempotent — extra calls are no-ops.

using System;
using System.Diagnostics;
using System.Threading;

namespace ScanMaster.Core.Audio;

public sealed class ProcessPriorityScope : IDisposable
{
    private readonly Process              _proc;
    private readonly ProcessPriorityClass _prevProc;
    private readonly ThreadPriority       _prevThread;
    private bool                          _disposed;

    private ProcessPriorityScope(Process proc, ProcessPriorityClass prevProc, ThreadPriority prevThread)
    {
        _proc       = proc;
        _prevProc   = prevProc;
        _prevThread = prevThread;
    }

    /// <summary>Applies the given priority tuning and returns a scope whose
    /// Dispose restores the originals. Failures to set the priority are
    /// swallowed (e.g. an unprivileged process can't move to RealTime) — the
    /// scope still tracks the previous values so the restore is a no-op
    /// rather than throwing.</summary>
    public static ProcessPriorityScope Apply(PriorityTuning tuning)
    {
        var proc = Process.GetCurrentProcess();
        ProcessPriorityClass prevProc;
        try { prevProc = proc.PriorityClass; }
        catch { prevProc = ProcessPriorityClass.Normal; }
        var prevThread = Thread.CurrentThread.Priority;

        try { proc.PriorityClass = tuning.ProcClass; } catch { /* requires no special rights for typical levels */ }
        try { Thread.CurrentThread.Priority = tuning.ThreadPrio; } catch { }

        return new ProcessPriorityScope(proc, prevProc, prevThread);
    }

    /// <summary>Forces the current process priority back to Normal. Called by
    /// App.OnExit as a defensive safety net so a future ScanMaster launch
    /// never inherits a corrupted priority from a previous abnormal shutdown.</summary>
    public static void ForceNormal()
    {
        try { Process.GetCurrentProcess().PriorityClass = ProcessPriorityClass.Normal; } catch { }
        try { Thread.CurrentThread.Priority = ThreadPriority.Normal; } catch { }
    }

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        try { _proc.PriorityClass = _prevProc; } catch { }
        try { Thread.CurrentThread.Priority = _prevThread; } catch { }
    }
}
