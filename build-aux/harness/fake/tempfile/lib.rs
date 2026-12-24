use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
static N: AtomicU64 = AtomicU64::new(0);
pub struct TempDir(PathBuf);
impl TempDir { pub fn path(&self) -> &Path { &self.0 } }
impl Drop for TempDir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
pub fn tempdir() -> std::io::Result<TempDir> {
    let p = std::env::temp_dir().join(format!("harness-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&p)?; Ok(TempDir(p))
}
