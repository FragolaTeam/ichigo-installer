//! What an index may declare about files it does not list, for games that also update
//! themselves: `pruneDirs`, folders where an unlisted file is stale, and
//! `preserve`, the folder such a game patches on its own. Nothing declared :
//! nothing here does anything.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::Result;
use crate::layout::safe_relative;
use crate::version::compare_versions;

/// A version file holds one short line.
const MAX_VERSION_BYTES: u64 = 64;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RawPreserve {
    dir: String,
    version_file: String,
    version: String,
}

#[derive(Debug)]
struct Preserve {
    dir: PathBuf,
    version_file: PathBuf,
    version: String,
}

#[derive(Debug)]
pub(super) struct Retention {
    prune_dirs: Vec<PathBuf>,
    preserve: Option<Preserve>,
}

impl Retention {
    pub(super) fn parse(prune_dirs: &[String], preserve: Option<RawPreserve>) -> Result<Self> {
        let path = |name: &str| safe_relative(name, "retention path in manifest");
        Ok(Self {
            prune_dirs: prune_dirs.iter().map(|d| path(d)).collect::<Result<_>>()?,
            preserve: preserve
                .map(|raw| {
                    Ok::<_, crate::error::InstallError>(Preserve {
                        dir: path(&raw.dir)?,
                        version_file: path(&raw.version_file)?,
                        version: raw.version,
                    })
                })
                .transpose()?,
        })
    }

    /// The preserved folder, when the game in `game_dir` has patched itself past this release:
    /// nothing inside it may then be written, verified or removed.
    pub(super) fn held(&self, game_dir: &Path) -> Option<&Path> {
        let preserve = self.preserve.as_ref()?;
        let installed = read_version(&game_dir.join(&preserve.version_file))?;
        compare_versions(&installed, &preserve.version)
            .is_gt()
            .then_some(preserve.dir.as_path())
    }

    /// Remove every file below the declared folders that `listed` does not name, and the folders
    /// that leaves empty. Symlinks are neither followed nor removed. Returns the files removed.
    pub(super) fn sweep(
        &self,
        game_dir: &Path,
        listed: &HashSet<&Path>,
        held: Option<&Path>,
    ) -> u64 {
        let kept = |relative: &Path| held.is_some_and(|dir| relative.starts_with(dir));
        let mut removed = 0;
        for root in &self.prune_dirs {
            let is_dir = fs::symlink_metadata(game_dir.join(root)).is_ok_and(|m| m.is_dir());
            if !is_dir || kept(root) {
                continue;
            }
            let mut pending = vec![root.clone()];
            let mut folders = Vec::new();
            while let Some(folder) = pending.pop() {
                let Ok(entries) = fs::read_dir(game_dir.join(&folder)) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let relative = folder.join(entry.file_name());
                    let Ok(kind) = entry.file_type() else {
                        continue;
                    };
                    if kind.is_symlink() || kept(&relative) {
                        continue;
                    }
                    if kind.is_dir() {
                        folders.push(relative.clone());
                        pending.push(relative);
                    } else if !listed.contains(relative.as_path()) {
                        match fs::remove_file(entry.path()) {
                            Ok(()) => removed += 1,
                            Err(error) => {
                                tracing::warn!(
                                    "[indexed] cannot remove stale {relative:?}: {error}"
                                );
                            }
                        }
                    }
                }
            }
            // Children were found after their parents: emptying bottom-up is the reverse order.
            for folder in folders.iter().rev() {
                let _ = fs::remove_dir(game_dir.join(folder));
            }
        }
        removed
    }
}

/// The dotted number in `path`. Anything else (missing, unreadable, not a version) is `None`:
/// an unknown version never holds a folder back.
fn read_version(path: &Path) -> Option<String> {
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_VERSION_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    let version = text.trim_start_matches('\u{feff}').trim();
    version
        .split('.')
        .all(|part| part.parse::<u64>().is_ok())
        .then(|| version.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_dotted_number_counts_as_an_installed_version() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("v");
        assert_eq!(read_version(&file), None);
        for (text, expected) in [
            ("\u{feff}1.0.2\r\n", Some("1.0.2")),
            ("garbage", None),
            ("1.0.x", None),
            ("", None),
        ] {
            fs::write(&file, text).unwrap();
            assert_eq!(read_version(&file).as_deref(), expected, "{text:?}");
        }
    }
}
