//! Reads the app list and new logos from the launcher's repository on GitHub, so
//! that a new app shows up without a new launcher. Both are kept for when there's
//! no internet. Nothing here can install anything: a list only says which of this
//! account's repositories hold an app, and downloads are checked as always.

use crate::{
    catalog::{self, BUILT_IN, OWNER, REPO},
    releases,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const LIST: &str = "src-tauri/catalog.json";
const KEPT: &str = "apps.json";

fn address(file: &str) -> String {
    // For testing a list before it's in main. Not in release builds.
    #[cfg(debug_assertions)]
    if let Ok(branch) = std::env::var("LAUNCHER_LIST") {
        return format!("https://raw.githubusercontent.com/{OWNER}/{REPO}/{branch}/{file}");
    }
    format!("https://raw.githubusercontent.com/{OWNER}/{REPO}/main/{file}")
}

/// Goes by the list from last time, if it's newer than the one built in.
pub fn start(folder: &Path) {
    if let Ok(text) = fs::read_to_string(folder.join(KEPT)) {
        let _ = catalog::take(&text);
    }
}

/// Gets the newest list and the logos it needs. If that fails, the list in use stays.
pub fn refresh(folder: &Path) {
    let list = releases::small_file(&address(LIST), 500_000).and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()));
    let Ok(text) = list else { return };
    if catalog::take(&text).is_err() {
        return;
    }
    let _ = fs::create_dir_all(folder.join("logos"));
    let _ = fs::write(folder.join(KEPT), &text);
    let now = catalog::now();
    let logos = now.apps.iter().map(|a| (&a.id, &a.logo)).chain(now.games.iter().map(|g| (&g.id, &g.logo)));
    std::thread::scope(|scope| {
        for (id, sum) in logos.filter_map(|(id, sum)| Some((id, sum.as_ref()?))) {
            let file = folder.join("logos").join(format!("{id}-{sum}.webp"));
            if built_in(id, sum) || file.exists() {
                continue;
            }
            scope.spawn(move || {
                if let Some(logo) = releases::small_file(&address(&format!("ui/img/{id}.webp")), 500_000).ok().filter(|l| is_logo(l, sum)) {
                    let _ = fs::write(file, logo);
                }
            });
        }
    });
}

fn built_in(id: &str, sum: &str) -> bool {
    let mut all = BUILT_IN.apps.iter().map(|a| (&a.id, &a.logo)).chain(BUILT_IN.games.iter().map(|g| (&g.id, &g.logo)));
    all.any(|(i, s)| i == id && s.as_deref() == Some(sum))
}

fn is_logo(file: &[u8], sum: &str) -> bool {
    file.starts_with(b"RIFF") && Sha256::digest(file).iter().take(8).map(|b| format!("{b:02x}")).collect::<String>() == sum
}

/// What the window shows as the app's logo. The launcher's own stands in for one that's missing.
pub fn logo(folder: &Path, id: &str, sum: Option<&str>) -> String {
    match sum {
        Some(sum) if built_in(id, sum) => format!("img/{id}.webp"),
        Some(sum) => match fs::read(folder.join("logos").join(format!("{id}-{sum}.webp"))) {
            Ok(file) if is_logo(&file, sum) => format!("data:image/webp;base64,{}", STANDARD.encode(file)),
            _ => "img/launcher.webp".into(),
        },
        None => "img/launcher.webp".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logos() {
        let folder = std::env::temp_dir().join(format!("nexashelf-logos-{}", std::process::id()));
        fs::create_dir_all(folder.join("logos")).unwrap();
        let known = BUILT_IN.apps[0].logo.as_deref().unwrap();
        assert_eq!(logo(&folder, &BUILT_IN.apps[0].id, Some(known)), format!("img/{}.webp", BUILT_IN.apps[0].id));
        let file = b"RIFFnew";
        let sum: String = Sha256::digest(file).iter().take(8).map(|b| format!("{b:02x}")).collect();
        assert_eq!(logo(&folder, "nexanew", Some(&sum)), "img/launcher.webp");
        let path = folder.join("logos").join(format!("nexanew-{sum}.webp"));
        fs::write(&path, file).unwrap();
        assert!(logo(&folder, "nexanew", Some(&sum)).starts_with("data:image/webp;base64,"));
        fs::write(&path, b"RIFFother").unwrap();
        assert_eq!(logo(&folder, "nexanew", Some(&sum)), "img/launcher.webp");
        assert_eq!(logo(&folder, "nexanew", None), "img/launcher.webp");
        fs::remove_dir_all(folder).unwrap();
    }
}
