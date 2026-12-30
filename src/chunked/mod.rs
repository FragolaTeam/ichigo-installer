//! Chunked method: the release is a manifest listing every file as hashed, compressed chunks.
//!
//! See [`engine`] for how install, update, resume, repair and pre-download all fall out of one
//! rule (compare every chunk region with the manifest, fetch only what differs).

pub mod engine;
pub(crate) mod local;
pub mod manifest;
mod proto;

pub use engine::{ChunkedInstaller, ChunkedJob, Outcome};
pub use manifest::Manifest;

#[doc(hidden)]
pub use proto::{FileChunk, ManifestFile, WireManifest};
