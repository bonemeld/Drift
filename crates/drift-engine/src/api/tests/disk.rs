use super::*;

fn folder() -> TempDir {
    let folder = TempDir::new();
    std::fs::create_dir_all(&folder.0).unwrap();
    folder
}

fn with_query(route: &str, query: &[(&str, &str)]) -> String {
    let encoded = |value| percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC);
    let query: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{name}={}", encoded(value)))
        .collect();
    format!("{route}?{}", query.join("&"))
}

async fn asked(harness: &Harness, route: &str, query: &[(&str, &str)]) -> reqwest::Response {
    harness.get(&with_query(route, query)).send().await.unwrap()
}

#[tokio::test]
async fn a_file_reads_whole_up_to_the_size_asked_for() {
    let harness = harness().await;
    let folder = folder();
    let path = folder.0.join("notes & more.txt");
    std::fs::write(&path, b"hello").unwrap();
    let path = path.to_str().unwrap();

    let read = asked(&harness, "/file", &[("path", path), ("limit", "5")]).await;
    assert_eq!(read.headers()["content-type"], "application/octet-stream");
    assert_eq!(read.bytes().await.unwrap().as_ref(), b"hello");
    let large = asked(&harness, "/file", &[("path", path), ("limit", "4")]).await;
    assert_eq!(large.status(), 413);
    let gone = asked(&harness, "/file", &[("path", &format!("{path}.gone")), ("limit", "5")]).await;
    assert_eq!(gone.status(), 404);
}

#[tokio::test]
async fn only_a_whole_path_on_this_computer_is_read() {
    let harness = harness().await;

    for path in ["notes.txt", r"\\server\share\notes.txt", "//server/share/notes.txt"] {
        let refused = asked(&harness, "/file", &[("path", path), ("limit", "5")]).await;
        assert_eq!(refused.status(), 400, "{path}");
        let refused = asked(&harness, "/folders", &[("path", path)]).await;
        assert_eq!(refused.status(), 400, "{path}");
    }
}

#[tokio::test]
async fn a_folder_lists_the_folders_in_it_by_name() {
    let harness = harness().await;
    let folder = folder();
    for name in ["beta", "Alpha", ".git"] {
        std::fs::create_dir(folder.0.join(name)).unwrap();
    }
    std::fs::write(folder.0.join("file.txt"), b"").unwrap();

    let listed = asked(&harness, "/folders", &[("path", folder.0.to_str().unwrap())]).await;
    let listed: serde_json::Value = listed.json().await.unwrap();

    assert_eq!(listed["folders"], serde_json::json!(["Alpha", "beta"]));
    assert_eq!(listed["parent"], folder.0.parent().unwrap().to_str().unwrap());
    assert!(!listed["roots"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_paired_device_reads_only_what_is_in_a_workspace() {
    let harness = harness().await;
    let (inside, outside) = (folder(), folder());
    harness
        .engine
        .store
        .add_workspace(inside.0.to_str().unwrap(), "inside", "")
        .unwrap();
    // A workspace that holds Drift's own data does not open it.
    harness
        .engine
        .store
        .add_workspace(harness.directory.0.to_str().unwrap(), "data", "")
        .unwrap();
    let forwarded = async |path: std::path::PathBuf| {
        let path = with_query("/file", &[("path", path.to_str().unwrap()), ("limit", "100000000")]);
        harness.forwarded(&path).await.send().await.unwrap().status()
    };
    for folder in [&inside.0, &outside.0] {
        std::fs::write(folder.join("notes.txt"), b"hello").unwrap();
    }

    assert_eq!(forwarded(inside.0.join("notes.txt")).await, 200);
    assert_eq!(forwarded(outside.0.join("notes.txt")).await, 403);
    let around = inside.0.join("..").join(outside.0.file_name().unwrap());
    assert_eq!(forwarded(around.join("notes.txt")).await, 403);
    assert_eq!(forwarded(harness.directory.0.join("drift.db")).await, 403);
}
