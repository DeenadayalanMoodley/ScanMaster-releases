//! Runs another program (Pandoc, hh.exe, Docling, ...) and waits for it safely.
//!
//! What the single-purpose waits it replaces got wrong: they read the program's error
//! output only after it had exited, so a program that wrote a lot of it filled the pipe and
//! stopped, and was then reported as having timed out; some had no deadline at all; and
//! killing the program left what it had started still running.
//!
//! Here the output is read while the program runs (and kept only up to a limit), there is
//! always a deadline, a cancel flag can end the run early, and the program is put in a
//! Windows job that is closed when the run ends so that every program it started goes too.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How much of each of the program's output streams is kept.
const MAX_OUTPUT_BYTES: usize = 1024 * 1024;

pub(crate) struct Finished {
    pub code: Option<i32>,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

pub(crate) enum RunError {
    /// The program could not be started.
    Start(String),
    /// It did not finish in time and was ended, with the output it had written.
    TimedOut { stdout: String, stderr: String },
    /// The cancel flag was set and the program was ended.
    Cancelled,
}

/// A job that ends every process in it when it is closed.
pub(crate) struct KillOnCloseJob(windows::Win32::Foundation::HANDLE);

impl KillOnCloseJob {
    pub(crate) fn new() -> Option<Self> {
        use windows::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        unsafe {
            let job = CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set.is_err() {
                let _ = windows::Win32::Foundation::CloseHandle(job);
                return None;
            }
            Some(Self(job))
        }
    }

    pub(crate) fn add(&self, child: &std::process::Child) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::System::JobObjects::AssignProcessToJobObject;
        unsafe { AssignProcessToJobObject(self.0, windows::Win32::Foundation::HANDLE(child.as_raw_handle())).is_ok() }
    }
}

impl Drop for KillOnCloseJob {
    fn drop(&mut self) {
        // Closing the last handle ends every process still in the job.
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// Reads a stream to its end on its own thread, keeping the first `MAX_OUTPUT_BYTES`.
fn drain(mut stream: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 16 * 1024];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    // Everything is read (so the program is never blocked on a full pipe);
                    // only the start of it is kept.
                    let room = MAX_OUTPUT_BYTES.saturating_sub(kept.len());
                    kept.extend_from_slice(&buffer[..n.min(room)]);
                }
            }
        }
        kept
    })
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Runs `command` (its output is captured, its input is empty) until it exits, `timeout`
/// passes, or `cancel` is set.
pub(crate) fn run(mut command: Command, timeout: Duration, cancel: Option<&AtomicBool>) -> Result<Finished, RunError> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| RunError::Start(e.to_string()))?;
    let job = KillOnCloseJob::new();
    if let Some(job) = &job {
        let _ = job.add(&child);
    }
    let stdout = child.stdout.take().map(drain);
    let stderr = child.stderr.take().map(drain);
    let collect = |out: Option<std::thread::JoinHandle<Vec<u8>>>| out.map(|h| text(h.join().unwrap_or_default())).unwrap_or_default();

    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                // The readers end when the program's own end of the pipes closes. A program it
                // started may still hold them, so give up on the job to release them.
                drop(job);
                return Ok(Finished { code: status.code(), success: status.success(), stdout: collect(stdout), stderr: collect(stderr) });
            }
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                drop(job);
                return Err(RunError::Start(format!("could not wait for the program: {e}")));
            }
        }
        if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
            let _ = child.kill();
            let _ = child.wait();
            drop(job);
            return Err(RunError::Cancelled);
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            drop(job); // ends what the program started too
            return Err(RunError::TimedOut { stdout: collect(stdout), stderr: collect(stderr) });
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(script: &str) -> Command {
        let mut c = Command::new("cmd.exe");
        c.args(["/C", script]);
        c
    }

    #[test]
    fn output_and_the_exit_code_are_returned() {
        let done = run(cmd("echo hello& echo oops 1>&2& exit 3"), Duration::from_secs(20), None).ok().unwrap();
        assert_eq!(done.code, Some(3));
        assert!(!done.success);
        assert!(done.stdout.contains("hello"), "{:?}", done.stdout);
        assert!(done.stderr.contains("oops"), "{:?}", done.stderr);
    }

    /// Real bug this guards against: the error output was read after the program exited, so a
    /// program that wrote more than a pipe holds stopped, and was reported as timed out.
    #[test]
    fn a_program_that_writes_a_great_deal_is_not_blocked() {
        // About 3 MB on each stream.
        let script = "for /L %i in (1,1,40000) do @echo 0123456789012345678901234567890123456789012345678901234567890123456789 & echo 0123456789012345678901234567890123456789012345678901234567890123456789 1>&2";
        let done = run(cmd(script), Duration::from_secs(120), None).ok().expect("it should finish, not block on a full pipe");
        assert!(done.success);
        assert!(done.stdout.len() <= MAX_OUTPUT_BYTES && done.stdout.len() > MAX_OUTPUT_BYTES - 200, "kept {} bytes", done.stdout.len());
        assert!(done.stderr.len() <= MAX_OUTPUT_BYTES);
    }

    #[test]
    fn a_program_that_runs_too_long_is_ended() {
        let started = Instant::now();
        let result = run(cmd("ping -n 30 127.0.0.1 >nul"), Duration::from_millis(600), None);
        assert!(matches!(result, Err(RunError::TimedOut { .. })));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_cancel_flag_ends_the_program() {
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(400));
                cancel.store(true, Ordering::SeqCst);
            });
            run(cmd("ping -n 30 127.0.0.1 >nul"), Duration::from_secs(60), Some(&cancel))
        });
        assert!(matches!(result, Err(RunError::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_missing_program_is_reported_as_not_started() {
        assert!(matches!(run(Command::new(r"C:\no\such\program.exe"), Duration::from_secs(5), None), Err(RunError::Start(_))));
    }

    /// What the program started must go with it: cmd starts a ping that would outlive it.
    #[test]
    fn what_the_program_started_is_ended_with_it() {
        let marker = format!("-n {}", 31 + std::process::id() % 7); // an unusual count to find our own ping by
        let script = format!("start /B ping {marker} 127.0.0.1 >nul & ping -n 30 127.0.0.1 >nul");
        let _ = run(cmd(&script), Duration::from_millis(800), None);
        std::thread::sleep(Duration::from_millis(500));
        let listing = Command::new("wmic").args(["process", "where", "name='PING.EXE'", "get", "commandline"]).output();
        // wmic is gone on newer Windows; where it is absent the check is skipped rather than failed.
        if let Ok(out) = listing {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("CommandLine") {
                assert!(!text.contains(&marker), "a program the run started was left running: {text}");
            }
        }
    }
}
