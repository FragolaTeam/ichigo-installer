//! One error type for the whole engine.
//!
//! Callers (ichigo-downloads, ichigo-runners, ...) mostly care about three questions: was it a user
//! cancel, is it worth retrying, and what do I show the user. The variants answer those without
//! string matching.

use std::io;
use std::path::PathBuf;

pub type Result<T, E = InstallError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// The user (or the launcher) asked to stop. Never retried, never shown as a failure.
    #[error("operation cancelled")]
    Cancelled,

    /// Connection-level failure: DNS, TLS, reset, timeout, truncated body...
    #[error("network error: {0}")]
    Network(String),

    #[error("{url} answered HTTP {status}")]
    HttpStatus { url: String, status: u16 },

    #[error("checksum mismatch for {file}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        file: String,
        expected: String,
        actual: String,
    },

    #[error("not enough free space in {}: {} needed, {} available", path.display(), format_bytes(*needed), format_bytes(*available))]
    NoSpace {
        path: PathBuf,
        needed: u64,
        available: u64,
    },

    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },

    /// Some chunks could not be fetched or verified even after retrying. Nothing is marked
    /// complete; running the operation again resumes and only fetches what is still missing.
    #[error("{failed} chunk(s) could not be downloaded; first error: {first}")]
    ChunksFailed { failed: u64, first: String },

    #[error("unsupported archive: {0}")]
    UnsupportedArchive(String),

    #[error("could not read archive: {0}")]
    Archive(String),

    /// A server answered something we cannot use (empty version file, malformed checksum list...).
    #[error("unexpected data from the server: {0}")]
    InvalidData(String),

    /// An operation finished all it could but some pieces failed. Running it again retries only
    /// those: everything already verified on disk is kept.
    #[error("{0}")]
    Incomplete(String),
}

/// What kind of problem an [`InstallError`] is, i.e. what the launcher should *do* about it.
///
/// The mapping is exhaustive on purpose (no `_` arm in [`InstallError::category`]): adding an error
/// variant does not compile until someone decides its category, so UI code that matches on the
/// category never meets an unclassified error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorCategory {
    /// The user asked to stop. Not a failure: show nothing, keep the partial work.
    Cancelled,
    /// The network or the server misbehaved. "Try again" is the right button.
    Network,
    /// Bytes arrived but are wrong (checksum). Running the operation again re-fetches them.
    Integrity,
    /// The local disk: no space, permissions, I/O. The user must fix it, then retry.
    Disk,
    /// The server (or an archive) sent something unusable, or the job itself is invalid.
    /// Retrying the same request will not help.
    Data,
    /// This build cannot do it.
    Unsupported,
    /// Part of the work finished and part failed; running it again does only what is left.
    Incomplete,
}

impl InstallError {
    /// The category of this error; see [`ErrorCategory`].
    pub fn category(&self) -> ErrorCategory {
        match self {
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::Network(_) | Self::HttpStatus { .. } => ErrorCategory::Network,
            Self::ChecksumMismatch { .. } => ErrorCategory::Integrity,
            Self::NoSpace { .. } | Self::Io { .. } => ErrorCategory::Disk,
            Self::ChunksFailed { .. } | Self::Incomplete(_) => ErrorCategory::Incomplete,
            Self::Archive(_) | Self::InvalidData(_) => ErrorCategory::Data,
            Self::UnsupportedArchive(_) => ErrorCategory::Unsupported,
        }
    }

    pub fn io(context: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }

    /// Worth trying again with the same request: network trouble, 5xx, 429 or 408.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Network(_) => true,
            Self::HttpStatus { status, .. } => *status >= 500 || *status == 429 || *status == 408,
            _ => false,
        }
    }
}

impl From<reqwest::Error> for InstallError {
    fn from(error: reqwest::Error) -> Self {
        // `reqwest` hides the real cause ("connection reset", "stream error"...) behind a generic
        // message such as "error decoding response body"; keep the whole `source()` chain.
        let mut text = error.to_string();
        let mut source = std::error::Error::source(&error);
        while let Some(inner) = source {
            text.push_str(": ");
            text.push_str(&inner.to_string());
            source = inner.source();
        }
        Self::Network(text)
    }
}

/// `result.context("creating X")` for `io::Result`, producing [`InstallError::Io`].
pub trait IoContext<T> {
    fn context(self, what: impl FnOnce() -> String) -> Result<T>;
}

impl<T> IoContext<T> for io::Result<T> {
    fn context(self, what: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|source| InstallError::io(what(), source))
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_has_the_category_its_documentation_promises() {
        let cases = [
            (InstallError::Cancelled, ErrorCategory::Cancelled),
            (InstallError::Network("x".into()), ErrorCategory::Network),
            (
                InstallError::HttpStatus {
                    url: "u".into(),
                    status: 404,
                },
                ErrorCategory::Network,
            ),
            (
                InstallError::ChecksumMismatch {
                    file: "f".into(),
                    expected: "a".into(),
                    actual: "b".into(),
                },
                ErrorCategory::Integrity,
            ),
            (
                InstallError::NoSpace {
                    path: "/".into(),
                    needed: 2,
                    available: 1,
                },
                ErrorCategory::Disk,
            ),
            (
                InstallError::io("c", io::Error::other("x")),
                ErrorCategory::Disk,
            ),
            (
                InstallError::ChunksFailed {
                    failed: 1,
                    first: "x".into(),
                },
                ErrorCategory::Incomplete,
            ),
            (
                InstallError::Incomplete("x".into()),
                ErrorCategory::Incomplete,
            ),
            (InstallError::Archive("x".into()), ErrorCategory::Data),
            (InstallError::InvalidData("x".into()), ErrorCategory::Data),
            (
                InstallError::UnsupportedArchive("x".into()),
                ErrorCategory::Unsupported,
            ),
        ];
        for (error, category) in cases {
            assert_eq!(error.category(), category, "{error:?}");
        }
    }

    #[test]
    fn only_cancel_is_cancel_and_only_network_trouble_is_transient() {
        assert!(InstallError::Cancelled.is_cancelled());
        assert!(!InstallError::Network("x".into()).is_cancelled());
        assert!(InstallError::Network("x".into()).is_transient());
        for status in [408, 429, 500, 503] {
            let error = InstallError::HttpStatus {
                url: "u".into(),
                status,
            };
            assert!(error.is_transient(), "{status}");
        }
        let not_found = InstallError::HttpStatus {
            url: "u".into(),
            status: 404,
        };
        assert!(!not_found.is_transient());
        assert!(!InstallError::InvalidData("x".into()).is_transient());
    }

    #[test]
    fn byte_counts_are_human_readable() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024 * 1024), "5.0 GiB");
    }
}
