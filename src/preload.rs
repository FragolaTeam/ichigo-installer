//! Game-level life cycle of a pre-download: which version it targets, whether it finished, and
//! whether the update that consumes it already happened.
//!
//! It is shared by both ways of pre-downloading (Sophon chunks and LDiff patches), so it lives
//! apart from [`crate::ldiff`] (which re-exports everything here under its historical paths) and
//! from the Sophon engine. All state is two small files in `.ichigo-preload/` (see
//! [`crate::layout`]):
//!
//! ```text
//!  NotStarted --begin_preload(v)--> InProgress(v) --mark_preload_complete(v)--> Ready(v)
//!       ^                                |  ^                                       |
//!       |                  begin_preload(v')  (different v: cache cleared)          |
//!       +------------- clear_preload_cache <---- Stale(v) <--- installed >= v ------+
//! ```
//!
//! `complete-version` is written last and removed first (INSTALLER.md rule 1).

use std::fs;
use std::path::Path;

use crate::error::{InstallError, IoContext, Result};
use crate::fsutil::next_temp_id;
use crate::layout::{PRELOAD_COMPLETE_VERSION, PRELOAD_TARGET_VERSION, preload_root};
use crate::version::compare_versions;

/// Version of the completed pre-download waiting in the cache, if there is one.
///
/// The marker is written only after every preload job (game data and voice packs, LDiff or
/// Sophon) has succeeded, and removed as soon as another pre-download starts or the game is
/// updated.
pub fn cached_preload_version(game_dir: &Path) -> Option<String> {
    let text = fs::read_to_string(preload_root(game_dir).join(PRELOAD_COMPLETE_VERSION)).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whether a completed pre-download is available for a later update.
pub fn has_cached_preload(game_dir: &Path) -> bool {
    cached_preload_version(game_dir).is_some()
}

/// Record that the pre-download of `version` is complete. Call only after every job succeeded.
pub fn mark_preload_complete(game_dir: &Path, version: &str) -> Result<()> {
    let root = preload_root(game_dir);
    fs::create_dir_all(&root).context(|| format!("creating {}", root.display()))?;
    let marker = root.join(PRELOAD_COMPLETE_VERSION);
    let temp = root.join(format!(
        ".{PRELOAD_COMPLETE_VERSION}-{}.part",
        next_temp_id()
    ));
    fs::write(&temp, version.as_bytes()).context(|| format!("writing {}", temp.display()))?;
    fs::rename(&temp, &marker).context(|| format!("publishing {}", marker.display()))?;
    Ok(())
}

/// Called when a pre-download of `version` starts: the previous "complete" marker no longer
/// describes the cache. Patch ranges cached for a different target version can never be applied
/// again, so they are dropped instead of piling up next to the new ones.
pub fn begin_preload(game_dir: &Path, version: &str) -> Result<()> {
    let root = preload_root(game_dir);
    let target = root.join(PRELOAD_TARGET_VERSION);
    let previous = fs::read_to_string(&target).ok();
    if previous.is_some_and(|previous| previous.trim() != version) {
        clear_preload_cache(game_dir)?;
    }
    fs::create_dir_all(&root).context(|| format!("creating {}", root.display()))?;
    match fs::remove_file(root.join(PRELOAD_COMPLETE_VERSION)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(InstallError::io(
                format!("removing the pre-download marker in {}", root.display()),
                error,
            ));
        }
    }
    fs::write(&target, version.as_bytes()).context(|| format!("writing {}", target.display()))?;
    Ok(())
}

/// Where a game's pre-download stands, derived from the markers in `.ichigo-preload` so callers
/// do not have to reason about `target-version`, `complete-version` and the cached files
/// themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreloadStatus {
    /// No pre-download has been started (or it was cleared).
    NotStarted,
    /// One for `target` started and has not finished: running it again resumes it.
    InProgress { target: String },
    /// One for `target` is complete and waits for the update that consumes it.
    Ready { target: String },
    /// The cache is complete for `target`, but that version (or a newer one) is already installed:
    /// it can never be applied and should be cleared with [`clear_preload_cache`].
    Stale { target: String },
}

