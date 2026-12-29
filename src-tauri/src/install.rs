//! Downloads an app from its GitHub release, checks it, and puts it in place.
//! No scripts and no administrator rights: on a Mac the app is copied into
//! Applications, on Windows its own setup runs quietly for this user.

use crate::{
    catalog::{App, CATALOG},
    installed::Installed,
    releases::{self, Version},
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const TRY_AGAIN: &str = "The download stopped before it was finished. Check your internet connection and try again.";

/// A folder for one install, removed when it is done.
struct Work(PathBuf);

impl Work {
    fn new(folder: &Path) -> Result<Self, String> {
        // One install runs at a time, so anything here is left from one that was cut off.
        let _ = fs::remove_dir_all(folder);
        fs::create_dir_all(folder).map_err(|e| format!("There's no place to download to: {e}"))?;
        Ok(Self(folder.to_path_buf()))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `progress` gets the bytes so far, or None once the files are being put in place.
pub fn install(app: &App, version: &Version, have: Option<&Installed>, folder: &Path, progress: impl Fn(Option<u64>)) -> Result<(), String> {
    let start = format!("https://github.com/{}/{}/releases/download/", CATALOG.owner, app.repo).to_lowercase();
    if !version.url.to_lowercase().starts_with(&start) {
        return Err("This download isn't from the app's own GitHub page, so it wasn't used. Check for updates and try again.".into());
    }
    if have.is_some_and(|h| h.for_everyone) {
        return Err(format!("{} is installed for everyone on this PC, so replacing it needs an administrator. Get it from GitHub instead.", app.name));
    }
    ready(app, have)?;
    let work = Work::new(folder)?;
    let file = work.0.join(Path::new(&version.file).file_name().ok_or("The download has no name.")?);
    download(version, &file, |done| progress(Some(done)))?;
    // It may have been opened during the download.
    ready(app, have)?;
    progress(None);
    put_in_place(app, version, have, &file, &work.0)
}

fn ready(app: &App, have: Option<&Installed>) -> Result<(), String> {
    match have.and_then(|h| h.path.as_deref()) {
        Some(path) if is_running(path) => Err(format!("{} is open. Save your work, close it, then try again.", app.name)),
        _ => Ok(()),
    }
}

fn is_running(path: &Path) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    // The .app itself, or the folder the .exe is in.
    let folder = if cfg!(windows) { path.parent().unwrap_or(path) } else { path };
    let folder = folder.to_string_lossy().to_lowercase();
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always));
    let running = system.processes().values().filter_map(|p| p.exe()).any(|exe| Path::new(&exe.to_string_lossy().to_lowercase()).starts_with(&folder));
    running
}

/// Saves the file, and keeps it only if it is exactly what GitHub has.
fn download(version: &Version, to: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    let expected = version.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).ok_or("GitHub has no checksum for this file, so it can't be checked. Get it from GitHub instead.")?;
    let mut from = releases::open(&version.url).map_err(|_| "GitHub couldn't be reached. Check your internet connection.")?;
    let mut out = fs::File::create(to).map_err(|e| format!("The download couldn't be saved: {e}"))?;
    let (mut hash, mut done, mut shown) = (Sha256::new(), 0u64, Instant::now());
    let mut part = vec![0; 1 << 16];
    loop {
        let n = from.read(&mut part).map_err(|_| TRY_AGAIN)?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > version.size {
            return Err("The file is larger than GitHub says it should be, so it wasn't installed.".into());
        }
        hash.update(&part[..n]);
        out.write_all(&part[..n]).map_err(|e| format!("The download couldn't be saved: {e}"))?;
        if shown.elapsed() > Duration::from_millis(150) {
            shown = Instant::now();
            progress(done);
        }
    }
    if done < version.size {
        return Err(TRY_AGAIN.into());
    }
    let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if !found.eq_ignore_ascii_case(expected) {
        return Err("The file doesn't match the one on GitHub, so it wasn't installed.".into());
    }
    out.sync_all().map_err(|e| format!("The download couldn't be saved: {e}"))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn run(command: &mut Command) -> Result<(), String> {
    let out = command.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(target_os = "macos")]
