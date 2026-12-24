//! Public-contract tests: the things other crates (the launcher) rely on and that no single
//! module owns. They pin that historical import paths keep resolving after refactors, that the
//! on-disk names have exactly one definition, and that bad jobs fail before touching the network.
//! See docs/CONTRACTS.md.

use std::cmp::Ordering;

use ichigo_installer::kuro::{self, KuroInstaller, KuroJob};
use ichigo_installer::sophon::engine;
use ichigo_installer::sophon::{SophonInstaller, SophonJob, manifest};
use ichigo_installer::{
    ErrorCategory, Http, InstallError, JobContext, game, layout, ldiff, preload, version,
};

#[test]
fn historical_paths_resolve_to_the_single_definition() {
    assert_eq!(game::INSTALLING_MARKER, layout::INSTALLING_MARKER);
    assert_eq!(game::VERSION_FILE, layout::VERSION_FILE);
    assert_eq!(game::STAGING_DIRS, layout::STAGING_DIRS);
    assert_eq!(engine::WORK_DIR, layout::DOWNLOADING_DIR);
    assert_eq!(engine::PRELOAD_DIR, layout::PRELOAD_DIR);
    assert_eq!(manifest::STORED_DIR, layout::SOPHON_STORED_DIR);
    assert_eq!(kuro::STORED_DIR, layout::KURO_STORED_DIR);
    // The engines stage in a directory that makes the game count as unfinished.
    assert!(game::STAGING_DIRS.contains(&engine::WORK_DIR));
}

#[test]
fn moved_functions_are_reachable_from_their_old_modules() {
    assert_eq!(version::compare_versions("1.2", "1.10"), Ordering::Less);
    let dir = tempfile::tempdir().unwrap();
    ldiff::begin_preload(dir.path(), "2.0").unwrap();
    assert_eq!(
        ldiff::preload_status(dir.path(), Some("1.0")),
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

    let sophon = SophonInstaller::new(http.clone());
    for job in [
        SophonJob::new("", "http://x/m", "http://x/c"),
        SophonJob::new("game", "not a url", "http://x/c"),
        SophonJob::new("game", "http://x/m", ""),
    ] {
        let error = sophon
            .plan(&game_dir, &job, &JobContext::new())
            .await
            .unwrap_err();
        assert!(matches!(error, InstallError::InvalidData(_)), "{error}");
        assert_eq!(error.category(), ErrorCategory::Data);
    }

    let kuro = KuroInstaller::new(http);
    let error = kuro
        .plan(
            &game_dir,
            &KuroJob::new("ftp://x/i", "http://x"),
            &JobContext::new(),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("index_url"), "{error}");
    assert!(!game_dir.exists(), "validation must not touch the disk");
}
