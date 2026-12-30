# Implicit state machines in ichigo-installer

Nothing in this crate has a `State` enum for most of what it does. State lives in **files on disk**,
**atomics shared between tasks** and **local flags in a loop**. That is a good design for a crash-safe
installer (the disk is the only thing that survives a crash), but it means the machines are only
visible by reading code. This page makes them explicit: every machine, where its state is encoded,
the legal transitions, the invariants, and what is known to be weak.

Audience: people (UX of the launcher built on top), maintainers (DX) and coding agents (AX). If you
change a transition, update the table here in the same commit; the "Tests" column says what pins it.

## 0. Where state lives (the on-disk registry)

Every name below is defined once, in `src/layout.rs`; `build-aux/check-contracts.py` fails if another module spells one.

Every file or directory the crate writes to carry state. Owner = the only code allowed to create or
delete it.

| Path (relative to game dir) | Meaning | Owner |
| --- | --- | --- |
| `.ichigo-installing` | an install / update / repair is running or died | `game::begin_install` / `finish_install` (caller) |
| `downloading/`, `patching/`, `repairing/` | unfinished work; presence = game is `Incomplete` | engines; `game::clear_staging` |
| `.ichigo-version` | version of the files on disk, written last | `game::write_version` |
| `.ichigo-chunked/<slot>.manifest.zst` | manifest of what the last *successful* chunked run left | `chunked::engine::finish` |
| `.ichigo-indexed/index.json` | same for the indexed method | `indexed::finish` |
| `downloading/journal-<slot>` | files verified in the current (maybe interrupted) run; header = `<action>:<manifest id>` | `journal.rs` |
| `.ichigo-chunked/<slot>.dirty`, `.ichigo-indexed/index.dirty` | an install/repair is overwriting files in place; content = the release it heads to (`*` = several); while present the stored manifest is a shortcut only for that same release | `dirty.rs` |
| `<file>.part`, `<file>.segs` | resumable transfer, segment ledger | `download`, `indexed::segments` |
| `.ichigo-preload/<slot>/READY` | chunked pre-download of one slot is complete (content = manifest id) | `chunked::engine` |
| `.ichigo-preload/target-version`, `complete-version` | game-level pre-download life cycle | `preload::begin_preload` / `mark_preload_complete` / `clear_preload_cache` (re-exported by `delta`) |
| `.ichigo-preload/delta/manifest-<md5(url)>.pb`, `<id>-<off>-<len>.hdiff` | cached delta manifest and patch ranges | `delta` |
| `<extras>/.ichigo-extra-<id>` | extra package installed (content = release tag) | `extras` |

Rule that holds everywhere: **the "ready" marker is written last and removed
first**.

## 1. Game directory — `game::GameState`

```
                 begin_install                     finish_install + version written
 NotInstalled ───────────────▶ Incomplete ───────────────────────────────▶ Ready{version}
      ▲                         (marker or staging dir present)                    │
      └──────────── files deleted ─────────────────────────────────────────────────┘
                  Ready ──(update / repair begins: begin_install)──▶ Incomplete
```

* Derived, never stored: `inspect(dir, has_executable)` = marker/staging ⇒ `Incomplete`, else
  executable ⇒ `Ready`, else `NotInstalled`. Three independent signals, checked in that order.
* Invariant: `Ready` ⇒ no marker and no staging dir. `Incomplete` always wins over the executable.
* `Incomplete` covers two situations — a *fresh, partial install* and an *interrupted update of a
  game that used to work* — and the executable cannot tell them apart (the engines create every
  file at full size on the first pass). `game::interrupted_kind(dir)` does, from `.ichigo-version`
  (written last, so its presence proves a finished install once): `FreshInstall` / `UpdateOrRepair`. (P8)
* Tests: `tests/game_and_progress.rs` (first four tests).

## 2. Marker-based readiness — `state::InstallState`

`NotInstalled → Incomplete → Ready{version?}`, derived by `state_of(dir, marker)`: marker file ⇒
`Ready`; any entry in the directory ⇒ `Incomplete`; else `NotInstalled`. Used by extras. Markers holding only `ok` read as `Ready{None}`. Tests: `tests/fs_state.rs`.

