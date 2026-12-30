fn main() {
    // The version, for the parts that run without a window. A test build can change it
    // for one build, the way Tauri's own tool passes that on.
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    let read = |text: String| serde_json::from_str::<serde_json::Value>(&text).ok()?["version"].as_str().map(str::to_string);
    let version = std::env::var("TAURI_CONFIG").ok().and_then(read).or_else(|| read(std::fs::read_to_string("tauri.conf.json").unwrap()));
    println!("cargo:rustc-env=LAUNCHER_VERSION={}", version.expect("the version in tauri.conf.json"));
    tauri_build::build()
}
