//! A public repository opened from GitHub without a clone: the tree is
//! listed at once and a file's text is fetched when the file is opened. The
//! GitHub of these tests is a local server; nothing leaves the machine.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use egui_kittest::kittest::Queryable;
use serde_json::json;

use crate::common::*;

/// A GitHub with one repository, `demo/shop`, and the paths it was asked.
fn fake_github() -> (String, Arc<Mutex<Vec<String>>>) {
    use base64::Engine as _;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            if reader.read_line(&mut request).is_err() {
                continue;
            }
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
            log.lock().unwrap().push(path.clone());
            let content = |text: &str| {
                json!({"type": "file", "size": text.len(), "content": base64::engine::general_purpose::STANDARD.encode(text)}).to_string()
            };
            let (status, body) = match path.as_str() {
                "/repos/demo/shop" => (200, json!({"default_branch": "trunk"}).to_string()),
                "/repos/demo/shop/git/trees/trunk?recursive=1" => (
                    200,
                    json!({"sha": "abc123def4567890", "truncated": false, "tree": [
                        {"path": "src", "type": "tree"},
                        {"path": "src/main.rs", "type": "blob", "size": 40},
                        {"path": "src/util.rs", "type": "blob", "size": 18},
                        {"path": "README.md", "type": "blob", "size": 7},
                    ]})
                    .to_string(),
                ),
                "/repos/demo/shop/contents/src/main.rs?ref=abc123def4567890" => (200, content("mod util;\n\nfn main() { util::hello(); }\n")),
                "/repos/demo/shop/contents/src/util.rs?ref=abc123def4567890" => (200, content("pub fn hello() {}\n")),
                _ => (404, json!({"message": "Not Found"}).to_string()),
            };
            let _ = stream.write_all(
                format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes(),
            );
        }
    });
    (api, seen)
}

/// Steps frames until `done`, while the workers answer.
fn wait_for(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done(app) {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.step();
    }
    app.step();
}

#[test]
fn a_public_repository_opens_from_github_and_its_files_are_fetched_when_opened() {
    let (api, seen) = fake_github();
    let cache = tempfile::tempdir().unwrap();
    let mut app = app();
    app.app_state_mut().github.api = Some(api);
    app.app_state_mut().github.cache = Some(cache.path().to_path_buf());

    // The palette's command opens the dialog.
    spatialcoding::commands::run(app.app_state_mut(), "ui:openGitHubRepository", &json!({})).unwrap();
    app.run();
    app.get_by_label("GitHub repository").focus();
    app.run();
    type_text(&mut app, "demo/shop");
    app.get_by_label("Open repository").click();
    wait_for(&mut app, "the tree", |a| a.app_state().github.remote.is_some());

    // The tree is the Workspace: the files are listed, none was fetched.
    let root = app.app_state().github.remote.as_ref().unwrap().root.clone();
    assert_eq!(app.app_state().loaded_dir.as_deref(), Some(root.as_path()));
    assert!(root.ends_with("demo/shop@abc123def456"), "{}", root.display());
    assert!(!app.app_state().github.dialog_open, "the dialog closes when the repository opens");
    let contents = |seen: &Arc<Mutex<Vec<String>>>| seen.lock().unwrap().iter().filter(|p| p.contains("/contents/")).cloned().collect::<Vec<_>>();
    assert!(contents(&seen).is_empty(), "no file is fetched before it is opened");
    assert_eq!(std::fs::read_to_string(root.join("src/main.rs")).unwrap(), "");
    for file in ["src/main.rs", "src/util.rs", "README.md"] {
        assert!(root.join(file).is_file(), "{file}");
    }

    // Opening a file fetches that file, and only that one.
    let id = spatialcoding::workspace::open_file(app.app_state_mut(), &root.join("src/util.rs"));
    wait_for(&mut app, "the text of util.rs", |a| a.app_state().node_store.get_file(id).is_some_and(|node| !node.content.is_empty()));
    assert_eq!(app.app_state().node_store.get_file(id).unwrap().content, "pub fn hello() {}\n");
    assert_eq!(contents(&seen), ["/repos/demo/shop/contents/src/util.rs?ref=abc123def4567890"]);
    assert_eq!(std::fs::read_to_string(root.join("src/util.rs")).unwrap(), "pub fn hello() {}\n", "kept in the cache");
    // A few more frames ask for nothing again.
    for _ in 0..5 {
        app.step();
    }
    assert_eq!(contents(&seen).len(), 1);

    // The second file arrives the same way and the two are linked.
    let main = spatialcoding::workspace::open_file(app.app_state_mut(), &root.join("src/main.rs"));
    wait_for(&mut app, "the text of main.rs", |a| a.app_state().node_store.get_file(main).is_some_and(|node| !node.content.is_empty()));
    app.settle_edges();
    assert!(app.app_state().edge_store.all_edges().any(|edge| edge.source_node == main && edge.target_node == id), "main.rs uses util.rs");
    assert_eq!(contents(&seen).len(), 2);
}

#[test]
fn a_repository_that_cannot_be_read_says_why_in_the_dialog() {
    let (api, _seen) = fake_github();
    let cache = tempfile::tempdir().unwrap();
    let mut app = app();
    app.app_state_mut().github.api = Some(api);
    app.app_state_mut().github.cache = Some(cache.path().to_path_buf());
    app.app_state_mut().github.dialog_open = true;
    app.run();

    // Not a repository name: nothing is asked.
    app.get_by_label("GitHub repository").focus();
    app.run();
    type_text(&mut app, "shop");
    app.get_by_label("Open repository").click();
    app.run();
    app.get_by_label_contains("owner/repo");
    assert!(!app.app_state().github.is_loading());

    // A repository GitHub does not have.
    app.app_state_mut().github.input = "demo/gone".into();
    app.run();
    app.get_by_label("Open repository").click();
    app.step();
    assert!(app.app_state().github.is_loading(), "the click asks for the tree");
    wait_for(&mut app, "the answer", |a| !a.app_state().github.is_loading());
    app.get_by_label_contains("was not found on GitHub");
    assert!(app.app_state().github.remote.is_none());
    assert!(app.app_state().github.dialog_open, "the dialog stays to try again");
    assert_eq!(app.app_state().loaded_dir, None);
}
