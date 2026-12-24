//! Offline regression tests for the Sophon and Kuro engines: a tiny in-process "CDN" serves a
//! manifest/index and the files or chunks it describes, so install, resume, repair and the
//! stored-manifest shortcut can be exercised without a network.
//!
//! What they pin (see docs/STATE_MACHINES.md): the stored manifest is a shortcut (second run =
//! no requests), it stops being one while an update to another release is pending (`dirty`), and a
//! repair prunes what the previous manifest listed.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use ichigo_installer::kuro::{KuroInstaller, KuroJob};
use ichigo_installer::sophon::{
    FileChunk, ManifestFile, SophonInstaller, SophonJob, SophonManifest,
};
use ichigo_installer::{Http, JobContext};
use md5::{Digest, Md5};
use prost::Message;

fn md5_hex(data: &[u8]) -> String {
    ichigo_installer::hash::hex(&Md5::digest(data))
}

/// A throwaway HTTP/1.1 server: `GET <path>` answers with whatever was `put` there, 404 otherwise.
/// Every request path is recorded so tests can count what really crossed the "network".
struct Cdn {
    base: String,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    hits: Arc<Mutex<Vec<String>>>,
}

impl Cdn {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let hits: Arc<Mutex<Vec<String>>> = Arc::default();
        let (served, seen) = (files.clone(), hits.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (served, seen) = (served.clone(), seen.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut request_line = String::new();
                    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
                        return;
                    }
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                            break;
                        }
                    }
                    let path = request_line
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("/")
                        .to_owned();
                    seen.lock().unwrap().push(path.clone());
                    let body = served.lock().unwrap().get(&path).cloned();
                    let response = match body {
                        Some(body) => {
                            let mut out = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            )
                            .into_bytes();
                            out.extend_from_slice(&body);
                            out
                        }
                        None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec(),
                    };
                    let _ = stream.write_all(&response);
                    let _ = stream.flush();
                });
            }
        });
        Self {
            base: format!("http://{address}"),
            files,
            hits,
        }
    }

    fn put(&self, path: &str, body: Vec<u8>) {
        self.files.lock().unwrap().insert(path.to_owned(), body);
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn hits_under(&self, prefix: &str) -> usize {
        self.hits
            .lock()
            .unwrap()
            .iter()
            .filter(|path| path.starts_with(prefix))
            .count()
    }
}

fn http() -> Http {
    Http::new("ichigo-installer-test").unwrap()
}

// ------------------------------------------------------------------------------------- Kuro

fn kuro_index(files: &[(&str, &[u8])]) -> Vec<u8> {
    let resource: Vec<_> = files
        .iter()
        .map(|(dest, data)| {
            serde_json::json!({ "dest": dest, "md5": md5_hex(data), "size": data.len() })
        })
        .collect();
    serde_json::json!({ "resource": resource })
        .to_string()
        .into_bytes()
}

#[tokio::test]
async fn kuro_second_run_is_free_and_a_pending_update_to_another_release_hashes_again() {
    let cdn = Cdn::start();
    let a = vec![1u8; 5000];
    let b = vec![2u8; 3000];
    cdn.put(
        "/index.json",
        kuro_index(&[("a.bin", &a), ("sub/b.bin", &b)]),
    );
    cdn.put("/files/a.bin", a.clone());
    cdn.put("/files/sub/b.bin", b.clone());
    let job = KuroJob {
        index_url: cdn.url("/index.json"),
        base_url: cdn.url("/files"),
    };
    let installer = KuroInstaller::new(http());
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");

    let first = installer
        .install(&game, &job, &JobContext::new())
        .await
        .unwrap();
    assert_eq!(first.files_fetched, 2);
    assert_eq!(fs::read(game.join("a.bin")).unwrap(), a);
    assert_eq!(fs::read(game.join("sub/b.bin")).unwrap(), b);
    assert!(!game.join(".ichigo-kuro/index.dirty").exists());
    assert_eq!(cdn.hits_under("/files/"), 2);

    // Nothing changed: the stored index is trusted and nothing is requested.
    let second = installer
        .install(&game, &job, &JobContext::new())
        .await
        .unwrap();
    assert_eq!((second.files_trusted, second.files_fetched), (2, 0));
    assert_eq!(cdn.hits_under("/files/"), 2);

    // An update to some other release died half way: the stored index no longer describes the
    // disk, so this run must look at the bytes (and, finding them right, still download nothing).
    fs::write(game.join(".ichigo-kuro/index.dirty"), "another-release").unwrap();
    let third = installer
        .install(&game, &job, &JobContext::new())
        .await
        .unwrap();
    assert_eq!((third.files_trusted, third.files_fetched), (0, 0));
    assert_eq!(cdn.hits_under("/files/"), 2);
    assert!(!game.join(".ichigo-kuro/index.dirty").exists());
}