Note for extras: the destination is shared with other files, so `state_of` there can only answer
`Ready` or `Incomplete`; callers use `installed_version`, never `NotInstalled`.

## 3. Cancellation and progress — `progress`

* `CancelToken`: one-way latch (`false → true`, never reset). `from_flag` shares the launcher's own
  flag: **a flag that is not reset between jobs makes the next job start cancelled**. That is the
  caller's contract.
* `Phase`: `Resolving → Downloading → Verifying → Extracting → Patching → Finalizing`. The order is
  documented, **not enforced**: each engine decides which phase it reports, and chunked/indexed derive
  it from counters (see §6). `is_critical()` = `Finalizing` only: `Patching` honours cancel between
  files (P4a), so it is no longer a point of no return.
* `Reporter`: `report` is throttled (100 ms) and `report_now` is not, with **one shared timestamp
  across phases**, so a throttled report of an old phase can follow a `report_now` of a new one if
  two tasks race. Consumers must treat `Progress` as a hint, not as a transition log.

## 4. Single-file download — `download::download_file`

```
 Start ─▶ dest present + checksum ok? ──yes──▶ Done(size)
              │no (corrupt: delete)
              ▼
        Transfer(.part, Range resume) ◀── transient error: retry in place (http::retry, 4 attempts)
              │ok
              ▼
        Verify ──mismatch, first time──▶ delete .part, Transfer again (fresh_retry_used = true)
              │ok                       └─mismatch, second time──▶ Err(ChecksumMismatch)
              ▼
        rename(.part → dest) ─▶ Done
```

* State is spread over: the `.part` length (offset), the local `fresh_retry_used`, and the HTTP
  status of each attempt (200 = restart, 206 = resume, 416 = hand to the checksum).
* Invariant: a file at `dest` is complete **when a checksum was given**. Without a checksum a
  `416` (partial data longer than the file) is accepted as complete — callers without a checksum
  must therefore never leave a stale `.part` behind (this was bug F1, fixed).