fn put_in_place(app: &App, _: &Version, have: Option<&Installed>, file: &Path, work: &Path) -> Result<(), String> {
    struct Disk(PathBuf);
    impl Drop for Disk {
        fn drop(&mut self) {
            let _ = run(Command::new("/usr/bin/hdiutil").args(["detach", "-force"]).arg(&self.0));
        }
    }
    let bundle = &app.mac.as_ref().ok_or("There's no Mac version.")?.bundle;
    let opened = work.join("opened");
    fs::create_dir(&opened).map_err(|e| e.to_string())?;
    let mut _disk = None;
    if file.extension().is_some_and(|e| e == "zip") {
        run(Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(file).arg(&opened))
    } else {
        run(Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&opened).arg(file))
            .map(|()| _disk = Some(Disk(opened.clone())))
    }
    .map_err(|e| format!("The download couldn't be opened: {e}"))?;

    let new = crate::installed::app_with(bundle, &opened).ok_or_else(|| format!("{} wasn't in the download.", app.name))?;
    run(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&new)).map_err(|_| "The app in the download is damaged, so it wasn't installed.")?;

    let place = match have.and_then(|h| h.path.clone()) {
        Some(path) => path,
        None => {
            let name = new.file_name().ok_or("The app has no name.")?;
            let mine = PathBuf::from(std::env::var_os("HOME").ok_or("Your home folder wasn't found.")?).join("Applications");
            let all = Path::new("/Applications");
            if can_write(all) {
                all.join(name)
            } else {
                fs::create_dir_all(&mine).map_err(|e| e.to_string())?;
                mine.join(name)
            }
        }
    };
    if have.is_none() && place.exists() {
        return Err(format!("There's already something called {} in Applications. Move it away, then try again.", place.file_name().unwrap_or_default().to_string_lossy()));
    }
    swap(&place, |to| run(Command::new("/usr/bin/ditto").arg(&new).arg(to)))
}

#[cfg(target_os = "macos")]
fn can_write(folder: &Path) -> bool {
    let test = folder.join(format!(".nexa-launcher-{}", std::process::id()));
    let ok = fs::create_dir(&test).is_ok();
    let _ = fs::remove_dir(&test);
    ok
}

/// Copies the new app beside the old one, then trades places in two quick
/// renames. The old app is only removed once the new one is there.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn swap(place: &Path, copy: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let folder = place.parent().ok_or("That place can't be used.")?;
    let name = place.file_name().ok_or("That place can't be used.")?.to_string_lossy();
    let (new, old) = (folder.join(format!(".new-{name}")), folder.join(format!(".old-{name}")));
    let blocked = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "macOS didn't allow the change. Turn on this launcher under System Settings > Privacy & Security > App Management, then try again.".to_string(),
        _ => format!("The app couldn't be put in Applications: {e}"),
    };
    // Left from an install that was cut off between the two renames.
    if !place.exists() && old.exists() {
        fs::rename(&old, place).map_err(blocked)?;
    }
    for left in [&new, &old] {
        if left.exists() {
            fs::remove_dir_all(left).map_err(blocked)?;
        }
    }
    let result = copy(&new).map_err(|e| format!("The app couldn't be copied: {e}")).and_then(|()| {
        let had = place.exists();
        if had {
            fs::rename(place, &old).map_err(blocked)?;
        }
        fs::rename(&new, place).map_err(|e| {
            if had {
                let _ = fs::rename(&old, place);
            }
            blocked(e)
        })
    });
    let _ = fs::remove_dir_all(&new);
    if result.is_ok() {
        let _ = fs::remove_dir_all(&old);
    }
    result
}