// ----------------------------------------------------------------------------------- Sophon

/// A Sophon manifest (zstd'd protobuf) for `files` (name, chunk payloads), plus the compressed
/// chunks to serve under `/chunks/<name>`.
fn sophon_manifest(files: &[(&str, Vec<Vec<u8>>)]) -> (Vec<u8>, Vec<(String, Vec<u8>)>) {
    let mut entries = Vec::new();
    let mut blobs = Vec::new();
    for (name, parts) in files {
        let whole: Vec<u8> = parts.concat();
        let mut chunks = Vec::new();
        let mut offset = 0u64;
        for part in parts {
            let compressed = zstd::encode_all(&part[..], 0).unwrap();
            let chunk_name = md5_hex(&compressed);
            chunks.push(FileChunk {
                chunk_name: chunk_name.clone(),
                chunk_decompressed_md5: md5_hex(part),
                chunk_on_file_offset: offset,
                chunk_size: compressed.len() as u64,
                chunk_decompressed_size: part.len() as u64,
                something: 0,
                chunk_md5: md5_hex(&compressed),
            });
            blobs.push((chunk_name, compressed));
            offset += part.len() as u64;
        }
        entries.push(ManifestFile {
            name: (*name).to_owned(),
            chunks,
            r#type: 0,
            size: whole.len() as u64,
            md5: md5_hex(&whole),
        });
    }
    let raw = SophonManifest { files: entries }.encode_to_vec();
    (zstd::encode_all(&raw[..], 0).unwrap(), blobs)
}

fn publish_sophon(cdn: &Cdn, manifest_name: &str, files: &[(&str, Vec<Vec<u8>>)]) -> SophonJob {
    let (manifest, blobs) = sophon_manifest(files);
    cdn.put(&format!("/{manifest_name}"), manifest);
    for (name, body) in blobs {
        cdn.put(&format!("/chunks/{name}"), body);
    }
    SophonJob {
        slot: "game".into(),
        manifest_url: cdn.url(&format!("/{manifest_name}")),
        chunk_base: cdn.url("/chunks"),
    }
}

#[tokio::test]
async fn sophon_second_run_is_free_and_a_pending_update_to_another_release_hashes_again() {
    let cdn = Cdn::start();
    let part_one = vec![7u8; 4000];
    let part_two = vec![9u8; 2500];
    let job = publish_sophon(
        &cdn,
        "manifest-v1",
        &[("data/pak.bin", vec![part_one.clone(), part_two.clone()])],
    );
    let installer = SophonInstaller::new(http());
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");

    let first = installer
        .install(&game, &job, &JobContext::new())
        .await
        .unwrap();
    assert_eq!(first.chunks_fetched, 2);
    let expected: Vec<u8> = [part_one.clone(), part_two.clone()].concat();
    assert_eq!(fs::read(game.join("data/pak.bin")).unwrap(), expected);
    assert!(!game.join(".ichigo-sophon/game.dirty").exists());
    assert!(
        !game.join("downloading").exists(),
        "work folder must be gone"
    );
    assert_eq!(cdn.hits_under("/chunks/"), 2);

    let second = installer
        .install(&game, &job, &JobContext::new())
        .await
        .unwrap();
    assert_eq!((second.files_trusted, second.chunks_fetched), (1, 0));
    assert_eq!(cdn.hits_under("/chunks/"), 2);

    fs::write(game.join(".ichigo-sophon/game.dirty"), "another-release").unwrap();
    let third = installer
        .install(&game, &job, &JobContext::new())
        .await
        .unwrap();
    assert_eq!(third.files_trusted, 0);
    assert_eq!((third.chunks_reused, third.chunks_fetched), (2, 0));
    assert_eq!(cdn.hits_under("/chunks/"), 2);
    assert!(!game.join(".ichigo-sophon/game.dirty").exists());
}

#[tokio::test]
async fn sophon_repair_prunes_files_the_new_manifest_no_longer_lists() {
    let cdn = Cdn::start();
    let keep = vec![vec![1u8; 1500]];
    let drop = vec![vec![2u8; 1500]];
    let v1 = publish_sophon(
        &cdn,
        "manifest-v1",
        &[("keep.bin", keep.clone()), ("old.bin", drop.clone())],
    );
    let installer = SophonInstaller::new(http());
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    installer
        .install(&game, &v1, &JobContext::new())
        .await
        .unwrap();
    assert!(game.join("old.bin").is_file());

    let v2 = publish_sophon(&cdn, "manifest-v2", &[("keep.bin", keep)]);
    let repaired = installer
        .repair(&game, &v2, &JobContext::new())
        .await
        .unwrap();
    assert_eq!(repaired.files_pruned, 1);
    assert!(!game.join("old.bin").exists());
    assert!(game.join("keep.bin").is_file());
}
