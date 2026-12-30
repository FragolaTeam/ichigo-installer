# Architecture fitness functions

`python3 build-aux/check-contracts.py` runs 20 rules in about 0.1 s with only Python's standard
library: no cargo, no network, no generated state. CI and `build-aux/check.sh` (every lane) run it
and its `--self-test`, which injects one violation per rule and fails if any rule stays silent.
Every message names the file and line, the rule, and the fix.

## Rules

| rule | invariant it protects | to adjust |
| --- | --- | --- |
| `layers` | core never imports a backend; backends never import each other | `CORE` / `BACKENDS` sets |
| `layers_complete` | every module is classified, so none escapes `layers` | classify the new module |
| `no_cycles` | module graph is a DAG (`http` ↔ `download` was a real cycle, now removed) | move the shared piece down |
| `external_crates` | `reqwest`, `prost`, `zip`, `libc`... only in their home modules | `CRATE_HOMES` + DECISIONS entry |
| `dependencies` | direct dependencies are an explicit list; git deps pinned by `rev`; `Cargo.lock` committed | `ALLOWED_DEPS` + DECISIONS entry |
| `disk_literals` | on-disk names spelled only in `layout.rs` (format contract) | add the name to `layout.rs` and `DISK_LITERALS` |
| `ambient_state` | process-wide `static`s are known and justified | `ALLOWED_STATICS` + `EFFECTS.md` |
| `spawn_guard` | no unowned `tokio::spawn` (leaks past cancel/drop) | wrap in `AbortOnDrop` or use `JoinSet` |
| `unsafe` | `unsafe` only in `fsutil.rs`, each block with `// SAFETY:` | do not add; ask first |
| `no_host_effects` | no host binaries (`Command`), no `println!`/`dbg!`/`todo!` in the library | use `tracing` |
| `unwrap` | no `.unwrap()` in production code | return the error |
| `critical_tests` | the tests that guard AGENTS.md invariants exist and run; no `#[ignore]` anywhere | `CRITICAL_TESTS` (replace, do not drop) |
| `tests_documented` | every `tests/*.rs` explains itself and is in the test map | add `//!` and a CHANGING row |
| `public_api` | the public API only changes on purpose (`docs/public-api.txt`) | `--bless-api`, review the diff |
| `orphans` | no file outside the module tree (dead, never compiled) | declare or delete it |
| `module_docs` | every `src` file says what it owns | add `//!` |
| `file_size` | big files do not grow (600 lines; recorded exceptions only shrink) | split, or record why |
| `agent_entry` | `AGENTS.md` exists, stays short, links the validation command and docs | keep it ≤ 100 lines |
| `vendor_neutral` | code, tests and docs name behaviour, never publishers | rename |
| `doc_links` | repo paths cited in the agent docs exist | fix the doc or the path |

## What is deliberately not automated

* **Doc comment on every `pub` item** (88 of 221 lack one today): most are `new`, `is_ready`,
  `version`; forcing prose there duplicates the signature. Types and behaviours that need explaining
  are explained (`//!`, CONTRACTS, EFFECTS). A rule would only produce filler.
* **Coverage percentages**: they reward easy lines. `critical_tests` names the behaviours instead,
  and `CHANGING.md` lists what has no test.
* **Parsing Rust properly** (`syn`, `cargo-modules`, `cargo-deny`, `cargo public-api`): more precise
  but needs a toolchain and network, which is exactly what a sandboxed agent lacks. The regex rules
  work on rustfmt-formatted code and look only at production lines (before `#[cfg(test)]`), strings
  and comments excluded. If a rule ever misfires, fix the rule and add the case to `self_test`.
* **Clippy/rustfmt** already run in `check.sh full` and CI; they are not duplicated.

## Known approximations (low, accepted)

* `public_api` is a text snapshot: it also notices a changed `derive` or a private tuple-struct
  field it normalises away; it cannot see items made public only by a `pub use` glob.
* Test blocks are assumed to be at the end of a file (the repository convention).
* `external_crates` / `layers` match the path `crate::x::` and `name::`; a `use` through a re-export
  alias is not tracked.
