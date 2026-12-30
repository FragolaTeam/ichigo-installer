# Changing ichigo-installer

Recipes for the changes that come up, the test that guards each area, and what is *not* guarded.
Written to save discovery work: each recipe lists every place that must change together.

## Recipes

**Add a file or directory the installer writes in a game dir**
1. Add the name to `src/layout.rs` and to `names_are_stable` (same file).
2. Add the literal to `DISK_LITERALS` in `build-aux/check-contracts.py` so no other module spells it.
3. Add a row to the registry in `docs/STATE_MACHINES.md` §0 (meaning, owner). Decide: does its
   presence make the game `Incomplete`? If yes it must be a staging dir in `layout::STAGING_DIRS`.
4. "Ready" markers are written last and removed first (AGENTS.md invariant 1).

**Add an `InstallError` variant**
1. `src/error.rs`: variant + `#[error]` text + a category in `category()` (no `_` arm: it will not compile otherwise).
2. Add it to the table test `every_error_has_the_category_its_documentation_promises` and to the table in `docs/CONTRACTS.md` §4.
3. Check `is_transient()` and the retry loops (`http::retry`, `engine::is_permanent`) decide what to do with it.

**Add a field to `Outcome` (chunked or indexed)**
Update the struct, every place that builds it (`finish` / `plan` paths), `indexed-plan` / `chunked-plan`
output, and `tests/engines_offline.rs` assertions. Both `Outcome`s are public: adding a field is a
breaking change for struct-literal users, so say so in the report.

**Change what an engine trusts or skips** (stored manifest, journal, dirty marker)
Read `docs/STATE_MACHINES.md` §6 first. Run `tests/engines_offline.rs`. A change that makes a run
skip hashing in a new situation needs a test in that file that proves the skipped file is still valid.

**Add a background task, lock or global**
Own it (`JoinSet` / `progress::AbortOnDrop`), make it stop on cancel, add a row to `docs/EFFECTS.md` §2.
A `static` also goes in `ALLOWED_STATICS`. A writer of slot files runs under `exclusive::acquire`.

**Add an installation method (a new way of describing a release)**
Outside this crate: implement `method::Installable`, holding `exclusive::acquire` while writing and
staging under `layout::DOWNLOADING_DIR`. New games of an existing method need no code: they are job data.
Inside this crate:
New top-level module, listed in `BACKENDS` in `build-aux/check-contracts.py` and in the layer diagram
of `docs/CONTRACTS.md`. It may import only core modules, never another backend. Reuse `download`,
`journal`, `dirty`, `ledger`, `localfile`, `layout`, `exclusive`; give its job type `new()` +
`validate()` (see `ChunkedJob`), call `validate()` first in every operation, implement
`Installable` for `Bound<YourInstaller, YourJob>`, and name it after its behaviour, not its publisher.

**Move code between modules**
A public path that moves breaks the launcher. Change its imports in the same release, re-record
`docs/public-api.txt` and say so in the commit. No aliases are left behind (DECISIONS D21).

**Add or change an architecture rule** (`build-aux/check-contracts.py`)
A rule is a function `check_x(src) -> [messages]` with a one-line docstring, listed in `RULES`, plus
a mutation for it in `self_test()` (the self-test fails if a rule cannot fail). Messages must say
what broke *and* how to fix it. Prefer an allow-list with a reason over a blanket exception.

**Change the public API on purpose** (add/remove/alter a `pub` item, field, variant or derive)
`python3 build-aux/check-contracts.py --bless-api`, read the diff of `docs/public-api.txt`, and state in
the change that the API changed. Removals and signature changes break the launcher; additions do not.

**Add a dependency**
Add it to `ALLOWED_DEPS` (and to `CRATE_HOMES` if only some modules should use it) and write a
`docs/DECISIONS.md` entry: why it is needed and why std or an existing crate is not enough.

**Bump `ichigo-patcher`**
Change `rev` in `Cargo.toml` and `Cargo.lock` together; run `check.sh full`. `delta` unit tests exercise the patch-application path (cancel between files, cache layout) but there is no known-answer HDiff vector in this repo.

## Test map

| file | pins |
| --- | --- |
| `tests/contracts.rs` | public paths that must keep resolving; invalid jobs fail before any I/O |
| `tests/engines_offline.rs` | chunked and indexed install / second run is free / dirty marker / repair prune; indexed `url`, `pruneDirs`, `preserve` (fake CDN) |
| `tests/game_and_progress.rs` | `GameState`, interrupted kind, `CancelToken`, `Reporter` throttle, `Phase` order |
| `tests/fs_state.rs` | `atomic_write`, flatten/merge, `Marker`, `InstallState` |
| `tests/archive.rs` | extraction formats, path traversal skipped, cancel, corrupt archives |
| `tests/hash.rs` | checksum constructors, file hashing, cancel |
| `tests/extras_releases.rs` | GitHub releases request path, newest stable release, asset url/size/digest |
| unit tests in `src/` | `layout`, `validate`, `version`, `error`, `dirty`, `journal`, `preload`, `ledger`, `exclusive`, `delta`, `chunked/manifest`, `http` |
| unit tests in `src/indexed/retention.rs` | which version file text counts as a version |
| `build-aux/check-contracts.py` | 20 architecture rules (`--list`); `--self-test` proves each can fail |

## Not covered by any test (extra care, add a test with the change)

Resumable `Range` download and Range-ignoring servers (`download`); indexed segmented transfers
(files ≥ 32 MiB, `.segs` ledger) and range patching; `extras` install flow (only release resolution is tested); `tests/` have no
concurrency test beyond `exclusive`'s own.

## Documents move with the code

| if you change | update |
| --- | --- |
| a module's responsibility or dependencies | its `//!`, `docs/CONTRACTS.md` §1, `check-contracts.py` sets |
| any on-disk name or marker semantics | `layout.rs`, `docs/STATE_MACHINES.md` |
| a task, lock, static, cancel behaviour | `docs/EFFECTS.md` |
| a decision someone could reasonably undo | `docs/DECISIONS.md` (new entry, never edit history) |
