//! How a parallel run ends: the one place that decides between "cancelled", "disk or platform
//! problem" and "some pieces failed".
//!
//! Both engines (Sophon chunks, Kuro files) run many tasks at once and must end in exactly one
//! of those states, with the same precedence:
//!
//! 1. the caller's cancel flag (checked by the engine itself, before [`FailureLedger::settle`]);
//! 2. a **fatal** error (our own disk, no space): recorded at once, and the
//!    run stops, because trying other pieces cannot help;
//! 3. **piece failures** (bad bytes, CDN trouble): counted, the first one kept for the message; the
//!    run stops once `limit` of them failed for good (the network is probably simply down).
//!
//! A cancelled task is never a failure. Nothing here ever turns a failure into success.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::error::InstallError;

#[derive(Debug)]
pub(crate) struct FailureLedger {
    stop: AtomicBool,
    failures: AtomicUsize,
    first: Mutex<Option<String>>,
    fatal: Mutex<Option<InstallError>>,
    limit: usize,
}

/// How a run that was not cancelled ended badly.
#[derive(Debug)]
pub(crate) enum Settled {
    /// A disk error: report it as is.
    Fatal(InstallError),
    /// `count` pieces failed; `first` is the message of the first one.
    Failed { count: u64, first: String },
}

impl FailureLedger {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            stop: AtomicBool::new(false),
            failures: AtomicUsize::new(0),
            first: Mutex::new(None),
            fatal: Mutex::new(None),
            limit,
        }
    }

    /// A fatal error or too many failures asked every task to stop.
    pub(crate) fn should_stop(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Account for one failed task. `label` prefixes the log line of a piece failure.
    pub(crate) fn record(&self, error: InstallError, label: impl std::fmt::Display) {
        match error {
            InstallError::Cancelled => {}
            InstallError::Io { .. } | InstallError::NoSpace { .. } => {
                let mut fatal = self.fatal.lock().unwrap_or_else(PoisonError::into_inner);
                fatal.get_or_insert(error);
                self.stop.store(true, Ordering::SeqCst);
            }
            other => {
                tracing::warn!("{label}: {other}");
                self.first
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_or_insert_with(|| other.to_string());
                if self.failures.fetch_add(1, Ordering::SeqCst) + 1 >= self.limit {
                    self.stop.store(true, Ordering::SeqCst);
                }
            }
        }
    }

    /// The verdict once every task has finished: `None` when nothing failed. A fatal error wins
    /// over piece failures.
    pub(crate) fn settle(&self) -> Option<Settled> {
        let fatal = self
            .fatal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(error) = fatal {
            return Some(Settled::Fatal(error));
        }
        let count = self.failures.load(Ordering::Relaxed);
        (count > 0).then(|| Settled::Failed {
            count: count as u64,
            first: self
                .first
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
                .unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bad_bytes() -> InstallError {
        InstallError::InvalidData("bad chunk".into())
    }

    #[test]
    fn a_clean_run_settles_to_nothing_and_cancels_are_not_failures() {
        let ledger = FailureLedger::new(3);
        ledger.record(InstallError::Cancelled, "t");
        assert!(!ledger.should_stop());
        assert!(ledger.settle().is_none());
    }

    #[test]
    fn piece_failures_are_counted_and_stop_the_run_at_the_limit() {
        let ledger = FailureLedger::new(2);
        ledger.record(bad_bytes(), "t");
        assert!(!ledger.should_stop());
        ledger.record(InstallError::Network("down".into()), "t");
        assert!(ledger.should_stop());
        match ledger.settle() {
            Some(Settled::Failed { count, first }) => {
                assert_eq!(count, 2);
                assert!(first.contains("bad chunk"), "{first}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_disk_error_stops_at_once_and_wins_over_piece_failures() {
        let ledger = FailureLedger::new(8);
        ledger.record(bad_bytes(), "t");
        ledger.record(
            InstallError::io("writing", std::io::Error::other("disk")),
            "t",
        );
        assert!(ledger.should_stop());
        assert!(matches!(
            ledger.settle(),
            Some(Settled::Fatal(InstallError::Io { .. }))
        ));
    }
}
