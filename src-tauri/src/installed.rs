//! Which of the apps are on this computer. Only reads, never changes anything.

use crate::catalog::App;
use std::path::PathBuf;

pub struct Installed {
    /// None if the app doesn't say, as with NexaPage 0.3.2 and older on Mac.
    pub version: Option<String>,
    /// The .app on a Mac, the .exe on Windows. None if Windows doesn't say where it is.
    pub path: Option<PathBuf>,
}

fn known(version: Option<String>) -> Option<String> {
    version.filter(|v| !v.is_empty() && v.chars().any(|c| ('1'..='9').contains(&c)))
}

#[cfg(target_os = "macos")]
pub fn find(apps: &[App]) -> Vec<Option<Installed>> {
    use std::collections::HashMap;
    let mut on_mac: HashMap<String, Installed> = HashMap::new();
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"));
    for folder in [Some(PathBuf::from("/Applications")), home].into_iter().flatten() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "app") {
                continue;
            }
            let Ok(info) = plist::from_file::<_, plist::Dictionary>(path.join("Contents/Info.plist")) else { continue };
            let text = |key| info.get(key).and_then(|v| v.as_string()).map(str::to_string);
            if let Some(id) = text("CFBundleIdentifier") {
                on_mac.entry(id).or_insert(Installed { version: known(text("CFBundleShortVersionString")), path: Some(path) });
            }
        }
    }
    apps.iter().map(|a| on_mac.remove(&a.mac.as_ref()?.bundle)).collect()
}

#[cfg(windows)]
pub fn find(apps: &[App]) -> Vec<Option<Installed>> {
    use winreg::{enums::*, RegKey};
    const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut on_pc: Vec<(String, Installed)> = Vec::new();
    for (root, view) in [(HKEY_CURRENT_USER, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY)] {
        let Ok(list) = RegKey::predef(root).open_subkey_with_flags(LIST, KEY_READ | view) else { continue };
        for key in list.enum_keys().flatten() {
            let Ok(entry) = list.open_subkey_with_flags(&key, KEY_READ | view) else { continue };
            let text = |name: &str| entry.get_value::<String, _>(name).ok();
            let Some(name) = text("DisplayName") else { continue };
            let path = text("DisplayIcon").map(|i| icon_program(&i)).filter(|p| p.is_file());
            on_pc.push((name, Installed { version: known(text("DisplayVersion")), path }));
        }
    }
    apps.iter()
        .map(|a| {
            let win = a.win.as_ref()?;
            let at = on_pc.iter().position(|(name, _)| is_entry(name, &win.name))?;
            Some(on_pc.swap_remove(at).1)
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
            Some(Installed { version: known(Some(version.into())), path: None })
        })
        .collect()
}

/// Some installers put the version after the name: "NexaPass 1.5.0".
#[cfg(any(windows, test))]
fn is_entry(entry: &str, name: &str) -> bool {
    entry.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.strip_prefix(' ').is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())))
}

/// DisplayIcon is a program, sometimes in quotes and with ",0" after it.
#[cfg(any(windows, test))]
fn icon_program(icon: &str) -> PathBuf {
    let icon = icon.trim();
    let icon = icon.rsplit_once(',').filter(|(_, n)| n.trim().parse::<i32>().is_ok()).map_or(icon, |(path, _)| path);
    PathBuf::from(icon.trim().trim_matches('"'))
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
        assert_eq!(icon_program(r#""C:\A, B\App.exe",0"#), PathBuf::from(r"C:\A, B\App.exe"));
        assert_eq!(icon_program(r"C:\A\App.exe"), PathBuf::from(r"C:\A\App.exe"));
    }

    #[test]
    fn zero_is_not_a_version() {
        assert_eq!(known(Some("0.0.0".into())), None);
        assert_eq!(known(Some("0.3.0".into())).as_deref(), Some("0.3.0"));
    }
}
