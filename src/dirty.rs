//! The "dirty" marker: is the manifest stored next to a game still a true description of the disk?
//!
//! Both engines keep a copy of the manifest/index of the last *successful* run and use it as a
//! shortcut: a file whose entry is unchanged is accepted without hashing. That is only sound while
//! the files on disk really are what that copy describes. An update overwrites files **in place**
//! long before the copy is replaced (at the very end), so an interrupted update leaves a mix of
//! old and new bytes under an old description.
//!
//! * [`begin`] runs before the first write and records which release the run is moving to;
//! * [`allows_trust`] says whether the stored copy may be used by a run that moves to `target`:
//!   yes when no run is pending, or when the pending one was heading to the very same release
//!   (a resume: an unchanged file was never touched, a changed one never matches the old entry);
//!   no when the pending run was heading somewhere else (a rollback or a different build);
//! * [`end`] runs after the new copy has been stored.
//!
//! A pending run that was followed by a run to yet another release becomes `*` (mixed) and stays
//! untrusted until one run finishes.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{IoContext, Result};
use crate::fsutil::atomic_write;
use crate::layout::DIRTY_SUFFIX;

const MIXED: &str = "*";

fn marker(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{DIRTY_SUFFIX}"))
}

/// Record that a run towards `target` is about to write into the game.
pub(crate) fn begin(dir: &Path, name: &str, target: &str) -> Result<()> {
    fs::create_dir_all(dir).context(|| format!("creating {}", dir.display()))?;
    let path = marker(dir, name);
    let value = match fs::read_to_string(&path) {
        Ok(previous) if previous.trim() == target => return Ok(()),
        Ok(_) => MIXED,
        Err(_) => target,
    };
    atomic_write(&path, value.as_bytes())
}

/// May the stored copy be used as a shortcut by a run heading to `target`?
pub(crate) fn allows_trust(dir: &Path, name: &str, target: &str) -> bool {
    match fs::read_to_string(marker(dir, name)) {
        Ok(pending) => pending.trim() == target,
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// The run finished and the stored copy describes the disk again.
pub(crate) fn end(dir: &Path, name: &str) {
    let _ = fs::remove_file(marker(dir, name));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resume_keeps_the_shortcut_but_another_release_loses_it() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();

        // Nothing pending: trusted.
        assert!(allows_trust(dir, "game", "v2"));

        // An update to v2 starts and is interrupted.
        begin(dir, "game", "v2").unwrap();
        assert!(allows_trust(dir, "game", "v2"), "resuming the same release");
        assert!(!allows_trust(dir, "game", "v1"), "rolling back must hash");

        // A run to v1 begins: the disk is now a mix of three builds, v2 no longer qualifies.
        begin(dir, "game", "v1").unwrap();
        assert!(!allows_trust(dir, "game", "v1"));
        assert!(!allows_trust(dir, "game", "v2"));

        // Finishing clears it.
        end(dir, "game");
        assert!(allows_trust(dir, "game", "v1"));
        end(dir, "game"); // idempotent
    }

    #[test]
    fn slots_do_not_share_a_marker() {
        let dir = tempfile::tempdir().unwrap();
        begin(dir.path(), "game", "v2").unwrap();
        assert!(allows_trust(dir.path(), "en-us", "v1"));
    }
}
