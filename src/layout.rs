//! The on-disk contract of Ichigo's installers: every file and directory name the crate reads or
//! writes inside a game directory, and the two path-safety rules that decide what may be written.
//!
//! Before this module existed the same literals (`"downloading"`, `".ichigo-preload"`,
//! `"target-version"`...) were repeated in four modules and could drift apart silently. They now
//! live here, once; the modules that own a name (`game`, `chunked`, `indexed`) use it from here.
//!
//! **Changing a value here changes what existing installs look like on disk.** Treat it as a
//! format migration: old launchers will not recognise the new name, and the state machine in
//! `docs/STATE_MACHINES.md` (§0, the registry) must be updated in the same commit. The test
//! `names_are_stable` pins every value.
//!
//! Who may write each name is listed in `docs/CONTRACTS.md`; this module only says *what* it is
//! called and *where* it sits.

use std::path::{Component, Path, PathBuf};

use crate::error::{InstallError, Result};

// ---- game directory root ---------------------------------------------------------------------

/// An install, update or repair is running (or died). Written first, removed last.
pub const INSTALLING_MARKER: &str = ".ichigo-installing";
/// Version of the files on disk. Written last; wins over [`CONFIG_INI`].
pub const VERSION_FILE: &str = ".ichigo-version";
/// Written by the game / other launchers; read only as a version fallback (`game_version=`).
pub const CONFIG_INI: &str = "config.ini";

// ---- staging directories (their presence means "unfinished work") ----------------------------

/// Where the engines download before moving files into place.
pub const DOWNLOADING_DIR: &str = "downloading";
pub const PATCHING_DIR: &str = "patching";
pub const REPAIRING_DIR: &str = "repairing";
/// Every staging directory. The game counts as unfinished while any of them exists.
pub const STAGING_DIRS: [&str; 3] = [DOWNLOADING_DIR, PATCHING_DIR, REPAIRING_DIR];

// ---- stored manifests, markers and journals ---------------------------------------------------

/// Copy of the last successful chunk manifest, one `<slot>.manifest.zst` per slot.
pub const CHUNKED_STORED_DIR: &str = ".ichigo-chunked";
/// Copy of the last successful file index (`index.json`).
pub const INDEXED_STORED_DIR: &str = ".ichigo-indexed";
/// `<slot><DIRTY_SUFFIX>` next to a stored manifest: files are being overwritten in place.
pub const DIRTY_SUFFIX: &str = ".dirty";
/// `<DOWNLOADING_DIR>/<JOURNAL_PREFIX><slot>`: files verified in the current run.
pub const JOURNAL_PREFIX: &str = "journal-";
/// Journal slot and writer-lock name of the file-index method.
pub const INDEXED_JOURNAL_SLOT: &str = "indexed";
/// First word of the header of a segment ledger (`.segs`).
pub const SEGMENT_LEDGER_TAG: &str = "ichigo-segments";
/// `<extras dir>/<EXTRA_MARKER_PREFIX><id>`: an extra package is installed.
pub const EXTRA_MARKER_PREFIX: &str = ".ichigo-extra-";

// ---- pre-download cache -------------------------------------------------------------------------

/// Root of everything a pre-download stores; deleting it is always safe.
pub const PRELOAD_DIR: &str = ".ichigo-preload";
/// `<PRELOAD_DIR>/<slot>/READY`: the chunk pre-download of that slot is complete.
pub const PRELOAD_READY: &str = "READY";
/// `<PRELOAD_DIR>/target-version`: version a pre-download was started for.
pub const PRELOAD_TARGET_VERSION: &str = "target-version";
/// `<PRELOAD_DIR>/complete-version`: version whose pre-download finished (written last).
pub const PRELOAD_COMPLETE_VERSION: &str = "complete-version";
/// `<PRELOAD_DIR>/delta`: cached delta manifests and patch ranges.
pub const PRELOAD_DELTA_DIR: &str = "delta";

/// `<game>/.ichigo-preload`.
pub fn preload_root(game_dir: &Path) -> PathBuf {
    game_dir.join(PRELOAD_DIR)
}

