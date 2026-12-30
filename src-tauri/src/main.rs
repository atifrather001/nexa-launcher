#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod install;
mod installed;
mod itself;
mod online;
mod releases;
mod running;

use catalog::{Computer, LAUNCHER, OWNER, REPO};
use install::{Outcome, Step};
use releases::{Found, Version};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        Mutex,
    },
};
use tauri::{ipc::Channel, AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

/// From tauri.conf.json, as build.rs passes it on.
const VERSION: &str = env!("LAUNCHER_VERSION");

struct Known(Mutex<Found>);

/// How the last update of the launcher itself went.
struct Ended(Option<itself::Ended>);

/// Apps that were put back to an older version, and stay on it.
struct Pinned(Mutex<BTreeSet<String>>);

/// Held by the one install that may run at a time.
struct Installing(Mutex<()>);

/// Whether an app is being put in place right now, when quitting could break it.
static PLACING: AtomicBool = AtomicBool::new(false);

#[derive(Serialize)]
struct Row {
    id: &'static str,
    name: &'static str,
    desc: &'static str,
    /// Where the window finds its picture.
    logo: String,
    unavailable: Option<&'static str>,
    installed: bool,
    version: Option<String>,
    can_open: bool,
    /// Changing it needs an administrator, and Windows asks for that.
    for_everyone: bool,
    update: bool,
    pinned: bool,
    /// GitHub was asked since the launcher was opened, so the list isn't old.
    fresh: bool,
    failed: Option<String>,
    versions: Vec<Version>,
}

#[derive(Serialize)]
struct List {
    /// Seconds since 1970, or 0 if GitHub was never asked.
    checked: u64,
    launcher: Me,
    apps: Vec<Row>,
    games: Vec<Game>,
}

/// The launcher itself.
#[derive(Serialize)]
struct Me {
    newest: Option<String>,
    size: u64,
    update: bool,
    fresh: bool,
    failed: Option<String>,
}

fn me(found: &Found) -> Me {
    let newest = found.apps.get(&LAUNCHER.id).and_then(|l| l.first());
    Me {
        newest: newest.map(|v| v.version.clone()),
        size: newest.map_or(0, |v| v.size),
        update: newest.is_some_and(|v| releases::compare(&v.version, VERSION).is_gt()),
        fresh: found.fresh.contains(&LAUNCHER.id),
        failed: found.failed.get(&LAUNCHER.id).cloned(),
    }
}

#[derive(Serialize)]
struct Game {
    id: &'static str,
    name: &'static str,
    desc: &'static str,
    logo: String,
}

fn list(found: &Found, pins: &BTreeSet<String>, folder: &Path) -> List {
    let (computer, now) = (Computer::this(), catalog::now());
    let apps = now
        .apps
        .iter()
        .zip(installed::find(&now.apps))
        .map(|(app, have)| {
            let versions = if app.file(computer).is_some() { found.apps.get(&app.id).cloned().unwrap_or_default() } else { vec![] };
            let version = have.as_ref().and_then(|i| i.version.clone());
            let pinned = have.is_some() && pins.contains(&app.id);
            let update = !pinned && matches!((&version, versions.first()), (Some(v), Some(new)) if releases::compare(&new.version, v).is_gt());
            Row {
                id: &app.id,
                name: &app.name,
                desc: &app.desc,
                logo: online::logo(folder, &app.id, app.logo.as_deref()),
                unavailable: app.unavailable(computer),
                installed: have.is_some(),
                for_everyone: have.as_ref().is_some_and(|i| i.for_everyone),
                can_open: have.is_some_and(|i| i.path.is_some()),
                version,
                update,
                pinned,
                fresh: app.file(computer).is_none() || found.fresh.contains(&app.id),
                failed: found.failed.get(&app.id).cloned(),
                versions,
            }
        })
        .collect();
    let games = now.games.iter().map(|g| Game { id: &g.id, name: &g.name, desc: &g.desc, logo: online::logo(folder, &g.id, g.logo.as_deref()) }).collect();
    List { checked: found.when, launcher: me(found), apps, games }
}

/// Where copies of what's online are kept.
fn folder(app: &AppHandle) -> PathBuf {
    app.path().app_cache_dir().unwrap_or_default()
}

fn kept(app: &AppHandle) -> PathBuf {
    folder(app).join("releases.json")
}

/// What is known already, without asking GitHub.
#[tauri::command(async)]
fn show(app: AppHandle, known: State<Known>, pins: State<Pinned>) -> List {
    list(&known.0.lock().unwrap(), &pins.0.lock().unwrap(), &folder(&app))
}

/// Asks GitHub for the newest versions, of every app or only one. For every app,
/// it gets the newest list of apps first.
#[tauri::command(async)]
fn check(app: AppHandle, id: Option<&str>, full: bool, known: State<Known>, pins: State<Pinned>) -> List {
    if id.is_none() {
        online::refresh(&folder(&app));
    }
    let before = known.0.lock().unwrap().clone();
    let answers = releases::check(Computer::this(), &before, id, full);
    let mut found = known.0.lock().unwrap();
    found.take(answers, id.is_none());
    releases::save(&kept(&app), &found);
    list(&found, &pins.0.lock().unwrap(), &folder(&app))
}

fn pins_file(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_data_dir().ok()?.join("pinned.json"))
}

