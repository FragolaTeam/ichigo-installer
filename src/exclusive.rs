//! One writer at a time per `(directory, name)`.
//!
//! The engines keep their state in files that assume a single writer: the journal and the dirty
//! marker of a slot, `.part` files, the extras staging folder. Nothing used to stop the launcher
//! from starting a second operation on the same slot (an install and a pre-download, a double
//! click, a startup check racing the Play button), and two of them would interleave writes to those
//! files. [`acquire`] makes that impossible *inside one process* by queueing the second operation
//! behind the first:
//!
//! * the key is the directory as the caller spelled it plus a name (`game`, `en-us`, `kuro`, an
//!   extra's id). Different names in the same directory still run in parallel, as before;
//! * waiting is cancellable: a cancelled token ends the wait with [`InstallError::Cancelled`];
//! * the lock is released when the returned value is dropped, including when the operation's
//!   future is dropped or panics;
//! * read-only operations (`plan`) do not take it.
//!
//! Limits, on purpose: it does not protect against a second *process* (Ichigo is a single
//! instance app), and two spellings of one directory (a symlink) count as different keys.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use crate::error::Result;
use crate::progress::CancelToken;

type Key = (PathBuf, String);
type Registry = Mutex<HashMap<Key, Arc<AsyncMutex<()>>>>;

/// One entry per `(directory, name)` ever used: a handful per launcher session, so entries are
/// never removed.
fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(Registry::default)
}

/// Proof that the caller is the only writer for its key. Released on drop.
#[must_use = "the lock is released as soon as this value is dropped"]
pub(crate) struct Exclusive {
    _guard: OwnedMutexGuard<()>,
}

/// Wait for exclusive use of `(dir, name)`; `Err(Cancelled)` if `cancel` fires while waiting.
pub(crate) async fn acquire(dir: &Path, name: &str, cancel: &CancelToken) -> Result<Exclusive> {
    let lock = {
        let mut map = registry().lock().unwrap_or_else(PoisonError::into_inner);
        map.entry((dir.to_owned(), name.to_owned()))
            .or_default()
            .clone()
    };
    let guard = cancel.guard(lock.lock_owned()).await?;
    Ok(Exclusive { _guard: guard })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn the_same_key_waits_and_another_name_does_not() {
        let cancel = CancelToken::new();
        let dir = Path::new("/exclusive-test/waits");
        let first = acquire(dir, "game", &cancel).await.unwrap();

        // Another slot of the same directory is not blocked.
        let other = acquire(dir, "en-us", &cancel).await.unwrap();

        // The same slot queues behind the first holder...
        let blocked =
            tokio::time::timeout(Duration::from_millis(50), acquire(dir, "game", &cancel)).await;
        assert!(blocked.is_err(), "a second writer must wait");

        // ...and gets in as soon as it lets go.
        drop(first);
        let second =
            tokio::time::timeout(Duration::from_millis(500), acquire(dir, "game", &cancel)).await;
        assert!(second.expect("released lock must be free").is_ok());
        drop(other);
    }

    #[tokio::test]
    async fn a_cancelled_wait_gives_up_without_taking_the_lock() {
        let dir = Path::new("/exclusive-test/cancel");
        let holder = acquire(dir, "game", &CancelToken::new()).await.unwrap();

        let cancel = CancelToken::new();
        let waiter = {
            let cancel = cancel.clone();
            tokio::spawn(async move { acquire(dir, "game", &cancel).await.map(|_| ()) })
        };
        tokio::time::sleep(Duration::from_millis(30)).await;
        cancel.cancel();
        let result = waiter.await.unwrap();
        assert!(result.unwrap_err().is_cancelled());

        // The holder is still the only owner; after it leaves the lock is free again.
        drop(holder);
        assert!(acquire(dir, "game", &CancelToken::new()).await.is_ok());
    }
}
