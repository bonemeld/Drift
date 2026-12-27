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

fn picture(color: [u8; 3]) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(100, 100, image::Rgb(color))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn drawn(page: &drift_types::api::PageStill) -> Vec<image::RgbImage> {
    use base64::Engine as _;
    page.slices
        .iter()
        .map(|slice| base64::engine::general_purpose::STANDARD.decode(slice).unwrap())
        .map(|bytes| image::load_from_memory(&bytes).unwrap().to_rgb8())
        .collect()
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 128, 0];
const WHITE: [u8; 3] = [255, 255, 255];

/// Skipped where neither Chrome nor Edge is installed, as the other tests that drive a real browser are.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_is_drawn_whole_without_its_scripts_or_a_network() {
    if crate::browser::installed().is_none() {
        return;
    }
    let harness = harness().await;
    let folder = folder();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let page = format!(
        "<!doctype html><link rel=stylesheet href='styles/page.css'><link rel=preconnect href='{server}'>\
         <meta http-equiv=refresh content='0;url={server}/gone'><script>document.body.style.background='blue'</script>\
         <IMG src='red one.png'><img src='{server}/seen.png'><iframe src='{server}/frame'></iframe>\
         <div style='height:5000px'></div><p class=end></p>"
    );
    std::fs::create_dir(folder.0.join("styles")).unwrap();
    let style = "body { margin: 0 } img, iframe { display: block; border: 0 } .end { margin: 0; height: 100px; background: green }";
    std::fs::write(folder.0.join("styles/page.css"), style).unwrap();
    std::fs::write(folder.0.join("red one.png"), picture(RED)).unwrap();
    std::fs::write(folder.0.join("page.html"), page).unwrap();
    let path = folder.0.join("page.html");

    let asked = asked(
        &harness,
        "/file/page",
        &[("path", path.to_str().unwrap()), ("width", "800"), ("scale", "1")],
    )
    .await;
    assert_eq!(asked.status(), 200);
    let still: drift_types::api::PageStill = asked.json().await.unwrap();
    let slices = drawn(&still);

    assert_eq!((still.width, still.cut, slices.len()), (800.0, false, 2));
    let tall: u32 = slices.iter().map(image::RgbImage::height).sum();
    assert_eq!(f64::from(tall), still.height);
    assert_eq!(slices[0].get_pixel(50, 50).0, RED);
    assert_eq!(slices[0].get_pixel(700, 50).0, WHITE);
    let last = &slices[1];
    assert_eq!(last.get_pixel(400, last.height() - 50).0, GREEN);
    let reached = listener.accept();
    assert!(reached.is_err(), "the page reached the network: {reached:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_device_is_drawn_only_what_is_in_a_workspace() {
    if crate::browser::installed().is_none() {
        return;
    }
    let harness = harness().await;
    let (inside, outside) = (folder(), folder());
    harness
        .engine
        .store
        .add_workspace(inside.0.to_str().unwrap(), "inside", "")
        .unwrap();
    std::fs::write(outside.0.join("secret.png"), picture(RED)).unwrap();
    let secret = format!("../{}/secret.png", outside.0.file_name().unwrap().to_str().unwrap());
    let page = format!("<body style='margin:0'><img src='{secret}' style='display:block'>");
    for folder in [&inside.0, &outside.0] {
        std::fs::write(folder.join("page.html"), &page).unwrap();
    }
    let query = |folder: &TempDir| {
        let path = folder.0.join("page.html");
        with_query(
            "/file/page",
            &[("path", path.to_str().unwrap()), ("width", "800"), ("scale", "1")],
        )
    };

    let refused = harness.forwarded(&query(&outside)).await.send().await.unwrap();
    assert_eq!(refused.status(), 403);
    let here: drift_types::api::PageStill = harness.get(&query(&inside)).send().await.unwrap().json().await.unwrap();
    assert_eq!(drawn(&here)[0].get_pixel(50, 50).0, RED);
    let away = harness.forwarded(&query(&inside)).await.send().await.unwrap();
    let away: drift_types::api::PageStill = away.json().await.unwrap();
    let away = drawn(&away);
    assert!(away[0].pixels().all(|pixel| pixel.0 != RED));
}
