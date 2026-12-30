//! Blocking positional file I/O shared by the chunked and indexed engines: pre-sizing a file and
//! writing bytes at an offset. No knowledge of manifests or chunks (see `chunked::local` for that).
//! Run these inside `spawn_blocking`.

use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::error::{IoContext, Result};

/// Open `path` for writing at exactly `size` bytes, creating it (and its folders) when missing.
/// A longer file is cut, a shorter one is extended with zeros, which never match a chunk hash by
/// accident unless the chunk really is zeros.
pub(crate) fn prepare_file(path: &Path, size: u64) -> Result<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context(|| format!("creating {}", parent.display()))?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .context(|| format!("opening {}", path.display()))?;
    let len = file
        .metadata()
        .context(|| format!("reading {}", path.display()))?
        .len();
    if len != size {
        file.set_len(size)
            .context(|| format!("resizing {}", path.display()))?;
    }
    Ok(file)
}

pub(crate) fn write_at(file: &File, offset: u64, data: &[u8], path: &Path) -> Result<()> {
    file.write_all_at(data, offset)
        .context(|| format!("writing {}", path.display()))
}
