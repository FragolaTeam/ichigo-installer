# ichigo-installer

[![CI](https://github.com/FragolaTeam/ichigo-installer/actions/workflows/ci.yml/badge.svg)](https://github.com/FragolaTeam/ichigo-installer/actions/workflows/ci.yml)

Install, update and repair engine of [Ichigo](https://github.com/FragolaTeam/Ichigo): resumable,
verified downloads, archive extraction, install state and add-on packages. Pure Rust, Unix only,
no external binaries.

## Installation methods

A method is named after how a release is described, not after who publishes it.

| module | release | operations |
| --- | --- | --- |
| `chunked` | manifest of files as hashed, compressed chunks; unchanged chunks are reused | install, repair, preload, plan |
| `indexed` | JSON index of `{dest, md5, size}` files; parallel segments and `Range` patching | install, repair, plan |
| `delta` | manifest of HDiff patches (via [`ichigo-patcher`](https://github.com/FragolaTeam/ichigo-patcher)) | preload, apply |

A new game that uses one of these needs only job data (URLs and slot), no code.

`chunked` and `indexed` share one contract, so callers do not branch on the method:

```rust
use ichigo_installer::indexed::{IndexedInstaller, IndexedJob};
use ichigo_installer::{Bound, Http, Installable, JobContext, Operation};

let installer = IndexedInstaller::new(Http::new("Ichigo/1.0")?);
let game: Box<dyn Installable> =
    Box::new(Bound::new(installer, IndexedJob::new(index_url, base_url)));
let ctx = JobContext::new()
    .with_progress(|p| println!("{:?} {:.0}%", p.phase, p.fraction() * 100.0));
let summary = game.execute(Operation::Install, &game_dir, &ctx).await?;
```

A new method can live in another crate by implementing `Installable` (rules in `src/method.rs`).

## Usage

```toml
[dependencies]
ichigo-installer = { git = "https://github.com/FragolaTeam/ichigo-installer", branch = "main" }
```

Requires Rust 1.89+ and a C compiler (bundled `aws-lc-rs`, `liblzma`, `zstd`). TLS is `rustls`.

Read-only tools that report how much an install would download:

```sh
cargo run --release --bin chunked-plan -- <game_dir> <manifest_url> <chunk_base_url> [slot]
cargo run --release --bin indexed-plan -- <game_dir> <index_url> <base_url>
```

## Development

Start at [`AGENTS.md`](AGENTS.md). Validate with `build-aux/check.sh full`; tests are offline.

## License

GPL-3.0-or-later. Protocol knowledge and part of the design come from
[fischl-rs](https://github.com/TwintailTeam/fischl-rs) (TukanDev / TwintailTeam, GPL-3.0), and the
generic toolbox ideas from
[anime-games-launcher](https://github.com/an-anime-team/anime-games-launcher).
