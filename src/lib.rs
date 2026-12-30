//! # ichigo-installer
//!
//! Everything Ichigo needs to put files on disk and keep them healthy.
//!
//! The crate is built around four reusable pieces that every kind of install shares:
//!
//! | module | job |
//! | --- | --- |
//! | [`download`] | resumable, retrying, checksum-verified file download |
//! | [`archive`] | path-safe tar.{xz,gz,zst} / zip extraction with progress |
//! | [`state`] | "complete and ready" vs "needs (re)installing" markers |
//! | [`game`] | on-disk state of a game directory: ready / resumable / not installed |
//! | [`progress`] | cancellation ([`CancelToken`]) and progress ([`Progress`]) for the UI |
//! | [`layout`] | every on-disk name the crate reads or writes, and the path-safety rules |
//! | [`preload`] | game-level pre-download life cycle (shared by every method) |
//! | [`validate`] | input rules for jobs, checked before any network or disk access |
//! | [`version`] | dotted-version ordering |
//! | [`method`] | what every installation method can do ([`Installable`]) |
//! | [`exclusive`] | one writer per game directory and slot |
//!
//! Dependencies run one way: the leaf contracts (`layout`, `error`, `version`, `validate`) are
//! imported by everything; the engines never import each other. `docs/CONTRACTS.md` has the map and
//! `build-aux/check-contracts.py` enforces it.
//!
//! On top of them sit the managers: [`extras`] for add-on packages (FPS unlocker...) and the game
//! methods, named after how a release is described, never after who publishes it: [`chunked`]
//! (per-chunk manifest), [`indexed`] (per-file index) and [`delta`] (binary patches).

pub mod archive;
pub mod chunked;
pub mod delta;
mod dirty;
pub mod download;
pub mod error;
pub mod exclusive;
pub mod extras;
pub mod fsutil;
pub mod game;
pub mod hash;
pub mod http;
pub mod indexed;
mod journal;
pub mod layout;
mod ledger;
mod localfile;
pub mod method;
pub mod preload;
pub mod progress;
pub mod state;
pub mod validate;
pub mod version;

pub use error::{ErrorCategory, InstallError, Result};
pub use game::GameState;
pub use http::Http;
pub use method::{Bound, Installable, Operation, Summary};
pub use progress::{CancelToken, JobContext, PatchStep, Phase, Progress, Reporter};
pub use state::InstallState;