* Tests: `tests/game_and_progress.rs` (transient classification); the transfer itself has no
  offline test of its own (the engines' tests in `tests/engines_offline.rs` cover whole-file transfers; resume and Range-ignoring servers are not covered yet).

## 5. (removed)

The Steam Linux Runtime manager (`steamrt`) was removed (DECISIONS D16); section numbers are kept so
references to §6 and later stay valid.

## 6. chunked engine — `chunked::engine::Run` (the big one)

State is `Action` × run stage, held in about fifteen atomics. Stages:

```
 manifest fetched ─▶ [Preload only] inspect target (Verifying; then total switches to "bytes missing")
        │
        ▼
 for each file (4 in flight, biggest first):
     trusted? (journal ∪ stored manifest, and size matches) ──yes──▶ count as done
        │no
        ▼
     [writes] prepare_file (open, resize to final size)
     inspect chunks (hash regions) ─▶ missing list
     [Plan] stop here
     for each missing chunk (24 in flight): raw cache ▸ compressed cache ▸ network ─▶ verify ─▶ write_at / cache
     whole-file md5 unless chunks tile the file ─▶ journal.record(file)
        │
        ▼
 execute(): all files ok? ─▶ finish: prune stale ▸ store manifest ▸ drop journal ▸ drop work dir ▸ drop slot cache
```

Terminal state is **encoded in four fields plus the cancel flag**: `stop`, `failures`,
`first_failure`, `fatal`. Precedence when the run ends: `Cancelled` > `fatal` (disk / platform) >
`ChunksFailed` > success. `record()` is the only writer: disk errors set `fatal` and `stop`
immediately; chunk errors count up to `MAX_CHUNK_FAILURES = 8` and then set `stop`.

Retry layers multiply and are invisible to the UI: `http::retry` (4) inside `fetch_chunk` (3) —
up to 12 requests, with growing sleeps, before one chunk counts as failed.

Resolved by this change:

* **P1 – phase was a guess.** The ticker used to say `Downloading` only while a *network* request was
  in flight, so a chunk served from the pre-download cache (the normal "apply the pre-download"
  update) flickered between "downloading" and "verifying". Every chunk task now holds an
  `ActiveGuard` on `fetching` for its whole life (cache or network), and the counter is released
  even when the task is aborted.
* **P2 – the stored manifest had two meanings.** An in-place update overwrites files long before the
  stored manifest is replaced, so an interrupted update left a mix of bytes under an old
  description, and installing an *older* manifest could trust a same-size changed file. `dirty.rs`
  now records the release a write run heads to (`begin`), the stored manifest is used as a shortcut
  only when nothing is pending or the pending run heads to the same release (a resume: unchanged
  files were never touched, changed ones never match the old entry), and `finish` clears it (`end`).
  A second, different release on top of a pending one becomes `*` and stays untrusted until a run
  completes. Cost: none on the normal path; a rollback after an interrupted update hashes once.
* **P5 – duplicated machinery.** `ledger.rs::FailureLedger` is the one implementation of the
  terminal-state rules (`record`, `should_stop`, `settle`); both engines use it, so the precedence
  *cancel > fatal > piece failures* cannot drift. `journal.rs` holds the `Journal` both engines share.
* **P6 – repair pruned differently.** chunked `Repair` now prunes what the previous stored manifest
  listed and the new one does not, like indexed (`prune_stale` reads the stored manifest itself).

Still true:

* Retry layers multiply and are invisible to the UI (see above).
* Preload changes the meaning of `done` / `progress_total` halfway (verify the whole manifest, then
  count only missing bytes). Correct, but it is a sub-state with no name.

Tests: `tests/engines_offline.rs` (in-process CDN): install, free second run, `dirty` shortcut, repair prune; `ledger.rs` and `journal.rs` unit tests. `chunked-plan` is the manual oracle.

## 7. indexed engine — `indexed::Run` and `indexed::segments`

Per file: `trusted? → ranged patch (inspect regions → fetch only differing) → whole-file hash →
segmented download (≥ 32 MiB) → sequential download`. Each step either finishes the file or returns
"not applicable" to the next one, undoing exactly what it had counted (`undo`, `rollback`).

Latches and ledgers:

* `ranges_ok`: one-way `true → false` when a server answers 200 to a `Range` request. It used to be
  set by **searching the error text** for `"ignores Range"` in three places. Fixed (F3): producers and
  consumers share `http::RANGE_IGNORED` / `is_range_ignored`.
* Segment ledger `<part>.segs`: per segment `missing → done`, append-only, header names
  `md5/size/segment size` so a different release starts over. Crash-torn data is caught by the final
  whole-file md5, which restarts the file once from scratch (`fresh_attempt`).
* Hash phase: `to_hash` / `hashed` give the tail of an install its own progress; at most 3 hashes run
  at once.
* The `fetching` counter drives the phase here too, but hashing is counted separately, so indexed never
  had the chunked flicker.
* Same `dirty` protocol as chunked (`.ichigo-indexed/index.dirty`) and the same `FailureLedger`.
* Retention, only when the index declares it (`indexed::retention`, D19). `held` is decided once, before
  anything is written: the version file in `preserve.versionFile` is a dotted number newer than
  `preserve.version`. While held, nothing under `preserve.dir` is fetched, verified or removed. On
  success, unlisted files in `pruneDirs` are removed (symlinks neither followed nor removed). A stored
  index does not vouch for files in a folder the game has since rewritten. Deleting the version file
  and repairing restores the release's copy.
* Tests: `tests/engines_offline.rs::indexed_*`.

## 8. Pre-download life cycle — four markers, one machine

```
 NONE ──begin_preload(v)──▶ PRELOADING(v) ──every job ok──▶ mark_preload_complete(v) ──▶ COMPLETE(v)
   ▲        (target-version = v, complete-version removed;                                    │
   │         a different target clears every cached range first)                              │ update applied
   └────────────────────────── clear_preload_cache ◀──────────────────────────────────────────┘
```

Encoded in: `target-version`, `complete-version`, the per-slot `READY`, and the presence of cached chunks
and `.hdiff` ranges. **chunked `finish` removes only its slot's cache** and tries to remove
`.ichigo-preload/` (which fails silently while the two game-level markers are there), so
`has_cached_preload` stays true after an update until the *caller* calls `clear_preload_cache`. That
call is an unwritten contract between this crate and the launcher.

* **P3 (done)** – `delta::preload_status(game_dir, installed_version) -> PreloadStatus` =
  `NotStarted | InProgress{target} | Ready{target} | Stale{target}` (`Stale` = installed ≥ target, the
  cache can never be applied: clear it). The launcher no longer has to reason about four files.
* Tests: `delta::tests` (life cycle, cache completeness, resume of the same version).

## 9. delta application — `delta::apply_cached_manifest_with`

Per file the state is "which of source / target is on disk": `target matches (size + md5) → skip` is
what makes an interrupted run resumable; otherwise `verify source → apply_hdiff → size → md5 →
rename`; on failure the cached range is deleted so a retry fetches fresh bytes. Deletions run only
after every patch succeeded.

* **P4a (done)** – the loop checks `ctx.cancel` before each file. Each file is atomic (rename) and a
  later run skips the ones already done, so stopping between files is safe; one HDiff application
  still cannot be interrupted. `Phase::is_critical` is now `Finalizing` only.
* **P4b (done)** – `apply_manifest` and `apply_cached_manifest_with` shared a pipeline that had
  drifted. Both now call `patch_one` (source check → patch/copy → size → md5 → atomic rename),
  `already_applied` (resume skip) and `apply_deletions`; the bundle variant gains new-file entries
  and resume-skip. Tests: `delta::tests` (new-file + re-run, cancel between files).

## 10. Extras — `extras::ExtrasManager`

```
 Ready(v) ──newer tag──▶ marker cleared ─▶ Download ─▶ checksum (warn / enforce) ─▶ [extract + merge] ─▶ marker(v) ─▶ Ready(new)
    ▲                          │ any failure                                                                              │
    └──── GitHub unreachable ──┴──▶ Incomplete (marker gone): next call retries
```

* F1 (fixed): the leftover `<asset>.part` of an earlier release was resumed into, splicing two
  versions, and with `enforce_checksums` off nothing noticed. The code *claimed* to prevent this but
  deleted the installed file instead of the `.part`. It also meant a failed download **deleted the
  working FPS unlocker** before the new one existed. Now only the `.part` is removed; `download_file`
  replaces the target with an atomic rename once the bytes are complete.
* Still open: the marker is cleared before the download starts, so while a download is in flight
  `installed_version` is `None` even though the old file is usable. Safe, just conservative.

## 11. HTTP — `http::retry`

`attempt 1..4`, transient errors only (`Network`, 5xx, 429, 408), sleep `500 ms × attempt`, polled
against the cancel flag. F2 (fixed): `get_text` did not wrap the request in `cancel.guard`, so a
cancel during "Resolving" (GitHub release) waited for the 30 s text timeout.

## Changes made, by stage

Each stage was delivered as its own patch, so a compiler complaint could be bisected (the patch files have since been removed, see DECISIONS D12).

| stage | ids | files | behaviour change |
| --- | --- | --- | --- |
| 0 | F1–F4 | `extras.rs`, `http.rs`, `indexed/*` | stale `.part` removed instead of the installed extra; `get_text` cancels at once; one constant for the Range signal |
| 1 | P8, P3, P1 | `game.rs`, `delta.rs`, `chunked/engine.rs` | additive APIs (`interrupted_kind`, `preload_status`); phase no longer flickers while applying a cached pre-download |
| 2 | P2, P6 | `dirty.rs` (new), both engines | stored manifest not trusted after an interrupted update to another release; chunked repair prunes |
| 3 | P4a, P4b | `delta.rs`, `progress.rs` | Pause works between patched files; `Phase::Patching` no longer critical; `apply_manifest` supports new files |
| 4 | P5 | `ledger.rs`, `journal.rs` (new), both engines | none (refactor) |
| 5 | P11 | `tests/engines_offline.rs` | tests only |

## Remaining observations (no change made)

* Extras clear their marker before downloading, so `installed_version` is `None` while an update is in
  flight even though the old file is usable. Conservative, harmless.
* Retry layers multiply (4 HTTP attempts × 3 chunk attempts) with no signal to the UI.
* `Reporter` throttles with one timestamp shared by all phases: treat `Progress` as a hint.
* `CancelToken::from_flag` shares the launcher's flag: it must be reset between jobs.
* Not covered offline yet: resumable `.part` transfers and Range-ignoring servers.

## How to check any change to a machine

```
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

A change that adds a file to the registry in §0, a new `Phase`, or a new terminal error must update
this page.
