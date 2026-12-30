# Decisions

Append-only. One entry per decision a future change might be tempted to undo. Format: what was
decided, the alternative that was rejected, and why. Do not rewrite old entries; supersede them.

## D1. On-disk names live in one module (`layout`), old paths are re-exports
Rejected: leave constants in the module that "owns" them. Four modules repeated `"downloading"` and
`".ichigo-preload"` and could drift silently. `check-contracts.py` now forbids the literals elsewhere.

## D2. The pre-download life cycle is its own module (`preload`), not part of `delta`
It is shared by chunked and delta; `delta` used to import the chunked engine for one constant.
`delta::begin_preload` and friends remain as `pub use`.

## D3. Backends are siblings; shared helpers go down, not sideways
`journal`, `indexed` and `delta` had imported `chunked` and a since-removed module for small helpers. Helpers moved to
`layout`, `version`, `localfile`. Rule `layers` enforces it.

## D4. Job validation uses the weakest rules that rule out nonsense (`validate`)
Blank slot, non-http URL. Rejected: stricter URL parsing or slot character sets, because they could
reject inputs that worked before. Runs before any I/O so the error names the field.

## D5. `ErrorCategory` is exhaustive and `#[non_exhaustive]`; `InstallError` got no new variant
A new variant would break downstream exhaustive matches. Categories tell the UI what to do; the
mapping has no `_` arm so a new variant cannot ship unclassified.

## D6. One writer per `(dir, slot)`: queue, do not fail; no new error variant
Rejected: failing the second call (needs a new variant and UI handling), one lock per directory
(would serialise voice packs and game data, which run in parallel today), unique temp names in
`atomic_write` (loses self-healing of stale `.tmp`). `plan` is read-only and takes no lock.

## D7. `extras` keeps its own, more lenient `safe_relative`
It names GitHub release assets (leading `./` allowed), not manifest paths. Unifying would change what is accepted.

## D8. No process-level protection against a second launcher
Ichigo is single-instance. A file lock per game dir was rejected as complexity without a
demonstrated need.

## D9. Blocking tasks are not awaited after an abort
`spawn_blocking` cannot be cancelled; waiting for them would delay every cancel. They poll the token
and only write verified bytes at fixed offsets. Revisit only with a measurement.

## D10. Agents validate with lanes, not one command (`build-aux/check.sh`)
Sandboxes without crates.io cannot run `cargo`. The `offline` lane (rustc only) covers the
dependency-free modules and must be reported as weaker than `full`.

## D11. `patches/` stay in the repository as history, marked as applied (superseded by D12)
They are plain diffs (no messages); the rationale is in `docs/STATE_MACHINES.md`. They stay as a record of what each stage changed; a README there told agents not to apply them. Deleting them is safe if nobody wants the record.

## D12. `patches/` removed
Supersedes D11. They were already applied, an agent could re-apply them, and the rationale lives in
`docs/STATE_MACHINES.md`. The delivered zips of earlier stages are the record.

## D13. Fitness functions are one stdlib-Python script, not a toolchain
Rejected: `cargo-deny`, `cargo-modules`, `cargo public-api`, `syn`-based checks. They need network and
a working cargo, which sandboxed agents lack, and add tools to maintain. Trade-off accepted: regex
rules over rustfmt-formatted production code, each with a mutation in `--self-test`. See `docs/FITNESS.md`.

## D14. No doc-coverage or line-coverage gate
88 of 221 public items have no `///`; they are self-evident (`new`, `version`). A gate would
generate filler. Critical behaviour is protected by name (`CRITICAL_TESTS`) instead.

## D15. The public API is a recorded snapshot (`docs/public-api.txt`)
Any change to a `pub` item, field, variant or derive fails the check until blessed, so the
launcher's contract cannot move by accident. Additions are cheap to bless; removals are loud.

## D16. Steam Linux Runtime management removed
The launcher does not need the runtimes, so `steamrt` is gone, with what only it used: `fsutil::swap_dir`,
`hash::find_in_sums`, `InstallError::UnsupportedPlatform` (never built by anything else). `version`,
`state`, `archive` and `download` stay: games and extras use them. Anything that imported `steamrt::*`,
`swap_dir`, `find_in_sums` or matched `UnsupportedPlatform` must drop it; `steamrt::compare_versions`
is now only `version::compare_versions`. A runtime directory left on disk by an older Ichigo is never touched.

## D17. One temp-name counter and one file-MD5 loop
Three `TEMP_ID` statics (delta, preload, chunked cache) became `fsutil::next_temp_id`; three MD5 file loops
(`hash`, chunked `file_md5`, delta `verify_md5`) became `hash::md5_file_quiet` over one `digest_with`; the
`hex` / `md5_hex` copies became `hash::md5_hex`. delta's repeated temp-path, no-negative and PatchInfo
code is now `temp_next_to`, `non_negative`, `patch_info`. File names and error messages are unchanged.

## D18. Minimum Rust is 1.89
`rust-version` in `Cargo.toml` is enforced by cargo and checked by the `msrv` job in CI, which builds with
exactly that toolchain. Raise both together.

## D19. The file index declares what may be swept and what to leave alone
Games that also update themselves (some are served as a file index) leave stale paks behind
and patch a folder of their own. Rather than naming a game in the engine, the index says so
(`pruneDirs`, `preserve`; `indexed::retention`). Releases that declare neither are unaffected.
Ported from TwintailTeam/fischl-rs `games/elementa.rs`, except that its repair also deletes every
unlisted file in the whole game folder: not ported, it would take user files. An entry may also carry
`url` when its download path is not its file name (content-addressed CDNs).

## D20. Methods are named by behaviour; `Installable` is the common contract
Modules are `chunked`, `indexed` and `delta`. Entries above were reworded to these names.
`method::Installable` lets a caller drive any method, including one defined in another crate, so
`exclusive::acquire` became public. Rejected: a method registry or plugin loading, and publishing
journal / ledger / dirty markers before an external method needs them.

## D21. No aliases or vendor names, in code or on disk
Old public paths were removed and the on-disk names changed, without migration code here: the crate
reads only the current names. An install made with earlier names is re-verified once, files dropped by
that update are not pruned, and unfinished downloads restart. A caller that must avoid this renames the
old directories before calling in.