fn pin(app: &AppHandle, pins: &Pinned, id: &str, stay: bool) {
    let mut pins = pins.0.lock().unwrap();
    let changed = if stay { pins.insert(id.into()) } else { pins.remove(id) };
    if let Some(file) = pins_file(app).filter(|_| changed) {
        let _ = file.parent().map(std::fs::create_dir_all);
        let _ = serde_json::to_vec(&*pins).map(|b| std::fs::write(file, b));
    }
}

/// Lets an app that stayed on an older version get updates again.
#[tauri::command(async)]
fn unpin(app: AppHandle, id: &str, pins: State<Pinned>) {
    pin(&app, &pins, id, false);
}

/// Installs one version. Any but the newest is then kept until unpinned. `close` says
/// that the person agreed to close the app first.
#[tauri::command(async)]
fn install_app(app: AppHandle, id: &str, version: &str, close: bool, progress: Channel<Step>, window: tauri::WebviewWindow, known: State<Known>, pins: State<Pinned>, one: State<Installing>) -> Result<Outcome, String> {
    let _one = one.0.try_lock().map_err(|_| "Another install is still running.")?;
    let apps = &catalog::now().apps;
    let at = apps.iter().position(|a| a.id == id).ok_or("That app isn't in the list.")?;
    let (wanted, newest) = {
        let found = known.0.lock().unwrap();
        let versions = found.apps.get(id).ok_or("That version isn't in the list any more.")?;
        let wanted = versions.iter().find(|v| v.version == version).cloned().ok_or("That version isn't in the list any more.")?;
        let newest = versions.first() == Some(&wanted);
        (wanted, newest)
    };
    let have = installed::find(apps).swap_remove(at);
    let folder = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("download");
    let result = install::install(&apps[at], &wanted, have.as_ref(), close, &folder, handle(&window), |step| {
        PLACING.store(!matches!(step, Step::Downloading(_)), SeqCst);
        let _ = progress.send(step);
    });
    PLACING.store(false, SeqCst);
    let outcome = result?;
    if outcome == Outcome::Installed {
        pin(&app, &pins, id, !newest);
    }
    Ok(outcome)
}

#[cfg(windows)]
fn handle(window: &tauri::WebviewWindow) -> isize {
    window.hwnd().map_or(0, |h| h.0 as isize)
}

#[cfg(not(windows))]
fn handle(_: &tauri::WebviewWindow) -> isize {
    0
}

/// Where the launcher gets an update of itself ready.
fn own(app: &AppHandle) -> PathBuf {
    folder(app).join("update")
}

/// Puts the newest version of the launcher itself in place. It then closes, and the
/// new version opens.
#[tauri::command(async)]
fn update_launcher(app: AppHandle, version: &str, progress: Channel<Step>, known: State<Known>, one: State<Installing>) -> Result<(), String> {
    let _one = one.0.try_lock().map_err(|_| "Another install is still running.")?;
    let newest = known.0.lock().unwrap().apps.get(&LAUNCHER.id).and_then(|l| l.first()).filter(|v| v.version == version).cloned();
    let newest = newest.ok_or("That version isn't in the list any more.")?;
    let result = itself::update(&newest, VERSION, &own(&app), |step| {
        PLACING.store(!matches!(step, Step::Downloading(_)), SeqCst);
        let _ = progress.send(step);
    });
    PLACING.store(false, SeqCst);
    result?;
    app.exit(0);
    Ok(())
}

