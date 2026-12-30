//! Append-only list of files verified during the current (possibly interrupted) operation, so a
//! resumed run does not hash them again. Shared by the chunked and indexed engines.
//!
//! The first line is a header naming the operation and release (`install:<manifest id>`); a journal
//! with any other header belongs to a different run and is discarded.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::error::{IoContext, Result};
use crate::layout::{JOURNAL_PREFIX, safe_slot};

pub(crate) struct Journal {
    pub(crate) done: HashSet<String>,
    file: Mutex<File>,
    pub(crate) path: PathBuf,
}

impl Journal {
    pub(crate) fn open(dir: &Path, slot: &str, header: &str) -> Result<Self> {
        fs::create_dir_all(dir).context(|| format!("creating {}", dir.display()))?;
        let path = dir.join(format!("{JOURNAL_PREFIX}{}", safe_slot(slot)));
        let mut done = HashSet::new();
        let mut valid = false;
        if let Ok(text) = fs::read_to_string(&path) {
            let mut lines = text.lines();
            if lines.next() == Some(header) {
                valid = true;
                done.extend(lines.map(str::to_owned));
            }
        }
        let mut options = OpenOptions::new();
        options.create(true);
        let mut file = if valid {
            options.append(true)
        } else {
            options.write(true).truncate(true)
        }
        .open(&path)
        .context(|| format!("opening {}", path.display()))?;
        if !valid {
            writeln!(file, "{header}").context(|| format!("writing {}", path.display()))?;
        }
        Ok(Self {
            done,
            file: Mutex::new(file),
            path,
        })
    }

    pub(crate) fn record(&self, name: &str) {
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        // Best effort: losing a line only means hashing that file again next time.
        let _ = writeln!(file, "{name}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_journal_resumes_only_for_the_same_header() {
        let dir = tempfile::tempdir().unwrap();
        let first = Journal::open(dir.path(), "game", "install:m1").unwrap();
        assert!(first.done.is_empty());
        first.record("a.bin");
        first.record("b.bin");
        drop(first);

        let resumed = Journal::open(dir.path(), "game", "install:m1").unwrap();
        assert!(resumed.done.contains("a.bin") && resumed.done.contains("b.bin"));
        drop(resumed);

        // Another release (or another action) starts from scratch.
        let other = Journal::open(dir.path(), "game", "install:m2").unwrap();
        assert!(other.done.is_empty());
    }
}
