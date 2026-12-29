#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod installed;
mod releases;

use catalog::{Computer, CATALOG};
use releases::{Found, Version};
use serde::Serialize;
use std::{path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

/// The launcher's own repository, for Check for Updates and the About buttons.
const REPO: &str = "nexa-launcher";

struct Known(Mutex<Found>);

#[derive(Serialize)]
struct Row {
    id: &'static str,
    name: &'static str,
    desc: &'static str,
    unavailable: Option<&'static str>,
    installed: bool,
    version: Option<String>,
    can_open: bool,
    update: bool,
    failed: bool,
    versions: Vec<Version>,
}

#[derive(Serialize)]
struct List {
    /// Seconds since 1970, or 0 if GitHub was never asked.
    checked: u64,
    apps: Vec<Row>,
    games: &'static [catalog::Game],
}

fn list(found: &Found) -> List {
    let computer = Computer::this();
    let apps = CATALOG
        .apps
        .iter()
        .zip(installed::find(&CATALOG.apps))
        .map(|(app, have)| {
            let versions = if app.file(computer).is_some() { found.apps.get(&app.id).cloned().unwrap_or_default() } else { vec![] };
            let version = have.as_ref().and_then(|i| i.version.clone());
            let update = matches!((&version, versions.first()), (Some(v), Some(new)) if releases::compare(&new.version, v).is_gt());
            Row {
                id: &app.id,
                name: &app.name,
                desc: &app.desc,
                unavailable: app.unavailable(computer),
                installed: have.is_some(),
                can_open: have.is_some_and(|i| i.path.is_some()),
                version,
                update,
                failed: found.failed.contains(&app.id),
                versions,
            }
        })
        .collect();
    List { checked: found.when, apps, games: &CATALOG.games }
}

fn kept(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_cache_dir().ok()?.join("releases.json"))
}

/// What is known already, without asking GitHub.
#[tauri::command(async)]
fn show(known: State<Known>) -> List {
    list(&known.0.lock().unwrap())
}

/// Asks GitHub for the newest versions.
#[tauri::command(async)]
fn check(app: AppHandle, known: State<Known>) -> Result<List, String> {
    let before = known.0.lock().unwrap().clone();
    let found = releases::check(Computer::this(), before)?;
    if let Some(file) = kept(&app) {
        releases::save(&file, &found);
    }
    let result = list(&found);
    *known.0.lock().unwrap() = found;
    Ok(result)
}

#[derive(Serialize)]
struct SelfCheck {
    newest: Option<String>,
    update: bool,
}

#[tauri::command(async)]
fn check_launcher(app: AppHandle) -> Result<SelfCheck, String> {
    let newest = releases::newest_launcher(REPO)?.map(|(version, _)| version);
    let update = newest.as_ref().is_some_and(|v| releases::compare(v, &app.package_info().version.to_string()).is_gt());
    Ok(SelfCheck { newest, update })
}

#[tauri::command(async)]
fn open_app(app: AppHandle, id: &str) -> Result<(), String> {
    let at = CATALOG.apps.iter().position(|a| a.id == id).ok_or("That app isn't in the list.")?;
    let path = installed::find(&CATALOG.apps).swap_remove(at).and_then(|i| i.path).ok_or("It isn't on this computer any more.")?;
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

/// Opens one of a few known pages in the browser. The window can't name an address itself.
#[tauri::command(async)]
fn open_page(app: AppHandle, page: &str, id: Option<&str>, version: Option<&str>, known: State<Known>) -> Result<(), String> {
    let mine = format!("https://github.com/{}/{REPO}", CATALOG.owner);
    let url = match (page, id) {
        ("github", _) => mine,
        ("issue", _) => mine + "/issues/new",
        ("releases", _) => mine + "/releases",
        ("game", Some(id)) => {
            let game = CATALOG.games.iter().find(|g| g.id == id).ok_or("That game isn't in the list.")?;
            format!("https://{}.github.io/{}/", CATALOG.owner, game.repo)
        }
        ("version", Some(id)) => {
            let repo = &catalog::find(id).ok_or("That app isn't in the list.")?.repo;
            let start = format!("https://github.com/{}/{repo}/releases", CATALOG.owner);
            let found = known.0.lock().unwrap();
            let page = found.apps.get(id).and_then(|l| l.iter().find(|v| Some(v.version.as_str()) == version)).map(|v| v.page.clone());
            page.filter(|p| p.to_lowercase().starts_with(&start.to_lowercase())).unwrap_or(start)
        }
        _ => return Err("That page isn't known.".into()),
    };
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct About {
    name: String,
    version: String,
    system: String,
    tauri: &'static str,
    webview: String,
    license: &'static str,
}

#[tauri::command(async)]
fn about(app: AppHandle) -> About {
    let os = os_info::get();
    About {
        name: app.config().product_name.clone().unwrap_or_default(),
        version: app.package_info().version.to_string(),
        system: format!("{} {} ({})", os.os_type(), os.version(), std::env::consts::ARCH),
        tauri: tauri::VERSION,
        webview: tauri::webview_version().unwrap_or_else(|_| "unknown".into()),
        license: include_str!("../../LICENSE"),
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let found = kept(app.handle()).map(|f| releases::load(&f)).unwrap_or_default();
            app.manage(Known(Mutex::new(found)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![show, check, check_launcher, open_app, open_page, about])
        .run(tauri::generate_context!())
        .expect("the launcher couldn't start");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks GitHub for real: cargo test live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live() {
        for (computer, count) in [(Computer::MacArm, 10), (Computer::MacIntel, 7), (Computer::Windows, 10)] {
            let found = releases::check(computer, Found::default()).unwrap();
            assert_eq!(found.failed, Vec::<String>::new());
            assert_eq!(found.apps.values().filter(|v| !v.is_empty()).count(), count);
            if let Ok(folder) = std::env::var("LIVE_LISTS") {
                std::env::set_var("LAUNCHER_AS", ["mac-arm", "mac-intel", "windows"][computer as usize]);
                std::fs::write(format!("{folder}/list-{}.json", computer as usize), serde_json::to_vec(&list(&found)).unwrap()).unwrap();
            }
            assert!(found.apps.values().flatten().all(|v| v.digest.as_ref().is_some_and(|d| d.starts_with("sha256:"))));
        }
    }
}
