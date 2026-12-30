//! What every installation method can do, independent of where the game comes from.
//!
//! A *method* is a way of turning remote release data into files on disk (see [`crate::chunked`]
//! and [`crate::indexed`]). Callers pick one from their own game data, bind it to its job with
//! [`Bound`] and drive it through [`Installable`], so adding a method does not add a branch to the
//! caller. Another crate can implement [`Installable`] for a method of its own.
//!
//! An implementation that writes a game directory must hold [`crate::exclusive::acquire`] for its
//! slot while writing, stage unfinished files under [`crate::layout::DOWNLOADING_DIR`] and poll
//! `ctx.cancel`. Delta patching is not an `Installable`: it needs the installed version and
//! only updates (see [`crate::delta`]).

use std::future::Future;
use std::path::Path;
use std::pin::Pin;

use crate::error::{InstallError, Result};
use crate::progress::JobContext;

/// What can be asked of a method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// Install, update or resume.
    Install,
    /// Verify everything, trusting no stored state, and fix what differs.
    Repair,
    /// Download what a later update needs without touching the game.
    Preload,
    /// Read-only: measure what an install would download.
    Plan,
}

impl Operation {
    /// Whether the operation modifies the installed game files.
    pub fn writes_game(self) -> bool {
        matches!(self, Self::Install | Self::Repair)
    }

    /// Stable lower-case name, used in logs and journal headers.
    pub fn name(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Repair => "repair",
            Self::Preload => "preload",
            Self::Plan => "plan",
        }
    }
}

/// The result every method can report. Method-specific counters stay in each `Outcome`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub files: u64,
    pub bytes_total: u64,
    pub bytes_missing: u64,
    pub bytes_fetched: u64,
    pub files_pruned: u64,
}

/// The future [`Installable::execute`] returns.
pub type ExecuteFuture<'a> = Pin<Box<dyn Future<Output = Result<Summary>> + Send + 'a>>;

/// One installable piece of a game, with the method that installs it. Object safe.
pub trait Installable: Send + Sync {
    /// The operations this method supports.
    fn operations(&self) -> &'static [Operation];

    fn supports(&self, operation: Operation) -> bool {
        self.operations().contains(&operation)
    }

    /// Run `operation` on `game_dir`. An unsupported operation fails without side effects
    /// (see [`unsupported`]).
    fn execute<'a>(
        &'a self,
        operation: Operation,
        game_dir: &'a Path,
        ctx: &'a JobContext,
    ) -> ExecuteFuture<'a>;
}

/// The error for an operation a method does not have.
pub fn unsupported(operation: Operation) -> InstallError {
    InstallError::InvalidData(format!(
        "this installation method does not support {}",
        operation.name()
    ))
}

/// A method's installer bound to the job it should run.
#[derive(Debug, Clone)]
pub struct Bound<I, J> {
    pub installer: I,
    pub job: J,
}

impl<I, J> Bound<I, J> {
    pub fn new(installer: I, job: J) -> Self {
        Self { installer, job }
    }
}
