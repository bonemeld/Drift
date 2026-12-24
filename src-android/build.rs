fn main() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dist = manifest.join("../crates/drift-gpui/web/dist");

    // The window built for a browser (`scripts/web-app.ts`), served to the WebView by the app's local proxy.
    std::fs::create_dir_all(&dist).expect("the page's folder is made");
    println!("cargo:rerun-if-changed={}", dist.display());

    tauri_build::build();
}
