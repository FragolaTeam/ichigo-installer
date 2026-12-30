//! Public-contract tests: the things other crates (the launcher) rely on and that no single
//! module owns. They pin that the engines stage where the game looks for unfinished work, and that bad jobs fail before touching the network.
//! See docs/CONTRACTS.md.

use std::cmp::Ordering;
use std::path::Path;

use ichigo_installer::chunked::{ChunkedInstaller, ChunkedJob};
use ichigo_installer::exclusive;
use ichigo_installer::indexed::{IndexedInstaller, IndexedJob};
use ichigo_installer::method::{ExecuteFuture, unsupported};
use ichigo_installer::{
    Bound, ErrorCategory, Http, InstallError, Installable, JobContext, Operation, Summary, layout,
    preload, version,
};

#[test]
fn staging_directories_count_as_unfinished_work() {
    assert!(layout::STAGING_DIRS.contains(&layout::DOWNLOADING_DIR));
}

#[test]
fn the_preload_life_cycle_and_version_order_are_public() {
    assert_eq!(version::compare_versions("1.2", "1.10"), Ordering::Less);
    let dir = tempfile::tempdir().unwrap();
    preload::begin_preload(dir.path(), "2.0").unwrap();
    assert_eq!(
        preload::preload_status(dir.path(), Some("1.0")),
        preload::PreloadStatus::InProgress {
            target: "2.0".into()
        }
    );
}

#[tokio::test]
async fn an_invalid_job_fails_before_any_request_or_disk_write() {
    let http = Http::new("ichigo-installer-test").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let game_dir = dir.path().join("game");

    let chunked = ChunkedInstaller::new(http.clone());
    for job in [
        ChunkedJob::new("", "http://x/m", "http://x/c"),
        ChunkedJob::new("game", "not a url", "http://x/c"),
        ChunkedJob::new("game", "http://x/m", ""),
    ] {
        let error = chunked
            .plan(&game_dir, &job, &JobContext::new())
            .await
            .unwrap_err();
        assert!(matches!(error, InstallError::InvalidData(_)), "{error}");
        assert_eq!(error.category(), ErrorCategory::Data);
    }

    let indexed = IndexedInstaller::new(http);
    let error = indexed
        .plan(
            &game_dir,
            &IndexedJob::new("ftp://x/i", "http://x"),
            &JobContext::new(),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("index_url"), "{error}");
    assert!(!game_dir.exists(), "validation must not touch the disk");
}

/// A method defined outside the crate, driven like the built-in ones.
struct External;

impl Installable for External {
    fn operations(&self) -> &'static [Operation] {
        &[Operation::Install]
    }

    fn execute<'a>(
        &'a self,
        operation: Operation,
        game_dir: &'a Path,
        ctx: &'a JobContext,
    ) -> ExecuteFuture<'a> {
        Box::pin(async move {
            if !self.supports(operation) {
                return Err(unsupported(operation));
            }
            let _lock = exclusive::acquire(game_dir, "external", &ctx.cancel).await?;
            Ok(Summary::default())
        })
    }
}

#[tokio::test]
async fn methods_are_driven_through_one_trait_and_refuse_what_they_cannot_do() {
    let http = Http::new("ichigo-installer-test").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let game_dir = dir.path().join("game");
    let ctx = JobContext::new();

    let methods: Vec<Box<dyn Installable>> = vec![
        Box::new(Bound::new(
            ChunkedInstaller::new(http.clone()),
            ChunkedJob::new("game", "http://x/m", "http://x/c"),
        )),
        Box::new(Bound::new(
            IndexedInstaller::new(http),
            IndexedJob::new("http://x/i", "http://x"),
        )),
        Box::new(External),
    ];
    let preload: Vec<bool> = methods
        .iter()
        .map(|m| m.supports(Operation::Preload))
        .collect();
    assert_eq!(preload, [true, false, false]);
    assert!(methods.iter().all(|m| m.supports(Operation::Install)));

    let error = methods[1]
        .execute(Operation::Preload, &game_dir, &ctx)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("preload"), "{error}");
    assert!(
        !game_dir.exists(),
        "a refused operation must not touch the disk"
    );

    let done = methods[2]
        .execute(Operation::Install, &game_dir, &ctx)
        .await;
    assert_eq!(done.unwrap(), Summary::default());
}