#[tauri::command(async)]
fn open_app(app: AppHandle, id: &str) -> Result<(), String> {
    let apps = &catalog::now().apps;
    let at = apps.iter().position(|a| a.id == id).ok_or("That app isn't in the list.")?;
    let path = installed::find(apps).swap_remove(at).and_then(|i| i.path).ok_or("It isn't on this computer any more.")?;
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

/// Opens one of a few known pages in the browser. The window can't name an address itself.
#[tauri::command(async)]
fn open_page(app: AppHandle, page: &str, id: Option<&str>, version: Option<&str>, known: State<Known>) -> Result<(), String> {
    let mine = format!("https://github.com/{OWNER}/{REPO}");
    let url = match (page, id) {
        ("github", _) => mine,
        ("issue", _) => mine + "/issues/new",
        ("releases", _) => mine + "/releases",
        ("game", Some(id)) => {
            let game = catalog::now().games.iter().find(|g| g.id == id).ok_or("That game isn't in the list.")?;
            format!("https://{OWNER}.github.io/{}/", game.repo)
        }
        ("version", Some(id)) => {
            let repo = &catalog::find(id).ok_or("That app isn't in the list.")?.repo;
            let start = format!("https://github.com/{OWNER}/{repo}/releases");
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
    ended: Option<itself::Ended>,
}

#[tauri::command(async)]
fn about(app: AppHandle, ended: State<Ended>) -> About {
    let os = os_info::get();
    About {
        name: app.config().product_name.clone().unwrap_or_default(),
        version: VERSION.into(),
        system: format!("{} {} ({})", os.os_type(), os.version(), std::env::consts::ARCH),
        tauri: tauri::VERSION,
        webview: tauri::webview_version().unwrap_or_else(|_| "unknown".into()),
        license: include_str!("../../LICENSE"),
        ended: ended.0.clone(),
    }
}

fn main() {
    if itself::only_a_job(VERSION) {
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            online::start(&folder(app.handle()));
            app.manage(Known(Mutex::new(releases::load(&kept(app.handle())))));
            let pins = pins_file(app.handle()).and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok());
            app.manage(Pinned(Mutex::new(pins.unwrap_or_default())));
            app.manage(Installing(Mutex::new(())));
            app.manage(Ended(itself::after(&own(app.handle()), VERSION)));
            #[cfg(debug_assertions)]
            tried(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![show, check, update_launcher, open_app, open_page, about, install_app, unpin])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if PLACING.load(SeqCst) {
                    api.prevent_close();
                    let _ = window.emit("wait", ());
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("the launcher couldn't start")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if PLACING.load(SeqCst) {
                    api.prevent_exit();
                    let _ = app.emit("wait", ());
                }
            }
        });
}

/// For trying it without a hand on the mouse: runs the file in LAUNCHER_DO in the window
/// again and again, and writes what it says to LAUNCHER_SAYS. Not in release builds.
#[cfg(debug_assertions)]
fn tried(app: &AppHandle) {
    let (Some(script), Some(says)) = (std::env::var_os("LAUNCHER_DO"), std::env::var_os("LAUNCHER_SAYS")) else { return };
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(700));
        let (Some(window), Ok(script)) = (app.get_webview_window("main"), std::fs::read_to_string(&script)) else { continue };
        let says = says.clone();
        let _ = window.eval_with_callback(script, move |said| {
            let _ = std::fs::write(&says, said);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks GitHub for real: cargo test live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live() {
        for (computer, count) in [(Computer::MacArm, 10), (Computer::MacIntel, 7), (Computer::Windows, 10)] {
            let mut found = Found::default();
            found.take(releases::check(computer, &found, None, false), true);
            assert!(found.failed.is_empty(), "{:?}", found.failed);
            // Again, now that it knows the newest: this uses none of GitHub's hourly requests.
            let again = releases::check(computer, &found, None, false);
            assert!(again.iter().all(|(id, a)| a.as_ref() == Ok(&found.apps[id])));
            assert!(!found.apps.remove(&LAUNCHER.id).unwrap().is_empty());
            assert_eq!(found.apps.values().filter(|v| !v.is_empty()).count(), count);
            if let Ok(folder) = std::env::var("LIVE_LISTS") {
                std::env::set_var("LAUNCHER_AS", ["mac-arm", "mac-intel", "windows"][computer as usize]);
                std::fs::write(format!("{folder}/list-{}.json", computer as usize), serde_json::to_vec(&list(&found, &BTreeSet::new(), Path::new(""))).unwrap()).unwrap();
            }
            assert!(found.apps.values().flatten().all(|v| v.digest.as_ref().is_some_and(|d| d.starts_with("sha256:"))));
        }
    }
}