/// `<game>/.ichigo-preload/<safe slot>`: cached chunks for one slot.
pub fn preload_slot_dir(game_dir: &Path, slot: &str) -> PathBuf {
    preload_root(game_dir).join(safe_slot(slot))
}

/// `<game>/.ichigo-preload/delta`.
pub fn delta_cache_dir(game_dir: &Path) -> PathBuf {
    preload_root(game_dir).join(PRELOAD_DELTA_DIR)
}

// ---- path safety ------------------------------------------------------------------------------

/// File-name-safe form of a slot (`game`, `en-us`...): ASCII letters, digits and `-` are kept,
/// everything else becomes `_`.
///
/// The mapping is **not injective** (`"en us"` and `"en_us"` both give `en_us`): slots are chosen
/// by the launcher from a closed set of language codes, so this never collides in practice, but a
/// caller inventing slot names must keep them distinct after this mapping.
pub fn safe_slot(slot: &str) -> String {
    slot.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// A path taken from remote data (a manifest, an index) that is safe to join onto a directory:
/// non-empty, no line break or NUL, and made only of normal components (no `..`, no root, no `.`).
///
/// `what` completes the error message (`"unsafe {what}: {name:?}"`), e.g. `"path in delta
/// manifest"`, so each caller keeps naming its own source of data.
pub fn safe_relative(name: &str, what: &str) -> Result<PathBuf> {
    let path = Path::new(name);
    let valid = !name.is_empty()
        && !name.contains(['\n', '\0'])
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if valid {
        Ok(path.to_path_buf())
    } else {
        Err(InstallError::InvalidData(format!(
            "unsafe {what}: {name:?}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_stable() {
        // These strings are a file format shared with every released Ichigo.
        assert_eq!(INSTALLING_MARKER, ".ichigo-installing");
        assert_eq!(VERSION_FILE, ".ichigo-version");
        assert_eq!(CONFIG_INI, "config.ini");
        assert_eq!(STAGING_DIRS, ["downloading", "patching", "repairing"]);
        assert_eq!(CHUNKED_STORED_DIR, ".ichigo-chunked");
        assert_eq!(INDEXED_STORED_DIR, ".ichigo-indexed");
        assert_eq!(DIRTY_SUFFIX, ".dirty");
        assert_eq!(JOURNAL_PREFIX, "journal-");
        assert_eq!(EXTRA_MARKER_PREFIX, ".ichigo-extra-");
        assert_eq!(PRELOAD_DIR, ".ichigo-preload");
        assert_eq!(PRELOAD_READY, "READY");
        assert_eq!(PRELOAD_TARGET_VERSION, "target-version");
        assert_eq!(PRELOAD_COMPLETE_VERSION, "complete-version");
        assert_eq!(PRELOAD_DELTA_DIR, "delta");
        assert_eq!(INDEXED_JOURNAL_SLOT, "indexed");
        assert_eq!(SEGMENT_LEDGER_TAG, "ichigo-segments");
    }

    #[test]
    fn derived_paths_nest_under_the_preload_root() {
        let game = Path::new("/g");
        assert_eq!(preload_root(game), Path::new("/g/.ichigo-preload"));
        assert_eq!(
            preload_slot_dir(game, "en us"),
            Path::new("/g/.ichigo-preload/en_us")
        );
        assert_eq!(delta_cache_dir(game), Path::new("/g/.ichigo-preload/delta"));
    }

    #[test]
    fn slots_keep_letters_digits_and_dash() {
        assert_eq!(safe_slot("en-us"), "en-us");
        assert_eq!(safe_slot("../x y"), "___x_y");
        assert_eq!(safe_slot(""), "");
    }

    #[test]
    fn relative_paths_cannot_escape() {
        assert!(safe_relative("a/b.bin", "x").is_ok());
        for bad in ["", "/etc/passwd", "../a", "a/../b", "./a", "a\nb", "a\0b"] {
            let error = safe_relative(bad, "path in test").unwrap_err();
            assert!(matches!(error, InstallError::InvalidData(_)), "{bad:?}");
            assert_eq!(
                error.to_string(),
                format!("unexpected data from the server: unsafe path in test: {bad:?}")
            );
        }
    }
}
