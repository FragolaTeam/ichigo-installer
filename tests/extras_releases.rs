//! Pins how `extras` reads the GitHub releases API: the request path, which release wins (newest
//! stable one with files) and how an asset becomes a `Package`. In-process server, no network.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;

use ichigo_installer::extras::{ExtrasManager, GithubRef};
use ichigo_installer::http::Http;
use ichigo_installer::progress::JobContext;

/// Answers one request with `body` and hands back the request line.
fn serve_once(body: &'static str) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut request = String::new();
        reader.read_line(&mut request).unwrap();
        let mut header = String::new();
        while reader.read_line(&mut header).unwrap() > 2 {
            header.clear();
        }
        tx.send(request).unwrap();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    (base, rx)
}

const RELEASES: &str = r#"[
  {"tag_name":"v3-rc","prerelease":true,"published_at":"2026-03-01T00:00:00Z",
   "assets":[{"name":"ichigo-unlock.exe","browser_download_url":"https://x/rc"}]},
  {"tag_name":"v1","published_at":"2026-01-01T00:00:00Z",
   "assets":[{"name":"ichigo-unlock.exe","browser_download_url":"https://x/v1"}]},
  {"tag_name":"v2","published_at":"2026-02-01T00:00:00Z",
   "assets":[{"name":"ichigo-unlock.exe.sha256","browser_download_url":"https://x/v2.sha256"},
             {"name":"ichigo-unlock.exe","browser_download_url":"https://x/v2","size":7,
              "digest":"sha256:2151b604e3429bff440b9fbc03eb3617bc2603cda96c95b9bb05277f9ddba255"}]},
  {"tag_name":"v4-empty","published_at":"2026-04-01T00:00:00Z","assets":[]}
]"#;

#[tokio::test]
async fn the_newest_stable_release_with_files_is_resolved() {
    let (base, request) = serve_once(RELEASES);
    let extras = ExtrasManager::new(Http::new("test").unwrap()).with_github_api_base(base);
    let wanted = GithubRef {
        id: "ichigounlock",
        repo: "FragolaTeam/ichigo-unlock",
        asset: "ichigo-unlock.exe",
    };

    let package = extras
        .fetch_github_package(wanted, &JobContext::default())
        .await
        .unwrap();

    assert!(
        request
            .recv()
            .unwrap()
            .starts_with("GET /repos/FragolaTeam/ichigo-unlock/releases?per_page=10 ")
    );
    assert_eq!(package.version, "v2");
    assert_eq!(package.git_url, "https://x/v2");
    assert_eq!(package.size, 7);
    assert_eq!(
        package.zip_sha256,
        "2151b604e3429bff440b9fbc03eb3617bc2603cda96c95b9bb05277f9ddba255"
    );
}
