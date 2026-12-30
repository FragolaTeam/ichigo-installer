//! Checksums: SHA-256 (extras) and MD5 (chunks, indexed files).

use std::fs::File;
use std::io::Read;
use std::path::Path;

use md5::Md5;
use sha2::{Digest, Sha256};

use crate::error::{InstallError, IoContext, Result};
use crate::progress::{CancelToken, JobContext, Phase, Progress};

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Checksum {
    /// Lower-case hex, 64 characters.
    Sha256(String),
    /// Lower-case hex, 32 characters. Only for servers that publish nothing stronger.
    Md5(String),
}

impl Checksum {
    pub fn sha256(hex: impl AsRef<str>) -> Result<Self> {
        let hex = hex.as_ref().trim().to_ascii_lowercase();
        if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Self::Sha256(hex))
        } else {
            Err(InstallError::InvalidData(format!(
                "not a SHA-256 digest: {hex:?}"
            )))
        }
    }

    pub fn md5(hex: impl AsRef<str>) -> Result<Self> {
        let hex = hex.as_ref().trim().to_ascii_lowercase();
        if hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Self::Md5(hex))
        } else {
            Err(InstallError::InvalidData(format!(
                "not an MD5 digest: {hex:?}"
            )))
        }
    }

    pub fn expected(&self) -> &str {
        match self {
            Self::Sha256(hex) | Self::Md5(hex) => hex,
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hash a whole file, polling `cancel` and reporting `Verifying` progress. Blocking.
pub fn sha256_file(path: &Path, ctx: &JobContext) -> Result<String> {
    digest_file::<Sha256>(path, ctx)
}

/// MD5 counterpart of [`sha256_file`].
pub fn md5_file(path: &Path, ctx: &JobContext) -> Result<String> {
    digest_file::<Md5>(path, ctx)
}

/// MD5 of a whole file that only polls `cancel` (no progress report). Blocking. The one file-MD5
/// loop for callers that have no [`JobContext`] (the chunked whole-file check, the delta manifest checks).
pub(crate) fn md5_file_quiet(path: &Path, cancel: &CancelToken) -> Result<String> {
    digest_with::<Md5>(path, cancel, |_, _| {})
}

/// Hex MD5 of in-memory bytes.
pub(crate) fn md5_hex(data: &[u8]) -> String {
    hex(&Md5::digest(data))
}

fn digest_file<D: Digest>(path: &Path, ctx: &JobContext) -> Result<String> {
    digest_with::<D>(path, &ctx.cancel, |done, total| {
        ctx.reporter
            .report(Progress::new(Phase::Verifying, done, total));
    })
}

/// Hash `path` in 1 MiB reads, polling `cancel` before each one and calling `progress(done, total)`
/// after it.
fn digest_with<D: Digest>(
    path: &Path,
    cancel: &CancelToken,
    mut progress: impl FnMut(u64, u64),
) -> Result<String> {
    let mut file = File::open(path).context(|| format!("opening {}", path.display()))?;
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut hasher = D::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut done = 0u64;
    loop {
        cancel.check()?;
        let read = file
            .read(&mut buffer)
            .context(|| format!("reading {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        done += read as u64;
        progress(done, total);
    }
    Ok(hex(&hasher.finalize()))
}

/// `Ok(())` when the file matches, [`InstallError::ChecksumMismatch`] otherwise. Blocking.
pub fn verify_file(path: &Path, checksum: &Checksum, ctx: &JobContext) -> Result<()> {
    let actual = match checksum {
        Checksum::Sha256(_) => sha256_file(path, ctx)?,
        Checksum::Md5(_) => md5_file(path, ctx)?,
    };
    if actual == checksum.expected() {
        Ok(())
    } else {
        Err(InstallError::ChecksumMismatch {
            file: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            expected: checksum.expected().to_owned(),
            actual,
        })
    }
}

/// Async wrapper that keeps hashing off the runtime threads.
pub async fn verify_file_async(path: &Path, checksum: &Checksum, ctx: &JobContext) -> Result<()> {
    ctx.reporter
        .report_now(Progress::new(Phase::Verifying, 0, 0));
    let (path, checksum, ctx) = (path.to_owned(), checksum.clone(), ctx.clone());
    tokio::task::spawn_blocking(move || verify_file(&path, &checksum, &ctx))
        .await
        .map_err(|e| InstallError::Archive(format!("hash task failed: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_md5_matches_the_reporting_one_and_honours_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("abc");
        std::fs::write(&path, "abc").unwrap();
        let quiet = md5_file_quiet(&path, &CancelToken::new()).unwrap();
        assert_eq!(quiet, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(quiet, md5_hex(b"abc"));
        assert_eq!(quiet, md5_file(&path, &JobContext::new()).unwrap());

        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(md5_file_quiet(&path, &cancel).unwrap_err().is_cancelled());
    }
}
