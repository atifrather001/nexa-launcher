//! The apps the launcher knows about. It has catalog.json built in, and reads the
//! same file online (see online.rs), so that a new app needs no new launcher.

use serde::Deserialize;
use std::sync::{LazyLock, RwLock};

/// Whose repositories the apps come from. The list can't change this, so whatever
/// it says, only releases from this GitHub account are ever installed.
pub const OWNER: &str = "atifrather001";
/// The launcher's own repository, for its list, Check for Updates and the About buttons.
pub const REPO: &str = "nexashelf";

pub struct Catalog {
    /// Raised with every change. A list with a lower one is older, and isn't used.
    pub revision: u32,
    pub apps: Vec<App>,
    pub games: Vec<Game>,
    text: String,
}

#[derive(Deserialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub desc: String,
    /// The start of the SHA-256 checksum of ui/img/<id>.webp.
    pub logo: Option<String>,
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

#[derive(Deserialize)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub desc: String,
    pub logo: Option<String>,
}

pub static BUILT_IN: LazyLock<Catalog> = LazyLock::new(|| read(include_str!("../catalog.json")).expect("catalog.json"));

static ONLINE: RwLock<Option<&'static Catalog>> = RwLock::new(None);

/// The launcher itself, which isn't in the list.
pub static LAUNCHER: LazyLock<App> = LazyLock::new(|| {
    let mac = || Some("NexaShelf-*-macOS-universal.dmg".to_string());
    App {
        id: "nexashelf".into(),
        name: "NexaShelf".into(),
        repo: REPO.into(),
        desc: String::new(),
        logo: None,
        // A test build beside someone's real NexaShelf has another one.
        mac: Some(Mac { bundle: option_env!("LAUNCHER_BUNDLE").unwrap_or("com.nexasecure.launcher").into(), arm: mac(), intel: mac() }),
        win: Some(Win { name: "NexaShelf".into(), file: "NexaShelf-*-Windows-x64-Setup.exe".into(), everyone: false }),
    }
});

/// The list to go by. It can change during a check, so a command asks for it once.
pub fn now() -> &'static Catalog {
    ONLINE.read().unwrap().unwrap_or(&BUILT_IN)
}

/// Goes by this list from now on, unless it's older than the one in use.
pub fn take(text: &str) -> Result<(), String> {
    let new = read(text)?;
    let mut online = ONLINE.write().unwrap();
    let old = online.unwrap_or(&BUILT_IN);
    if new.revision < old.revision {
        return Err("It's older than the list in use.".into());
    }
    if new.text != old.text {
        // Never freed, as running commands still use the old one. It's a few kilobytes a change.
        *online = Some(Box::leak(Box::new(new)));
    }
    Ok(())
}

/// Reads a list. An entry that this version can't use is left out, so that a later
/// kind of app doesn't keep the others from showing.
fn read(text: &str) -> Result<Catalog, String> {
    #[derive(Deserialize)]
    struct Raw {
        revision: u32,
        apps: Vec<serde_json::Value>,
        games: Vec<serde_json::Value>,
    }
    fn usable<T: serde::de::DeserializeOwned>(raw: Vec<serde_json::Value>, id: fn(&T) -> &str, good: fn(&T) -> bool) -> Vec<T> {
        let mut list: Vec<T> = Vec::new();
        for entry in raw.into_iter().filter_map(|v| serde_json::from_value(v).ok()).filter(good) {
            if !list.iter().any(|e| id(e) == id(&entry)) {
                list.push(entry);
            }
        }
        list
    }
    let raw: Raw = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let apps = usable(raw.apps, |a: &App| &a.id, App::good);
    let games = usable(raw.games, |g: &Game| &g.id, |g| words(&g.id, &g.name, &g.repo, &g.desc, &g.logo));
    if apps.is_empty() {
        return Err("It has no apps.".into());
    }
    Ok(Catalog { revision: raw.revision, apps, games, text: text.into() })
}

