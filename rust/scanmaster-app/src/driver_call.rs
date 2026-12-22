//! A call into a scanner driver that may never come back, run so that waiting for it can end.
//!
//! A Windows scanner driver call (WIA) is one blocking call with nothing to cancel it by: a driver
//! that hangs would hang the scan for good, and Cancel could only act between pages. The call is run
//! on a thread of its own, which the caller waits on in small steps, so that
//!
//! - Cancel ends the wait at once,
//! - a call that does not finish in time is given up on, and
//! - the rest of the program is left in a good state: the call keeps its own thread (and its own COM
//!   apartment, which the caller sets up inside `work`), nothing it holds is shared, and whatever it
//!   returns after being given up on is dropped.
//!
//! The thread itself cannot be stopped; it is counted in [`abandoned_calls`] until the driver lets go,
//! so a later scan that finds the scanner busy can say why.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a call may take, in its two parts: reaching the scanner and setting it up, then the
/// transfer of the page (which a slow scanner at a high resolution really does take minutes for).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub setup: Duration,
    pub transfer: Duration,
}

/// Set by the call when it moves from setting up to the transfer, which has the longer limit.
#[derive(Default)]
pub(crate) struct Phase(AtomicBool);

impl Phase {
    pub fn transfer_started(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Outcome<T> {
    Done(T),
    /// The caller asked to stop: the wait ended, the call may still be running.
    Cancelled,
    /// The call took longer than the limit of the part it was in.
    TimedOut(Duration),
}

/// Calls given up on that the driver has not yet let go of.
static ABANDONED: AtomicIsize = AtomicIsize::new(0);

/// How many calls given up on are still running (a scanner may stay busy until they end).
pub(crate) fn abandoned_calls() -> usize {
    ABANDONED.load(Ordering::SeqCst).max(0) as usize
}

const RUNNING: u8 = 0;
const GIVEN_UP: u8 = 1;
const FINISHED: u8 = 2;

/// Runs `work` on its own thread and waits for it, stopping when `cancel` is set or a limit passes.
pub(crate) fn run_limited<T: Send + 'static>(cancel: &AtomicBool, limits: Limits, work: impl FnOnce(&Phase) -> T + Send + 'static) -> Outcome<T> {
    let (sender, receiver) = channel();
    let state = Arc::new(AtomicU8::new(RUNNING));
    let phase = Arc::new(Phase::default());
    let (thread_state, thread_phase) = (state.clone(), phase.clone());
    let spawned = std::thread::Builder::new().name("scanmaster-scanner-call".into()).spawn(move || {
        let result = work(&thread_phase);
        // Whoever gave up on this call has counted it; it is no longer running.
        if thread_state.swap(FINISHED, Ordering::SeqCst) == GIVEN_UP {
            ABANDONED.fetch_sub(1, Ordering::SeqCst);
        }
        let _ = sender.send(result);
    });
    if spawned.is_err() {
        // No thread to be had: not worth failing the scan over, but there is nothing to limit.
        return Outcome::TimedOut(Duration::ZERO);
    }

    let mut limit = limits.setup;
    let mut since = Instant::now();
    let mut in_transfer = false;
    loop {
        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(result) => return Outcome::Done(result),
            Err(RecvTimeoutError::Disconnected) => return Outcome::TimedOut(Duration::ZERO),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if !in_transfer && phase.0.load(Ordering::SeqCst) {
            in_transfer = true;
            limit = limits.transfer;
            since = Instant::now();
        }
        let stop = if cancel.load(Ordering::SeqCst) {
            Some(Outcome::Cancelled)
        } else if since.elapsed() >= limit {
            Some(Outcome::TimedOut(limit))
        } else {
            None
        };
        if let Some(outcome) = stop {
            // The call may have ended a moment ago: then its page is not thrown away.
            if let Ok(result) = receiver.try_recv() {
                return Outcome::Done(result);
            }
            if state.compare_exchange(RUNNING, GIVEN_UP, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                ABANDONED.fetch_add(1, Ordering::SeqCst);
                return outcome;
            }
            // Finished between the two looks: the result is on its way.
            if let Ok(result) = receiver.recv_timeout(Duration::from_secs(1)) {
                return Outcome::Done(result);
            }
            return outcome;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Limits = Limits { setup: Duration::from_millis(300), transfer: Duration::from_secs(5) };

    /// The count of calls given up on is shared by the whole program, so the tests that give up on one
    /// run one at a time.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn a_call_that_finishes_gives_its_answer() {
        let cancel = AtomicBool::new(false);
        assert_eq!(run_limited(&cancel, SHORT, |_| 7), Outcome::Done(7));
    }

    #[test]
    fn a_call_that_hangs_is_given_up_on_at_the_limit() {
        let _serial = one_at_a_time();
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let outcome = run_limited(&cancel, SHORT, |_| std::thread::sleep(Duration::from_secs(3)));
        assert_eq!(outcome, Outcome::TimedOut(SHORT.setup));
        assert!(started.elapsed() < Duration::from_millis(900), "{:?}", started.elapsed());
    }

    #[test]
    fn cancel_ends_the_wait_at_once_even_in_a_long_transfer() {
        let _serial = one_at_a_time();
        let cancel = Arc::new(AtomicBool::new(false));
        let setter = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            setter.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let outcome = run_limited(&cancel, SHORT, |phase| {
            phase.transfer_started();
            std::thread::sleep(Duration::from_secs(3));
        });
        assert_eq!(outcome, Outcome::Cancelled);
        assert!(started.elapsed() < Duration::from_millis(700), "{:?}", started.elapsed());
    }

    #[test]
    fn the_transfer_has_its_own_longer_limit() {
        let _serial = one_at_a_time();
        let cancel = AtomicBool::new(false);
        // Setup would be over at 300 ms; the call is in its transfer by then and takes 700 ms.
        let outcome = run_limited(&cancel, SHORT, |phase| {
            phase.transfer_started();
            std::thread::sleep(Duration::from_millis(700));
            "page"
        });
        assert_eq!(outcome, Outcome::Done("page"));
        let tight = Limits { setup: Duration::from_millis(300), transfer: Duration::from_millis(200) };
        let outcome = run_limited(&cancel, tight, |phase| {
            phase.transfer_started();
            std::thread::sleep(Duration::from_secs(2));
        });
        assert_eq!(outcome, Outcome::TimedOut(tight.transfer));
    }

    /// The count of calls the driver still holds goes up when one is given up on and back down when it ends.
    #[test]
    fn a_call_given_up_on_is_counted_until_it_ends() {
        let _serial = one_at_a_time();
        let cancel = AtomicBool::new(false);
        let before = abandoned_calls();
        let limits = Limits { setup: Duration::from_millis(100), transfer: Duration::from_secs(5) };
        let _ = run_limited(&cancel, limits, |_| std::thread::sleep(Duration::from_millis(600)));
        assert!(abandoned_calls() > before, "counted while it runs");
        let deadline = Instant::now() + Duration::from_secs(5);
        while abandoned_calls() > before && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(abandoned_calls(), before, "and not counted once it has ended");
    }

    /// A scan that comes after one that was given up on works: the new call has a thread of its own.
    #[test]
    fn a_later_call_is_not_held_up_by_one_given_up_on() {
        let _serial = one_at_a_time();
        let cancel = AtomicBool::new(false);
        let limits = Limits { setup: Duration::from_millis(100), transfer: Duration::from_secs(5) };
        let _ = run_limited(&cancel, limits, |_| std::thread::sleep(Duration::from_secs(2)));
        assert_eq!(run_limited(&cancel, SHORT, |_| "next"), Outcome::Done("next"));
    }
}
