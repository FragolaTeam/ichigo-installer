# AGENTS.md — ichigo-installer

Rust library (+2 measuring bins) that installs, updates, repairs and pre-downloads games for
[Ichigo](https://github.com/FragolaTeam/Ichigo) and manages add-on packages.
Unix only (`std::os::unix`). Pure Rust, no host binaries. Read this file, then only what your task needs.

## Validate every change

```
build-aux/check.sh            # quick: architecture rules + rustfmt, <1 s, no network
build-aux/check.sh offline    # + unit tests of dependency-free modules (rustc only)
build-aux/check.sh full       # fmt + clippy -D warnings + cargo test (CI; needs crates.io + git)
```
Run `quick` before and after every edit. If you can only run `offline`, say that in your report: it
does **not** compile the engines, `ldiff`, `http`, `exclusive` or `tests/`. Never claim "tests pass"
for what a lane did not run. A failing rule says what broke and how to fix it; `python3 build-aux/check-contracts.py --list` shows
all 19 rules, `--only <rule>` runs one.

## Where things are (open one file, not the tree)

| you want to... | start at |
| --- | --- |
| know who may import whom | `docs/CONTRACTS.md` §1; enforced by `check-contracts.py` |
| know what a file/dir name on disk means, who writes it | `src/layout.rs` + `docs/STATE_MACHINES.md` §0 |
| understand a state machine (game, preload, dirty, journal...) | `docs/STATE_MACHINES.md` |
| know what runs in the background, locks, cancel behaviour | `docs/EFFECTS.md` |
| do a typical change (new field, error variant, on-disk file, backend) | `docs/CHANGING.md` (recipes + test map) |
| know why something is the way it is | `docs/DECISIONS.md` |
| classify an error for the UI | `InstallError::category()` in `src/error.rs` |
| know what each architecture rule protects and how to adjust it | `docs/FITNESS.md` |

`docs/INSTALLER.md` is design history (phases, roadmap): useful for *why*, not for *what is true now*.
`docs/public-api.txt` is the recorded public API; a change to it is deliberate (`--bless-api`, see CHANGING).

## Invariants (each has a test or a rule; breaking one corrupts installs)

1. **Ready marker last, removed first.** Version file, `READY`, `complete-version`, `.ichigo-ready`.
2. **Stage, then rename.** Files appear in the game dir complete or not at all (`.part` → rename).
3. **A stored manifest is a shortcut, never truth** while its `*.dirty` marker says an update is pending.
4. **On-disk names are spelled once**, in `layout.rs`. Changing a value is a format migration.
5. **Engines never import each other**; core never imports a backend (layers in CONTRACTS §1).
6. **One writer per `(game dir, slot)`**: operations take `exclusive::acquire`; `plan` is read-only.
7. **Every spawned task is owned**: `JoinSet` or `AbortOnDrop`. No bare `tokio::spawn`, no new `static`
   without an entry in `ALLOWED_STATICS` and `docs/EFFECTS.md`.
8. **Remote data decides file names only through `layout::safe_relative`.**
9. **Hashes are never skipped to go faster**; trust comes from the stored manifest or the journal.
10. **Errors are `InstallError`**; a new variant must get a category (the `match` has no `_` arm).

## Conventions

* Behaviour preserved unless the task says otherwise; public paths stay valid (move code, then `pub use`).
* Small reversible steps; simplify before abstracting; no speculative generality.
* Every `src/**/*.rs` and `tests/*.rs` starts with a `//!` that says what it owns or pins.
* No `.unwrap()` in production code (tests may). Blocking I/O only inside `spawn_blocking`.
* Cancellation: poll `ctx.cancel`; waiting uses `sleep_unless_cancelled` / `cancel.guard`.
* Tests: offline only (in-process fake CDN in `tests/engines_offline.rs`); no real network, ever.
* Commit parts of a change separately if they can be reverted separately.

## Gotchas

* `Cargo.toml` pins `ichigo-patcher` by git `rev`; bump it deliberately, never "update all".
* The throttled `Reporter` can deliver an old phase after a new one: treat `Progress` as a hint.
* `CancelToken::from_flag` never resets: a reused flag starts the next job cancelled.
* `safe_slot` is not injective; `extras::safe_relative` is intentionally more lenient (CONTRACTS §2).
* Sophon and Kuro `Outcome` differ on purpose (chunks vs files).
* Without network, `cargo` cannot resolve the git dependency: use `check.sh offline`.

## Finishing a task

State which lane you ran and its result, what you could not verify, and which docs you updated.
If you changed a contract, the matching doc is part of the same change (rules in `docs/CHANGING.md`).
