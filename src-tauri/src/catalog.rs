//! The apps the launcher knows about, from catalog.json.

use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Deserialize)]
pub struct Catalog {
    pub owner: String,
    pub apps: Vec<App>,
    pub games: Vec<Game>,
}

#[derive(Deserialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub desc: String,
    pub mac: Option<Mac>,
    pub win: Option<Win>,
}

/// Download names may hold `*` for the version.
#[derive(Deserialize)]
pub struct Mac {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub bundle: String,
    pub arm: Option<String>,
    pub intel: Option<String>,
}

#[derive(Deserialize)]
pub struct Win {
    #[cfg_attr(not(windows), allow(dead_code))]
    /// As it appears in Windows' list of installed apps, without the version.
    pub name: String,
    pub file: String,
    /// Whether its setup can also install for everyone on the PC, with /allusers.
    #[cfg_attr(not(windows), allow(dead_code))]
    #[serde(default)]
    pub everyone: bool,
}

#[derive(Deserialize, Serialize)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub desc: String,
}

pub static CATALOG: LazyLock<Catalog> =
    LazyLock::new(|| serde_json::from_str(include_str!("../catalog.json")).expect("catalog.json"));

#[derive(Clone, Copy, PartialEq)]
pub enum Computer {
    MacArm,
    MacIntel,
    Windows,
}

impl Computer {
    pub fn this() -> Self {
        // For trying the screens on another system. Not in release builds.
        #[cfg(debug_assertions)]
        match std::env::var("LAUNCHER_AS").as_deref() {
            Ok("mac-arm") => return Self::MacArm,
            Ok("mac-intel") => return Self::MacIntel,
            Ok("windows") => return Self::Windows,
            _ => {}
        }
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_arch = "x86_64") {
            Self::MacIntel
        } else {
            Self::MacArm
        }
    }
}

impl App {
    /// The name of its download for this computer, or None if there isn't one.
    pub fn file(&self, computer: Computer) -> Option<&str> {
        match computer {
            Computer::MacArm => self.mac.as_ref()?.arm.as_deref(),
            Computer::MacIntel => self.mac.as_ref()?.intel.as_deref(),
            Computer::Windows => Some(&self.win.as_ref()?.file),
        }
    }

    /// Why it can't run here.
    pub fn unavailable(&self, computer: Computer) -> Option<&'static str> {
        if self.file(computer).is_some() {
            return None;
        }
        Some(match computer {
            Computer::Windows => "Mac only for now",
            _ if self.mac.is_none() => "Windows only for now",
            _ => "Needs a Mac with an Apple chip",
        })
    }
}

pub fn find(id: &str) -> Option<&'static App> {
    CATALOG.apps.iter().find(|app| app.id == id)
}

/// Whether a file name fits a pattern with at most one `*`.
pub fn fits(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((start, end)) => name.len() >= start.len() + end.len() && name.starts_with(start) && name.ends_with(end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_complete() {
        for app in &CATALOG.apps {
            assert!(app.mac.is_some() || app.win.is_some(), "{} has no download", app.id);
            let patterns = app.mac.iter().flat_map(|m| [&m.arm, &m.intel]).flatten().chain(app.win.iter().map(|w| &w.file));
            for pattern in patterns {
                assert!(pattern.matches('*').count() <= 1, "{pattern}");
            }
            assert!(std::path::Path::new(&format!("../ui/img/{}.webp", app.id)).exists(), "{} has no icon", app.id);
        }
    }

    #[test]
    fn patterns() {
        assert!(fits("NexaShot-*-arm64.dmg", "NexaShot-1.11.1-arm64.dmg"));
        assert!(!fits("NexaShot-*-arm64.dmg", "Snapshot-1.10.0-arm64.dmg"));
        assert!(!fits("NexaShot-Setup-*-x64.exe", "NexaShot-Portable-1.11.1-x64.exe"));
        assert!(!fits("ab*bc", "abc"));
        assert!(fits("NexaDownloader-macOS.zip", "NexaDownloader-macOS.zip"));
    }

    #[test]
    fn reasons() {
        assert_eq!(find("nexaslate").unwrap().unavailable(Computer::Windows), Some("Mac only for now"));
        assert_eq!(find("nexapop").unwrap().unavailable(Computer::MacArm), Some("Windows only for now"));
        assert_eq!(find("nexadub").unwrap().unavailable(Computer::MacIntel), Some("Needs a Mac with an Apple chip"));
        assert_eq!(find("nexajot").unwrap().unavailable(Computer::MacIntel), None);
    }
}