#[cfg(windows)]
fn put_in_place(app: &App, version: &Version, _: Option<&Installed>, file: &Path, work: &Path) -> Result<(), String> {
    // Now and then a setup made with electron-builder crashes as it starts, before
    // it has changed anything. Then the exit code is negative, and trying again works.
    let mut code = run_setup(app, file, work)?;
    for _ in 0..2 {
        if code >= 0 {
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
        code = run_setup(app, file, work)?;
    }
    let now = crate::installed::find(std::slice::from_ref(app)).remove(0);
    let there = now.is_some_and(|i| i.version.is_some_and(|v| releases::compare(&v, &version.version).is_eq()));
    match (code, there) {
        (0, true) => Ok(()),
        (0, false) => Err(format!("{}'s setup finished, but version {} isn't there. Try again, or get it from GitHub.", app.name, version.version)),
        _ => Err(format!("{}'s setup stopped before it was finished (code {code}). Close {} if it's open, then try again.", app.name, app.name)),
    }
}

/// Runs a setup without windows, and gives its exit code.
#[cfg(windows)]
fn run_setup(app: &App, file: &Path, work: &Path) -> Result<i32, String> {
    const NEEDS_ADMIN: i32 = 740;
    // Every setup in the catalog is NSIS, where /S means no windows.
    let mut setup = Command::new(file).arg("/S").current_dir(work).spawn().map_err(|e| match e.raw_os_error() {
        Some(NEEDS_ADMIN) => format!("{}'s setup needs an administrator. Get it from GitHub instead.", app.name),
        _ => format!("{}'s setup couldn't be started: {e}", app.name),
    })?;
    let started = Instant::now();
    loop {
        match setup.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                #[cfg(test)]
                println!("setup ended with {:?}", status.code());
                return Ok(status.code().unwrap_or(-1));
            }
            None if started.elapsed() > Duration::from_secs(900) => {
                return Err(format!("{}'s setup is still running after 15 minutes. Look for a window from it, or restart your PC.", app.name));
            }
            None => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn put_in_place(_: &App, _: &Version, _: Option<&Installed>, _: &Path, _: &Path) -> Result<(), String> {
    Err("Apps can only be installed on a Mac or a Windows PC.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("nexa-launcher-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }
    fn app_at(path: &Path, text: &str) -> Result<(), String> {
        fs::create_dir_all(path).and_then(|()| fs::write(path.join("v"), text)).map_err(|e| e.to_string())
    }
    fn text(path: &Path) -> String {
        fs::read_to_string(path.join("v")).unwrap_or_default()
    }

    #[test]
    fn swaps_in_the_new_app() {
        let folder = temp("swap");
        let place = folder.join("A.app");
        swap(&place, |to| app_at(to, "1")).unwrap();
        assert_eq!(text(&place), "1");
        swap(&place, |to| app_at(to, "2")).unwrap();
        assert_eq!(text(&place), "2");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "nothing is left behind");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_failed_copy_leaves_the_old_app() {
        let folder = temp("keep");
        let place = folder.join("A.app");
        app_at(&place, "1").unwrap();
        assert!(swap(&place, |to| app_at(to, "half").and(Err("disk full".into()))).is_err());
        assert_eq!(text(&place), "1");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_install_cut_off_between_renames_is_repaired() {
        let folder = temp("repair");
        let place = folder.join("A.app");
        app_at(&folder.join(".old-A.app"), "1").unwrap();
        assert!(swap(&place, |_| Err("no".into())).is_err());
        assert_eq!(text(&place), "1");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn sees_a_running_program() {
        let me = std::env::current_exe().unwrap();
        assert!(is_running(if cfg!(windows) { &me } else { me.parent().unwrap() }));
        assert!(!is_running(Path::new("/nowhere/App.app/x.exe")));
    }

    #[test]
    fn only_the_apps_own_downloads() {
        let app = crate::catalog::find("nexaslate").unwrap();
        for url in ["https://github.com/someone/nexaslate/releases/download/v1/x.dmg", "https://example.com/x", ""] {
            let v = Version { version: "1".into(), date: String::new(), size: 1, file: "x.dmg".into(), digest: Some("sha256:00".into()), page: String::new(), url: url.into() };
            assert!(install(app, &v, None, &temp("url"), |_| ()).unwrap_err().contains("own GitHub page"));
        }
    }

    /// Downloads a small real release: cargo test real_download -- --ignored
    #[test]
    #[ignore]
    fn real_download() {
        let found = releases::check(crate::catalog::Computer::MacArm, Default::default()).unwrap();
        let mut v = found.apps["nexadownloader"][0].clone();
        let folder = temp("download");
        let file = folder.join("f");
        download(&v, &file, |_| ()).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().len(), v.size);
        v.digest = Some(format!("sha256:{}", "0".repeat(64)));
        assert!(download(&v, &file, |_| ()).unwrap_err().contains("doesn't match"));
        v.size -= 1;
        assert!(download(&v, &file, |_| ()).unwrap_err().contains("larger"));
        v.size += 2;
        assert_eq!(download(&v, &file, |_| ()).unwrap_err(), TRY_AGAIN);
        v.digest = None;
        assert!(download(&v, &file, |_| ()).unwrap_err().contains("no checksum"));
        fs::remove_dir_all(folder).unwrap();
    }

    /// Installs a real app on this computer: the version before the newest, then
    /// the newest, then back again. It also opens the app and tries to replace it.
    /// INSTALL_ID=nexapage cargo test real_install -- --ignored --nocapture
    #[test]
    #[ignore]
    #[cfg(any(target_os = "macos", windows))]
    fn real_install() {
        let app = crate::catalog::find(&std::env::var("INSTALL_ID").expect("INSTALL_ID")).unwrap();
        let find = || crate::installed::find(std::slice::from_ref(app)).remove(0);
        assert!(find().is_none(), "{} is already installed here, and this test would replace it", app.name);
        let found = releases::check(crate::catalog::Computer::this(), Default::default()).unwrap();
        let versions = &found.apps[&app.id];
        let (new, old) = (&versions[0], versions.get(1).unwrap_or(&versions[0]));
        let install = |v: &Version| install(app, v, find().as_ref(), &temp("install"), |_| ());
        let rounds = std::env::var("INSTALL_ROUNDS").map_or(1, |r| r.parse().unwrap());
        for v in [old, new, old].repeat(rounds) {
            install(v).unwrap();
            let now = find().unwrap();
            println!("{} {:?} {:?}", app.name, now.version, now.path);
            assert_eq!(now.version.as_deref(), Some(v.version.as_str()));
            assert!(now.path.is_some_and(|p| p.exists()));
        }

        let mut bad = new.clone();
        bad.digest = Some(format!("sha256:{}", "0".repeat(64)));
        assert!(install(&bad).unwrap_err().contains("doesn't match"));
        assert_eq!(find().unwrap().version.as_deref(), Some(old.version.as_str()));

        let path = find().unwrap().path.unwrap();
        let mut opened = if cfg!(windows) { Command::new(&path) } else { Command::new("/usr/bin/open") };
        if !cfg!(windows) {
            opened.arg(&path);
        }
        let mut opened = opened.spawn().unwrap();
        // Slow test machines need a while for the first open.
        let open = (0..30).any(|_| {
            std::thread::sleep(Duration::from_secs(2));
            is_running(&path)
        });
        assert!(open, "{} didn't open", app.name);
        std::thread::sleep(Duration::from_secs(5));
        assert!(is_running(&path), "{} didn't stay open", app.name);
        assert!(install(new).unwrap_err().contains("is open"));
        println!("{} opens, and isn't replaced while it's open", app.name);
        let _ = opened.kill();
    }
}
