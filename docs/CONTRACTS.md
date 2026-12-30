# Contracts of ichigo-installer

What each module promises, what it may depend on, and what callers may rely on. If you change
anything here, change this page in the same commit. `build-aux/check-contracts.py` enforces the
mechanical parts (run it before pushing; CI does).

## 1. Layers and allowed dependencies

```
leaf contracts   layout  version  validate  error
                    ▲
infrastructure   fsutil  hash  progress  state  dirty  journal  ledger  localfile  preload  game  http  download  archive  exclusive  method
                    ▲
backends         chunked  indexed  delta  extras     (never import each other)
```

* **Core never imports a backend.** Anything two backends need lives in core: path safety and
  on-disk names in `layout`, version order in `version`, the pre-download life cycle in `preload`,
  positional file I/O in `localfile`.
* **Backends are siblings.** `chunked`, `indexed`, `delta`, `extras` do not import each other.
  (`delta` used to import the chunked engine for one constant and a removed module for version ordering; `journal` and
  `indexed` used to import `chunked::manifest` for path helpers. Those edges are gone.)
* Old import paths are kept as re-exports (`delta::begin_preload`,
  `game::VERSION_FILE`, `chunked::engine::WORK_DIR`...). `tests/contracts.rs` pins them.

## 2. The on-disk contract

`layout.rs` is the only place that spells a file or directory name. The registry with owners and
meaning is in `STATE_MACHINES.md` §0. Changing a value is a format migration for every installed game.
Two path-safety rules decide what remote data may write: `layout::safe_relative` (manifest, index and
delta paths: no empty, `..`, absolute, `.`, newline or NUL) and `layout::safe_slot`.

Known deliberate difference: `extras` has its own, more lenient `safe_relative` (it also accepts a
leading `./` and does not reject line breaks) because it names GitHub release assets, not game files.

## 3. Inputs and validation

| input | where checked | rule |
| --- | --- | --- |
| `ChunkedJob` / `IndexedJob` | first thing every installer operation does (`job.validate()`), before network or disk | slot not blank; URLs `http(s)://…` |
| `Checksum::sha256` / `md5` | constructor | exact hex length |
| manifest / index file names | when decoding | `layout::safe_relative` |
| chunk names | when decoding the chunked manifest | no `/ \ NUL ? #`, not `.`/`..` |

Rules live in `validate.rs`. They only reject what could never have worked.

## 4. Error contract

Every fallible function returns `Result<T, InstallError>`. Callers decide what to do with
`error.category()` (an exhaustive, `#[non_exhaustive]` enum, so a new variant cannot ship unclassified):

| category | variants | launcher should |
| --- | --- | --- |
| `Cancelled` | `Cancelled` | show nothing; partial work is kept |
| `Network` | `Network`, `HttpStatus` | offer "retry" (`is_transient()` says if it is worth retrying automatically) |
| `Integrity` | `ChecksumMismatch` | offer retry; the bad bytes were discarded |
| `Disk` | `NoSpace`, `Io` | tell the user to fix disk space or permissions, then retry |
| `Incomplete` | `ChunksFailed`, `Incomplete` | offer "resume": running again fetches only what is missing |
| `Data` | `InvalidData`, `Archive` | do not retry the same request; report it |
| `Unsupported` | `UnsupportedArchive` | explain; nothing to retry |

Operation-specific guarantees: an install, repair or pre-download never reports success with
holes; a failed run leaves everything verified so far in place.

## 5. Public API surface

`pub` items are the API. Engines expose one struct each (`ChunkedInstaller`, `IndexedInstaller`) with
`install` / `repair` / `plan` (chunked also `preload`) taking `(&Path, &Job, &JobContext)` and returning an
`Outcome`; the two `Outcome` types have different fields on purpose (chunks vs files).
Everything `pub(crate)` or private is free to change. `chunked::FileChunk`, `ManifestFile` and
`WireManifest` are `#[doc(hidden)]`: exposed for the integration tests only.

`method::Installable` (object safe, implemented for `Bound<Installer, Job>`) is the method-independent
view: `supports` says which operations exist, an unsupported one fails before any effect, and
`execute` returns a `Summary`. `exclusive::acquire` is public for methods defined outside the crate.

## 6. Effects and concurrency

Background tasks, locks, cancellation and the known limits are in `EFFECTS.md`.

## 7. Verification limits

`check-contracts.py` and `cargo test` cover this page. Anything not mechanical (layer intent, the
error table) is checked by review. The rules, what each protects and how to adjust it are in
`docs/FITNESS.md`.