/// Read the pre-download life cycle (see [`PreloadStatus`]). `installed_version` is the version
/// currently on disk, if known; without it a complete cache is reported as [`PreloadStatus::Ready`].
pub fn preload_status(game_dir: &Path, installed_version: Option<&str>) -> PreloadStatus {
    if let Some(target) = cached_preload_version(game_dir) {
        let consumed = installed_version.is_some_and(|installed| {
            compare_versions(installed, &target) != std::cmp::Ordering::Less
        });
        return if consumed {
            PreloadStatus::Stale { target }
        } else {
            PreloadStatus::Ready { target }
        };
    }
    let target = fs::read_to_string(preload_root(game_dir).join(PRELOAD_TARGET_VERSION))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    match target {
        Some(target) => PreloadStatus::InProgress { target },
        None => PreloadStatus::NotStarted,
    }
}

/// Remove every cached pre-download (LDiff patch ranges, Sophon chunks, markers) once the game
/// has been updated: the cache belongs to a version that is now installed, so it must not keep
/// hiding the button of the next pre-download.
pub fn clear_preload_cache(game_dir: &Path) -> Result<()> {
    let root = preload_root(game_dir);
    match fs::remove_dir_all(&root) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(InstallError::io(
            format!("removing {}", root.display()),
            error,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preload_marker_follows_the_pre_download_life_cycle() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        assert_eq!(cached_preload_version(game), None);

        // Pre-download of 7.2.0 starts, finishes, and hides the button.
        begin_preload(game, "7.2.0").unwrap();
        assert!(!has_cached_preload(game));
        mark_preload_complete(game, "7.2.0").unwrap();
        assert_eq!(cached_preload_version(game).as_deref(), Some("7.2.0"));

        // The update is applied: the cache is gone, so a later pre-download shows again.
        clear_preload_cache(game).unwrap();
        assert_eq!(cached_preload_version(game), None);
        clear_preload_cache(game).unwrap();
    }

    #[test]
    fn the_preload_status_follows_the_life_cycle() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        assert_eq!(
            preload_status(game, Some("7.1.0")),
            PreloadStatus::NotStarted
        );

        begin_preload(game, "7.2.0").unwrap();
        assert_eq!(
            preload_status(game, Some("7.1.0")),
            PreloadStatus::InProgress {
                target: "7.2.0".into()
            }
        );

        mark_preload_complete(game, "7.2.0").unwrap();
        let ready = PreloadStatus::Ready {
            target: "7.2.0".into(),
        };
        assert_eq!(preload_status(game, Some("7.1.0")), ready);
        assert_eq!(preload_status(game, None), ready);

        // The update was applied but nobody cleared the cache: it is stale, not "ready".
        let stale = PreloadStatus::Stale {
            target: "7.2.0".into(),
        };
        assert_eq!(preload_status(game, Some("7.2.0")), stale);
        assert_eq!(preload_status(game, Some("7.10.0")), stale);

        clear_preload_cache(game).unwrap();
        assert_eq!(
            preload_status(game, Some("7.2.0")),
            PreloadStatus::NotStarted
        );
    }

    #[test]
    fn a_new_preload_invalidates_the_previous_one() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        begin_preload(game, "7.2.0").unwrap();
        mark_preload_complete(game, "7.2.0").unwrap();
        let stale = crate::layout::ldiff_cache_dir(game);
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("old.hdiff"), b"x").unwrap();

        // 7.3.0 starts: 7.2.0 is no longer "complete" and its leftovers are dropped.
        begin_preload(game, "7.3.0").unwrap();
        assert_eq!(cached_preload_version(game), None);
        assert!(!stale.join("old.hdiff").exists());

        // Resuming the same version keeps what was downloaded.
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("part.hdiff"), b"x").unwrap();
        begin_preload(game, "7.3.0").unwrap();
        assert!(stale.join("part.hdiff").exists());
    }
}