/// These end up in file names, web addresses and on the screen.
fn words(id: &str, name: &str, repo: &str, desc: &str, logo: &Option<String>) -> bool {
    let only = |s: &str, most: usize, also: &str| !s.is_empty() && s.len() <= most && s.chars().all(|c| c.is_ascii_alphanumeric() || also.contains(c));
    let line = |s: &str, most: usize| !s.trim().is_empty() && s.chars().count() <= most && !s.chars().any(char::is_control);
    only(id, 40, "-")
        && !id.chars().any(|c| c.is_ascii_uppercase())
        && only(repo, 100, "-_.")
        && !repo.starts_with('.')
        && line(name, 40)
        && line(desc, 120)
        && logo.as_ref().is_none_or(|l| l.len() == 16 && l.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')))
}

/// One file or folder name, not a path.
fn plain(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 120 && !name.starts_with('.') && !name.chars().any(|c| c.is_control() || r#"/\:"<>|?"#.contains(c))
}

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
    fn good(&self) -> bool {
        let pattern = |p: &String| plain(p) && p.matches('*').count() <= 1;
        words(&self.id, &self.name, &self.repo, &self.desc, &self.logo)
            && self.id != LAUNCHER.id
            && (self.mac.is_some() || self.win.is_some())
            && self.mac.as_ref().is_none_or(|m| plain(&m.bundle) && m.bundle != "com.nexasecure.launcher" && m.arm.iter().chain(&m.intel).all(pattern))
            && self.win.as_ref().is_none_or(|w| plain(&w.name) && !w.name.contains('*') && w.name != "NexaShelf" && pattern(&w.file))
    }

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
    now().apps.iter().find(|app| app.id == id)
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

    /// The launchers in use read this file too, so a mistake here reaches everyone.
    #[test]
    fn catalog_is_complete() {
        use sha2::{Digest, Sha256};
        let raw: serde_json::Value = serde_json::from_str(include_str!("../catalog.json")).unwrap();
        for (kind, usable) in [("apps", BUILT_IN.apps.len()), ("games", BUILT_IN.games.len())] {
            assert_eq!(raw[kind].as_array().unwrap().len(), usable, "one of the {kind} can't be used");
        }
        let logos = BUILT_IN.apps.iter().map(|a| (&a.id, &a.logo)).chain(BUILT_IN.games.iter().map(|g| (&g.id, &g.logo)));
        for (id, logo) in logos {
            let file = std::fs::read(format!("../ui/img/{id}.webp")).unwrap_or_else(|_| panic!("{id} has no logo in ui/img"));
            let sum: String = Sha256::digest(&file).iter().take(8).map(|b| format!("{b:02x}")).collect();
            assert_eq!(logo.as_deref(), Some(sum.as_str()), "the logo of {id} was changed. Put its new checksum in catalog.json");
        }
    }

    const ONE: &str = r#"{ "id": "nexanew", "name": "NexaNew", "repo": "NexaNew", "desc": "New", "win": { "name": "NexaNew", "file": "NexaNew-*.exe" } }"#;

    fn list(revision: u32, apps: &str) -> String {
        format!(r#"{{ "revision": {revision}, "apps": [{apps}], "games": [] }}"#)
    }

    #[test]
    fn leaves_out_what_it_cannot_use() {
        let ids = |apps: &str| read(&list(1, apps)).map(|c| c.apps.into_iter().map(|a| a.id).collect::<Vec<_>>());
        assert_eq!(ids(ONE).unwrap(), ["nexanew"]);
        // The same id twice, a kind of download from the future, and a new field.
        let later = ONE.replace("nexanew", "later").replace(r#""file": "NexaNew-*.exe""#, r#""store": "x""#);
        let field = ONE.replace("nexanew", "field").replace(r#""desc""#, r#""tags": ["a"], "desc""#);
        assert_eq!(ids(&[ONE, ONE, &later, &field].join(",")).unwrap(), ["nexanew", "field"]);
        for (from, to) in [
            (r#""id": "nexanew""#, r#""id": "../nexanew""#),
            (r#""id": "nexanew""#, r#""id": "a\" onerror=\"x""#),
            (r#""repo": "NexaNew""#, r#""repo": "../someone/else""#),
            (r#""repo": "NexaNew""#, r#""repo": "..""#),
            ("NexaNew-*.exe", "../NexaNew-*.exe"),
            ("NexaNew-*.exe", "*NexaNew-*.exe"),
            (r#""win": { "name": "NexaNew""#, r#""win": { "name": "..\\\\x""#),
            (r#""win": { "name": "NexaNew""#, r#""win": { "name": "NexaShelf""#),
            (r#""desc": "New""#, r#""desc": "New", "logo": "../../x""#),
            (r#""desc": "New""#, r#""desc": """#),
        ] {
            assert!(ONE.contains(from));
            assert!(ids(&ONE.replace(from, to)).is_err(), "{to} was taken");
        }
        assert!(read("<html>").is_err() && read("{}").is_err());
    }

    #[test]
    fn takes_a_newer_list_and_keeps_it_over_an_older_one() {
        let next = BUILT_IN.revision + 1;
        // The other tests look up the apps that are built in, so they stay in the list.
        let mut all: serde_json::Value = serde_json::from_str(include_str!("../catalog.json")).unwrap();
        all["revision"] = next.into();
        all["apps"].as_array_mut().unwrap().push(serde_json::from_str(ONE).unwrap());
        take(&all.to_string()).unwrap();
        assert!(find("nexanew").is_some());
        assert!(take(&list(next - 1, ONE)).is_err() && take(&list(next + 1, "")).is_err() && take("oops").is_err());
        assert_eq!(now().apps.len(), BUILT_IN.apps.len() + 1);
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
