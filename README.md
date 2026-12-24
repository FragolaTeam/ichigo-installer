# ichigo-installer

[![CI](https://github.com/FragolaTeam/ichigo-installer/actions/workflows/ci.yml/badge.svg)](https://github.com/FragolaTeam/ichigo-installer/actions/workflows/ci.yml)

Install, update and repair engine of [Ichigo](https://github.com/FragolaTeam/Ichigo):
resumable, verified downloads, game installs (HoYoverse *Sophon* and Kuro Games), archive
extraction, install state and add-on packages. Pure Rust, no external binaries
(`tar`, `unzip`, `7z`); the only git dependency is
[`ichigo-patcher`](https://github.com/FragolaTeam/ichigo-patcher), pinned by commit.

Working on the code (humans and AI agents): start at [`AGENTS.md`](AGENTS.md). Design history: [`docs/INSTALLER.md`](docs/INSTALLER.md).

## Modules

| module | job |
| --- | --- |
| `download` | resumable (`Range`), retrying, SHA-256 / MD5 verified file download; `.part` files, cancel keeps them |
| `archive` | path-safe extraction of tar.{xz,gz,zst} and zip with progress and cancellation |
| `sophon` | HoYoverse Sophon engine: chunk manifests, reuse of what is already on disk, install / update / repair |
| `kuro` | Kuro Games (Wuthering Waves) engine: file index, parallel segmented downloads of big files, range patching, install / update / repair |
| `extras` | `ExtrasManager`: [ichigo-unlock](https://github.com/FragolaTeam/ichigo-unlock) from GitHub releases (`ensure_github`) |
| `game` / `state` | on-disk state of a game directory (`NotInstalled` / `Incomplete` / `Ready`) and marker files |
| `progress` | `CancelToken`, `Progress` / `Phase`, throttled `Reporter`, `JobContext` |
| `http` / `fsutil` / `hash` / `error` | shared `reqwest` client, free space, atomic writes, checksums, one error type |
| `layout` / `preload` / `validate` / `version` | on-disk names and path safety, pre-download life cycle, job input rules, version ordering |
| `ldiff` | HoYoverse LDiff manifests and HDiffPatch application (via `ichigo-patcher`) |

## Kuro downloads

A Kuro release is a JSON index of `{dest, md5, size}` files. Install, update, resume and repair are
one operation: look at the disk, keep what matches, fetch the rest.

* Files of 32 MiB or more are split into 8 MiB segments fetched over up to 16 connections and
  written at their offset into a pre-sized `.part`. A ledger (`.segs`) lets an interrupted transfer
  resume segment by segment, even after a restart.
* Bodies are streamed to disk in 1 MiB writes, so memory use does not depend on file or region size.
* Every file is md5-checked before it is moved into place; a mismatch restarts that file once.
* Files with `chunkInfos` are patched in place by `Range`: only the differing regions are fetched.
* A server that ignores `Range` falls back to the sequential downloader automatically.
* A file that cannot be fetched makes the whole operation fail (`Incomplete`), never a finished
  install with holes.

## Usage

Kuro install:

```rust
use ichigo_installer::{Http, JobContext};
use ichigo_installer::kuro::{KuroInstaller, KuroJob};

let http = Http::new("Ichigo/0.2.0")?;
let ctx = JobContext::new()
    .with_progress(|p| println!("{:?} {:.0}%", p.phase, p.fraction() * 100.0));

let job = KuroJob { index_url, base_url };
let outcome = KuroInstaller::new(http).install(&game_dir, &job, &ctx).await?;
```

## Command line helpers

```sh
cargo run --release --bin kuro-plan   -- <game_dir> <index_url> <base_url>
cargo run --release --bin sophon-plan -- <game_dir> <manifest_url> <chunk_base_url>
```

Both only read and hash: they report how much an install or update would really download.

## Tests

```sh
cargo test
```

The suite is offline and fast: hashing and verification, path-safe archive extraction (tar.gz and
zip, including hostile `..` entries), install state and markers, filesystem helpers, cancellation
and progress reporting. Nothing in it touches the network or the HoYoverse / Kuro servers.

## Using it from another crate

```toml
[dependencies]
ichigo-installer = { git = "https://github.com/FragolaTeam/ichigo-installer", tag = "v0.1.0" }
```

Requires Rust 1.85 or newer (edition 2024). TLS is provided by `rustls`
(`reqwest` default), so neither OpenSSL nor `perl` is needed; a C compiler is required at build
time (`aws-lc-rs`, `liblzma` and `zstd` compile bundled C code).

## Origin and license

GPL-3.0-or-later. There is no fischl-rs code left in this crate: the engines are Ichigo
code. `LICENSE` is kept as an acknowledgement because the protocol knowledge (Sophon manifests,
Kuro indexes) and part of the design come from
[fischl-rs](https://github.com/TwintailTeam/fischl-rs) (TukanDev / TwintailTeam, GPL-3.0), and the
small generic toolbox ideas from
[anime-games-launcher](https://github.com/an-anime-team/anime-games-launcher).

## LDiff / HDiffPatch

HoYoverse LDiff patches are applied by [`ichigo-patcher`](https://github.com/FragolaTeam/ichigo-patcher),
FragolaTeam's hardened fork of TwintailTeam's `hdiffpatch-rs` (MIT, it reads HDIFF13, HDIFF19, SF20
and W26 patches). It is the crate's only git dependency, pinned by commit in `Cargo.toml`:

```toml
ichigo-patcher = { git = "https://github.com/FragolaTeam/ichigo-patcher", rev = "<commit>",
                  default-features = false, features = ["codec-all", "hash-all"] }
```

Only the codecs and digests are enabled (KrDiff is not needed: Kuro updates go through HTTP Range
in the `kuro` module). To move to a newer patcher, change `rev`, run `cargo check -p ichigo-installer`
and, in the launcher repository, `build-aux/update-cargo-sources.sh` to refresh the offline Flatpak
sources.

What `ichigo-patcher` changes for Ichigo, compared with the old `hdiffpatch-rs` adapter:

* `ldiff::apply_hdiff` uses `HDiff::try_apply()` and reports the typed `ichigo_patcher::Error`
  (`InvalidPatch`, `SizeMismatch`, `ChecksumMismatch`, `UnsafePath`, ...) inside
  `InstallError::Archive`, instead of a bare `false` and a line on stderr.
* Single-file output is written to `<output>.ichigo-tmp` and renamed only after the patch and the
  digest it carries verified, so a failed patch never leaves a half-written file behind.
* A patch that names a checksum this build cannot compute is refused, never applied unverified.
* Header-driven allocations are bounded and decompressors cannot inflate past their declared size,
  so a corrupt patch bundle fails with an error instead of exhausting memory or panicking.
* `PatchOptions::auto()` lets it pipeline reading and decompression across threads.

The `ldiff` module downloads the selected `DiffManifest`, requests each version-specific patch
range from `<file_path>/<patch_id>` with HTTP Range, and persists the ranges under
`.ichigo-preload/ldiff`. Pre-download never modifies live game files. During a live update, Ichigo
reuses those cached ranges (or downloads any missing ones), applies them through `ichigo-patcher`,
verifies original and resulting MD5/size, and atomically replaces each game file. Manifest-declared
deletions are delayed until all selected patches have succeeded. `ldiff::is_cached_for_url` tells,
without touching the network, whether a job's manifest and all its patch ranges are already cached
(a finished pre-download), so the caller can skip the download and apply the patches directly.
