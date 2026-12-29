//! Which of the apps are on this computer. Only reads, never changes anything.

use crate::catalog::App;
use std::path::PathBuf;

pub struct Installed {
    /// None if the app doesn't say, as with NexaPage 0.3.2 and older on Mac.
    pub version: Option<String>,
    /// The .app on a Mac, the .exe on Windows. None if Windows doesn't say where it is.
    pub path: Option<PathBuf>,
    /// Installed for every user of a PC, which takes an administrator to change.
    pub for_everyone: bool,
}

fn known(version: Option<String>) -> Option<String> {
    version.filter(|v| !v.is_empty() && v.chars().any(|c| ('1'..='9').contains(&c)))
}

#[cfg(target_os = "macos")]
pub fn find(apps: &[App]) -> Vec<Option<Installed>> {
    let mut on_mac = std::collections::HashMap::new();
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"));
    for folder in [Some(PathBuf::from("/Applications")), home].into_iter().flatten() {
        for (id, version, path) in apps_in(&folder) {
            on_mac.entry(id).or_insert(Installed { version, path: Some(path), for_everyone: false });
        }
    }
    apps.iter().map(|a| on_mac.remove(&a.mac.as_ref()?.bundle)).collect()
}

/// The bundle id, version and place of each app in a folder.
#[cfg(target_os = "macos")]
fn apps_in(folder: &std::path::Path) -> Vec<(String, Option<String>, PathBuf)> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "app") && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
        .filter_map(|path| {
            let info: plist::Dictionary = plist::from_file(path.join("Contents/Info.plist")).ok()?;
            let text = |key| info.get(key).and_then(|v| v.as_string()).map(str::to_string);
            Some((text("CFBundleIdentifier")?, known(text("CFBundleShortVersionString")), path))
        })
        .collect()
}

/// The app with this bundle id in an opened download, or one folder down.
#[cfg(target_os = "macos")]
pub fn app_with(bundle: &str, folder: &std::path::Path) -> Option<PathBuf> {
    let inside = std::fs::read_dir(folder).ok()?.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path());
    std::iter::once(folder.to_path_buf()).chain(inside).flat_map(|f| apps_in(&f)).find(|(id, _, _)| id == bundle).map(|(_, _, path)| path)
}

#[cfg(windows)]
pub fn find(apps: &[App]) -> Vec<Option<Installed>> {
    use winreg::{enums::*, RegKey};
    const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut on_pc: Vec<(String, Option<PathBuf>, Installed)> = Vec::new();
    for (root, view) in [(HKEY_CURRENT_USER, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY)] {
        let Ok(list) = RegKey::predef(root).open_subkey_with_flags(LIST, KEY_READ | view) else { continue };
        for key in list.enum_keys().flatten() {
            let Ok(entry) = list.open_subkey_with_flags(&key, KEY_READ | view) else { continue };
            let text = |name: &str| entry.get_value::<String, _>(name).ok();
            let Some(name) = text("DisplayName") else { continue };
            let icon = text("DisplayIcon").map(|i| icon_file(&i));
            on_pc.push((name, icon, Installed { version: known(text("DisplayVersion")), path: None, for_everyone: root == HKEY_LOCAL_MACHINE }));
        }
    }
    apps.iter()
        .map(|a| {
            let win = a.win.as_ref()?;
            let at = on_pc.iter().position(|(name, _, _)| is_entry(name, &win.name))?;
            let (_, icon, found) = on_pc.swap_remove(at);
            Some(Installed { path: icon.map(|i| program(i, &win.name)).filter(|p| p.is_file()), ..found })
        })
        .collect()
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn find(apps: &[App]) -> Vec<Option<Installed>> {
    // For trying the screens on Linux: LAUNCHER_HAVE="nexajot=0.41.0,nexapage="
    let have = std::env::var("LAUNCHER_HAVE").unwrap_or_default();
    apps.iter()
        .map(|a| {
            let version = have.split(',').find_map(|p| p.split_once('=').filter(|(id, _)| *id == a.id))?.1;
            Some(Installed { version: known(Some(version.into())), path: None, for_everyone: false })
        })
        .collect()
}

/// Some installers put the version after the name: "NexaPass 1.5.0".
#[cfg(any(windows, test))]
fn is_entry(entry: &str, name: &str) -> bool {
    entry.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.strip_prefix(' ').is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())))
}

/// DisplayIcon is a file, sometimes in quotes and with ",0" after it.
#[cfg(any(windows, test))]
fn icon_file(icon: &str) -> PathBuf {
    let icon = icon.trim();
    let icon = icon.rsplit_once(',').filter(|(_, n)| n.trim().parse::<i32>().is_ok()).map_or(icon, |(path, _)| path);
    PathBuf::from(icon.trim().trim_matches('"'))
}

/// The icon is usually the program itself. Where it's a picture, as for NexaReel,
/// the program is beside it and has the app's name.
#[cfg(any(windows, test))]
fn program(icon: PathBuf, name: &str) -> PathBuf {
    if icon.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        icon
    } else {
        icon.with_file_name(format!("{name}.exe"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_entries() {
        assert!(is_entry("NexaPass 1.5.0", "NexaPass"));
        assert!(is_entry("NexaJot by NexaSecureAI", "NexaJot by NexaSecureAI"));
        assert!(!is_entry("NexaPass Helper", "NexaPass"));
        assert!(!is_entry("NexaPassport 2", "NexaPass"));
        assert_eq!(icon_file(r#""C:\A, B\App.exe",0"#), PathBuf::from(r"C:\A, B\App.exe"));
        assert_eq!(icon_file(r"C:\A\App.exe"), PathBuf::from(r"C:\A\App.exe"));
    }

    #[test]
    fn a_picture_is_not_the_program() {
        assert_eq!(program(PathBuf::from("a/uninstallerIcon.ico"), "NexaReel"), PathBuf::from("a/NexaReel.exe"));
        assert_eq!(program(PathBuf::from("a/jotly-desktop.exe"), "NexaJot"), PathBuf::from("a/jotly-desktop.exe"));
    }

    #[test]
    fn zero_is_not_a_version() {
        assert_eq!(known(Some("0.0.0".into())), None);
        assert_eq!(known(Some("0.3.0".into())).as_deref(), Some("0.3.0"));
    }
}
