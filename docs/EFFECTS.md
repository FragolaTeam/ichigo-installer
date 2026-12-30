# Side effects and concurrency in ichigo-installer

Every background activity, shared resource and lifetime in the crate, who cleans it up, and what
happens on cancel. Companion to `STATE_MACHINES.md` (what the files mean) and `CONTRACTS.md` (who may
depend on whom). `build-aux/check-contracts.py` enforces rules `ambient-state` and `spawn-guard`.

## 1. Model

* One process owns a game directory (Ichigo is single-instance). Nothing here defends against
  a second process.
* An operation is one `async fn` call (`install`, `repair`, `preload`, `plan`, `ensure`...). Its
  background work (tickers, `JoinSet` tasks) must not outlive it, whether it finishes, fails, is
  cancelled with its `CancelToken`, or is dropped by the caller.
* Cancellation is cooperative (`CancelToken`, polled between steps and inside long loops) and
  dropping the future is also safe: partial files are resumable by design.

## 2. Inventory

| effect | scope | stopped by | status |
| --- | --- | --- | --- |
| progress ticker, chunked and indexed engines | one operation | `AbortOnDrop` held by `execute` | **fixed**: it used to be aborted by hand after `process_all`, so dropping the operation's future left it reporting forever |
| progress ticker, delta download | one operation | `AbortOnDrop` | ok; the guard is now the shared `progress::AbortOnDrop` |
| per-file / per-chunk tasks (`JoinSet`) | one operation | dropped with the set (aborts) or drained | ok |
| `spawn_blocking` hashing and writes | one chunk / file | finish by themselves, poll `CancelToken` | known limit, see §3 |
| two operations on the same slot | `(game dir, slot)` | `exclusive::acquire`, queued, cancellable | **fixed**: they used to interleave writes to the same journal, dirty marker and staging files. `plan` does not take it; other slots of the same game still run in parallel |
| two `ExtrasManager::ensure_github` for the same extra | `(dest, extra id)` | `exclusive::acquire`, version re-checked after the wait | **fixed**: both used to share one `.part` and one staging folder |
| temp file names | process | `pid` + the one counter `fsutil::next_temp_id` (see `ALLOWED_STATICS`) | ok, except `fsutil::atomic_write`, §3 |
| HTTP retries and back-off | one request | `sleep_unless_cancelled` | ok |
| pre-download cache | game dir | `preload::*`, "complete" marker written last, removed first | ok |
| stored manifest as a shortcut | one slot | `dirty` marker | ok (see STATE_MACHINES §6) |
| global state | process | none | only the statics listed in `ALLOWED_STATICS` |

No event listeners, subscriptions or timers exist beyond the tickers above; the crate has no UI
callbacks except the sinks the caller passes in `JobContext`, which are called on worker threads.

## 3. Known limits (accepted, with reasons)

1. **Blocking tasks outlive an abort.** `spawn_blocking` closures cannot be aborted. After a
   cancel they stop at their next `CancelToken` poll; after a fatal error elsewhere (the `FailureLedger`
   stops the run without cancelling) one in-flight chunk write or hash may finish after the call
   returned. A write is positional, of already verified bytes, so a resume is not affected. Fixing it
   means waiting for them before returning, which delays every cancel; not done without a measurement.
2. **`fsutil::atomic_write` uses a fixed `<name>.tmp`.** Safe with one writer per file, which the
   exclusive lock now guarantees for slot files; a crash leaves a stale `.tmp` that the next write
   overwrites (self-healing). Unique names would remove that property.
3. **`Reporter` shares one throttle timestamp across phases**, so a throttled report of an old
   phase can follow a new one. Consumers treat `Progress` as a hint (STATE_MACHINES §3).
4. **`CancelToken::from_flag` never resets**: a flag reused across jobs starts the next one cancelled.
   Documented on the type; the caller owns the reset.
5. **`exclusive` is per spelling of the directory**: a symlink and its target count as two keys.
6. **`game::begin_install` / `finish_install` are the caller's**: the lock covers the engines'
   operations, not the marker calls around them. Call them inside the same task that runs the engine.
7. **Sink callbacks run on arbitrary worker threads** and must not block; the throttle in `Reporter`
   bounds how often they run (about every 100 ms).

## 4. Rules for changing this

* A new `tokio::spawn` must be held by `AbortOnDrop`; a task set must be a `JoinSet`.
* A new `static` must be added to `ALLOWED_STATICS` with a reason and to the table above.
* A new writer of slot files must run under `exclusive::acquire` or be reachable only from code that does.
