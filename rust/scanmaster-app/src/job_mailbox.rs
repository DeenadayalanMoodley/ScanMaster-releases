//! Hand-offs from background jobs to the window (audit section 5.1).
//!
//! A job finishes on its own thread and has to give its result to the window's thread. This
//! used to be one `Mutex<Option<T>>` per kind of result plus a posted message: if a second job
//! finished before the window had read the first result, the second overwrote the first and the
//! first was lost without a trace (two saves, two message boxes, two files opened at once).
//!
//! [`Mailbox`] keeps every result, in order; each result still has its own posted message, so
//! the window takes exactly one per message, as before. [`JobGate`] is for jobs where only the
//! newest matters (a second check for updates replaces the first): each job takes a number when
//! it starts, and a result carrying a number that is no longer the newest is dropped.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Results waiting for the window, oldest first.
pub struct Mailbox<T> {
    items: Mutex<VecDeque<T>>,
}

impl<T> Mailbox<T> {
    pub const fn new() -> Self {
        Self { items: Mutex::new(VecDeque::new()) }
    }

    /// Adds a result. A poisoned lock (a thread panicked holding it) still works: the queue
    /// itself is never left half-changed.
    pub fn post(&self, value: T) {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).push_back(value);
    }

    /// The oldest waiting result.
    pub fn take(&self) -> Option<T> {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }

    pub fn is_empty(&self) -> bool {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }
}

/// Numbers jobs so a late result from a job that has been replaced can be told from the current.
pub struct JobGate {
    newest: AtomicU64,
}

impl JobGate {
    pub const fn new() -> Self {
        Self { newest: AtomicU64::new(0) }
    }

    /// Starts a job; its number is the newest from now on, which makes every earlier job stale.
    pub fn begin(&self) -> u64 {
        self.newest.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Makes every job started so far stale (a cancel).
    pub fn cancel(&self) {
        self.newest.fetch_add(1, Ordering::SeqCst);
    }

    pub fn is_current(&self, job: u64) -> bool {
        self.newest.load(Ordering::SeqCst) == job
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_result_is_kept_in_order() {
        let box_: Mailbox<&str> = Mailbox::new();
        assert!(box_.is_empty());
        box_.post("first");
        box_.post("second");
        assert!(!box_.is_empty());
        assert_eq!(box_.take(), Some("first"), "the second must not overwrite the first");
        assert_eq!(box_.take(), Some("second"));
        assert_eq!(box_.take(), None);
    }

    #[test]
    fn results_from_many_threads_are_all_delivered() {
        static BOX: Mailbox<u32> = Mailbox::new();
        let threads: Vec<_> = (0..8).map(|t| std::thread::spawn(move || (0..50).for_each(|i| BOX.post(t * 100 + i)))).collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let mut got = Vec::new();
        while let Some(v) = BOX.take() {
            got.push(v);
        }
        assert_eq!(got.len(), 400);
        got.sort();
        got.dedup();
        assert_eq!(got.len(), 400, "no result lost or repeated");
    }

    #[test]
    fn only_the_newest_job_is_current() {
        let gate = JobGate::new();
        let first = gate.begin();
        assert!(gate.is_current(first));
        let second = gate.begin();
        assert!(!gate.is_current(first), "the replaced job's late result is dropped");
        assert!(gate.is_current(second));
        gate.cancel();
        assert!(!gate.is_current(second), "a cancel makes the running job stale");
    }
}
