//! Downloads an app from its GitHub release, checks it, and puts it in place.
//! No scripts: on a Mac the app is copied into Applications, on Windows its own
//! setup runs quietly for this user. Only an app that is already installed for
//! everyone on a PC needs an administrator, and Windows itself asks for that.

use crate::{
    catalog::{App, OWNER},
    installed::Installed,
    releases::{self, Version},
    running::{self, InUse},
};
use serde::Serialize;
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
pub struct Work(PathBuf);

impl Work {
    pub fn new(folder: &Path) -> Result<Self, String> {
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

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// The bytes so far.
    Downloading(u64),
    /// It was asked to quit, and may be asking about unsaved work.
    Closing,
    /// Windows is asking whether the setup may change the PC.
    #[cfg_attr(not(windows), allow(dead_code))]
    Asking,
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    Placing,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Installed,
    /// It's running, and closing it wasn't agreed to. Nothing was changed.
    InUse(InUse),
    /// They said no when Windows asked. Nothing was changed.
    #[cfg_attr(not(windows), allow(dead_code))]
    Declined,
}

/// With `close`, a running app is closed first. `window` is the launcher's, so that
/// Windows shows its question in front of it.
pub fn install(app: &App, version: &Version, have: Option<&Installed>, close: bool, folder: &Path, window: isize, progress: impl Fn(Step)) -> Result<Outcome, String> {
    from_its_own_page(app, version)?;
    if have.is_some_and(|h| h.for_everyone) && !app.win.as_ref().is_some_and(|w| w.everyone) {
        return Err(format!("{0} was installed for everyone on this PC in a way the launcher can't update. Uninstall it in Windows Settings, then install it here. Make a backup of your work first.", app.name));
    }
    let path = have.and_then(|h| h.path.as_deref());
    let in_use = || path.and_then(running::in_use);
    if let Some(by) = in_use().filter(|_| !close) {
        return Ok(Outcome::InUse(by));
    }
    let work = Work::new(folder)?;
    let file = fetch(app, version, &work.0, &progress)?;
    // Only now, so that it's closed for as short as possible. It may also have been opened since.
    if let Some(by) = in_use() {
        if !close {
            return Ok(Outcome::InUse(by));
        }
        progress(Step::Closing);
        running::close(path.unwrap_or(Path::new("")), &app.name)?;
    }
    put_in_place(app, version, have, &file, &work.0, window, progress)
}

fn from_its_own_page(app: &App, version: &Version) -> Result<(), String> {
    let start = format!("https://github.com/{}/{}/releases/download/", OWNER, app.repo).to_lowercase();
    if version.url.to_lowercase().starts_with(&start) {
        Ok(())
    } else {
        Err("This download isn't from the app's own GitHub page, so it wasn't used. Check for updates and try again.".into())
    }
}

/// Downloads a version into a folder, and checks it.
pub fn fetch(app: &App, version: &Version, folder: &Path, progress: impl Fn(Step)) -> Result<PathBuf, String> {
    from_its_own_page(app, version)?;
    let file = folder.join(Path::new(&version.file).file_name().ok_or("The download has no name.")?);
    download(version, &file, |done| progress(Step::Downloading(done)))?;
    Ok(file)
}

/// Saves the file, and keeps it only if it is exactly what GitHub has.
fn download(version: &Version, to: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    let expected = checksum(version)?;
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
    matches(hash, expected)?;
    out.sync_all().map_err(|e| format!("The download couldn't be saved: {e}"))
}

fn checksum(version: &Version) -> Result<&str, String> {
    version.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).ok_or_else(|| "GitHub has no checksum for this file, so it can't be checked. Get it from GitHub instead.".into())
}

fn matches(hash: Sha256, expected: &str) -> Result<(), String> {
    let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if found.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err("The file doesn't match the one on GitHub, so it wasn't installed.".into())
    }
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
pub fn put_in_place(app: &App, version: &Version, have: Option<&Installed>, file: &Path, work: &Path, _: isize, progress: impl Fn(Step)) -> Result<Outcome, String> {
    progress(Step::Placing);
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
    // The checksum already shows it's the file from GitHub. The app's own seal isn't
    // checked too, because NexaJot is published without one, and works.
    if app.id == crate::catalog::LAUNCHER.id {
        // Nothing is left to repair it with if the new one doesn't start.
        crate::itself::starts(&new, &version.version)?;
    }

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
    swap(&place, |to| run(Command::new("/usr/bin/ditto").arg(&new).arg(to))).map(|()| Outcome::Installed)
}

#[cfg_attr(windows, allow(dead_code))]
pub fn can_write(folder: &Path) -> bool {
    let test = folder.join(format!(".nexashelf-{}", std::process::id()));
    let ok = fs::create_dir(&test).is_ok();
    let _ = fs::remove_dir(&test);
    ok
}

/// Has two files or folders trade places in one step, which nothing can cut in half.
#[cfg(target_os = "macos")]
fn trade(a: &Path, b: &Path) -> bool {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let (Ok(a), Ok(b)) = (CString::new(a.as_os_str().as_bytes()), CString::new(b.as_os_str().as_bytes())) else { return false };
    // SAFETY: both strings end in a zero and outlive the call.
    unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) == 0 }
}

#[cfg(not(target_os = "macos"))]
fn trade(_: &Path, _: &Path) -> bool {
    false
}

/// Copies the new app beside the old one, then trades places: in one step, or in two
/// quick renames on a disk that can't do that. The old app is only removed once the new one is there.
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
        if had && trade(&new, place) {
            return Ok(());
        }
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
pub fn put_in_place(app: &App, version: &Version, have: Option<&Installed>, file: &Path, work: &Path, window: isize, progress: impl Fn(Step)) -> Result<Outcome, String> {
    use std::os::windows::fs::OpenOptionsExt;
    // Nothing can change the file between this check and the end of the setup,
    // which matters most when the setup gets an administrator's rights.
    const OTHERS_MAY_ONLY_READ: u32 = 1;
    let mut held = fs::OpenOptions::new().read(true).share_mode(OTHERS_MAY_ONLY_READ).open(file).map_err(|e| format!("The download couldn't be opened: {e}"))?;
    let mut hash = Sha256::new();
    std::io::copy(&mut held, &mut hash).map_err(|e| format!("The download couldn't be read: {e}"))?;
    matches(hash, checksum(version)?)?;

    let everyone = have.is_some_and(|h| h.for_everyone);
    let code = if everyone {
        progress(Step::Asking);
        match run_setup_as_administrator(app, file, window, || progress(Step::Placing))? {
            Some(code) => code,
            None => return Ok(Outcome::Declined),
        }
    } else {
        progress(Step::Placing);
        // Now and then a setup made with electron-builder crashes as it starts, before
        // it has changed anything. Then the exit code is negative, and trying again works.
        // As administrator that would bring up Windows' question again, so it isn't done there.
        let mut code = run_setup(app, file, work)?;
        for _ in 0..4 {
            if code >= 0 {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
            code = run_setup(app, file, work)?;
        }
        code
    };
    drop(held);
    let now = crate::installed::find(std::slice::from_ref(app)).remove(0);
    let there = now.is_some_and(|i| i.for_everyone == everyone && i.version.is_some_and(|v| releases::compare(&v, &version.version).is_eq()));
    match (code, there) {
        (0, true) => Ok(Outcome::Installed),
        (0, false) => Err(format!("{}'s setup finished, but version {} isn't there. Try again, or get it from GitHub.", app.name, version.version)),
        _ => Err(format!("{}'s setup stopped before it was finished (code {code}). Close {} if it's open, then try again.", app.name, app.name)),
    }
}

#[cfg(windows)]
fn still_running(app: &App) -> String {
    format!("{}'s setup is still running after 15 minutes. Look for a window from it, or restart your PC.", app.name)
}

/// Runs a setup without windows, and gives its exit code.
#[cfg(windows)]
fn run_setup(app: &App, file: &Path, work: &Path) -> Result<i32, String> {
    const NEEDS_ADMIN: i32 = 740;
    // Every setup in the catalog is NSIS, where /S means no windows. /currentuser keeps
    // the ones that could also install for everyone from asking. The others ignore it.
    // With /UPDATE the launcher's setup doesn't make shortcuts again that were removed.
    let update = (app.id == crate::catalog::LAUNCHER.id).then_some("/UPDATE");
    let mut setup = Command::new(file).args(["/S", "/currentuser"]).args(update).current_dir(work).spawn().map_err(|e| match e.raw_os_error() {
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
            None if started.elapsed() > Duration::from_secs(900) => return Err(still_running(app)),
            None => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

/// Has Windows ask for an administrator's OK, then updates the copy that everyone
/// on the PC uses. Gives the setup's exit code, or None if they said no.
#[cfg(windows)]
fn run_setup_as_administrator(app: &App, file: &Path, window: isize, allowed: impl Fn()) -> Result<Option<i32>, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_CANCELLED, WAIT_OBJECT_0},
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
            Threading::{GetExitCodeProcess, WaitForSingleObject},
        },
        UI::{
            Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    };
    let wide = |text: &std::ffi::OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, options) = (wide("runas".as_ref()), wide(file.as_os_str()), wide("/S /allusers".as_ref()));

    // Its own thread, because ShellExecuteExW wants COM set up in its own way.
    let start = || -> Result<Option<isize>, std::io::Error> {
        // SAFETY: the strings end in a zero and outlive the call, and every other field is zero or valid.
        unsafe {
            let com = CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
            info.hwnd = window as _;
            info.lpVerb = verb.as_ptr();
            info.lpFile = file.as_ptr();
            info.lpParameters = options.as_ptr();
            info.nShow = SW_SHOWNORMAL;
            let started = ShellExecuteExW(&mut info);
            let error = std::io::Error::last_os_error();
            if com >= 0 {
                CoUninitialize();
            }
            match started {
                0 if error.raw_os_error() == Some(ERROR_CANCELLED as i32) => Ok(None),
                0 => Err(error),
                _ => Ok(Some(info.hProcess as isize)),
            }
        }
    };
    let setup = std::thread::scope(|scope| scope.spawn(start).join());
    let setup = setup.map_err(|_| "The setup couldn't be started.")?.map_err(|e| match e.raw_os_error() {
        Some(code) if code == ERROR_ACCESS_DISABLED_BY_POLICY as i32 => format!("{} is installed for everyone on this PC, and your account may not change it. Ask whoever manages this PC.", app.name),
        _ => format!("Windows didn't let {}'s setup run as administrator: {e}", app.name),
    })?;
    let Some(setup) = setup else { return Ok(None) };
    if setup == 0 {
        return Err(format!("{}'s setup couldn't be followed. Check for updates in a minute to see if it worked.", app.name));
    }
    allowed();
    // SAFETY: the handle is ours, and is closed once.
    let code = unsafe {
        let ended = WaitForSingleObject(setup as _, 900_000) == WAIT_OBJECT_0;
        let mut code = 0u32;
        let read = ended && GetExitCodeProcess(setup as _, &mut code) != 0;
        CloseHandle(setup as _);
        read.then_some(code as i32)
    };
    #[cfg(test)]
    println!("setup as administrator ended with {code:?}");
    code.map(Some).ok_or_else(|| still_running(app))
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn put_in_place(_: &App, _: &Version, _: Option<&Installed>, _: &Path, _: &Path, _: isize, _: impl Fn(Step)) -> Result<Outcome, String> {
    Err("Apps can only be installed on a Mac or a Windows PC.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("nexashelf-test-{name}-{}", std::process::id()));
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
    fn only_the_apps_own_downloads() {
        let app = crate::catalog::find("nexaslate").unwrap();
        for url in ["https://github.com/someone/nexaslate/releases/download/v1/x.dmg", "https://example.com/x", ""] {
            let v = Version { version: "1".into(), date: String::new(), size: 1, file: "x.dmg".into(), digest: Some("sha256:00".into()), page: String::new(), url: url.into() };
            assert!(install(app, &v, None, false, &temp("url"), 0, |_| ()).unwrap_err().contains("own GitHub page"));
        }
    }

    /// Downloads a small real release: cargo test real_download -- --ignored
    #[test]
    #[ignore]
    fn real_download() {
        let mut found = releases::Found::default();
        found.take(releases::check(crate::catalog::Computer::MacArm, &found, None, true), true);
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
        let mut found = releases::Found::default();
        found.take(releases::check(crate::catalog::Computer::this(), &found, None, true), true);
        let versions = &found.apps[&app.id];
        let (new, old) = (&versions[0], versions.get(1).unwrap_or(&versions[0]));
        let install_it = |v: &Version, close| install(app, v, find().as_ref(), close, &temp("install"), 0, |_| ());
        let install = |v: &Version| install_it(v, false);
        let rounds = std::env::var("INSTALL_ROUNDS").map_or(1, |r| r.parse().unwrap());
        // NexaPage's Mac app doesn't say which version it is.
        let is = |v: &Version| {
            let now = find().unwrap().version;
            now.as_deref() == Some(v.version.as_str()) || (now.is_none() && cfg!(target_os = "macos") && app.id == "nexapage")
        };
        for v in [old, new, old].repeat(rounds) {
            install(v).unwrap();
            let now = find().unwrap();
            println!("{} {:?} {:?}", app.name, now.version, now.path);
            assert!(is(v));
            assert!(now.path.is_some_and(|p| p.exists()));
        }

        let mut bad = new.clone();
        bad.digest = Some(format!("sha256:{}", "0".repeat(64)));
        assert!(install(&bad).unwrap_err().contains("doesn't match"));
        assert!(is(old));

        let path = find().unwrap().path.unwrap();
        let mut opened = if cfg!(windows) { Command::new(&path) } else { Command::new("/usr/bin/open") };
        if !cfg!(windows) {
            opened.arg(&path);
        }
        let mut opened = opened.spawn().unwrap();
        // Slow test machines need a while for the first open.
        let open = (0..30).any(|_| {
            std::thread::sleep(Duration::from_secs(2));
            running::in_use(&path).is_some()
        });
        assert!(open, "{} didn't open", app.name);
        // Some show a picture first, and their own window after it.
        std::thread::sleep(Duration::from_secs(20));
        assert!(running::in_use(&path).is_some(), "{} didn't stay open", app.name);
        assert_eq!(install(new), Ok(Outcome::InUse(InUse { open: true, by: None })));
        println!("{} opens, and isn't replaced while it's open", app.name);

        // Close and Update, with nothing unsaved in it.
        let started = Instant::now();
        let result = install_it(new, true);
        println!("{} close and update: {result:?} after {:?}", app.name, started.elapsed());
        if result.is_err() && cfg!(windows) {
            let list = "Get-Process | ? MainWindowTitle | select Id,Name,MainWindowTitle,Path | fl; Get-CimInstance Win32_Process | ? ExecutablePath -like '*Nexa*' | select ProcessId,ParentProcessId,CommandLine | fl";
            let _ = Command::new("powershell").args(["-Command", list]).status();
        }
        assert_eq!(result, Ok(Outcome::Installed));
        assert!(is(new));
        let _ = opened.kill();
    }

    /// Another program runs the app without a window, as Claude does with NexaJot. The stand-in
    /// for Claude is a copy of Node.js, in STAND_IN. It's asked to bring the app back or not:
    /// INSTALL_ID=nexajot STAND_IN=/tmp/Claude.app/Contents/MacOS/Claude cargo test hidden_copies -- --ignored --nocapture
    #[test]
    #[ignore]
    #[cfg(any(target_os = "macos", windows))]
    fn hidden_copies() {
        const START: &str = "const { spawn } = require('child_process'); const go = () => spawn(process.argv[1], ['--mcp'], { stdio: 'pipe' }).on('exit', () => process.argv[2] === 'again' && setTimeout(go, 300)); go(); if (process.argv[2] !== 'again') go(); setInterval(() => {}, 1000)";
        let app = crate::catalog::find(&std::env::var("INSTALL_ID").expect("INSTALL_ID")).unwrap();
        let find = || crate::installed::find(std::slice::from_ref(app)).remove(0);
        let mut found = releases::Found::default();
        found.take(releases::check(crate::catalog::Computer::this(), &found, None, true), true);
        let (new, old) = (&found.apps[&app.id][0], &found.apps[&app.id][1]);
        let install = |v: &Version, close| install(app, v, find().as_ref(), close, &temp("install"), 0, |_| ());
        assert_eq!(install(old, false), Ok(Outcome::Installed));
        let path = find().unwrap().path.unwrap();
        let program = if cfg!(windows) {
            path.clone()
        } else {
            let folder = path.join("Contents/MacOS");
            fs::read_dir(folder).unwrap().flatten().next().unwrap().path()
        };
        let stand_in = std::env::var("STAND_IN").expect("STAND_IN");
        for how in ["once", "again"] {
            assert_eq!(install(old, true), Ok(Outcome::Installed));
            let mut claude = Command::new(&stand_in).args(["-e", START]).arg(&program).arg(how).spawn().unwrap();
            std::thread::sleep(Duration::from_secs(8));
            let seen = install(new, false);
            println!("{how}: {seen:?}");
            let closed = install(new, true);
            println!("{how}: {closed:?}, now {:?}", find().unwrap().version);
            let alive = claude.try_wait().unwrap().is_none();
            let _ = claude.kill();
            std::thread::sleep(Duration::from_secs(1));
            assert_eq!(seen, Ok(Outcome::InUse(InUse { open: false, by: Some("Claude".into()) })));
            assert!(alive, "the program that started it was closed too");
            if how == "once" {
                assert_eq!(closed, Ok(Outcome::Installed));
                assert_eq!(find().unwrap().version.as_deref(), Some(new.version.as_str()));
            } else {
                assert!(closed.unwrap_err().contains("Claude keeps starting"));
                assert_eq!(find().unwrap().version.as_deref(), Some(old.version.as_str()));
            }
        }
    }

    /// The same for an app that was installed for everyone on a PC. Windows may ask for an OK:
    /// INSTALL_ID=nexacommander cargo test everyone_install -- --ignored --nocapture
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn everyone_install() {
        let app = crate::catalog::find(&std::env::var("INSTALL_ID").expect("INSTALL_ID")).unwrap();
        let find = || crate::installed::find(std::slice::from_ref(app)).remove(0);
        assert!(find().is_none(), "{} is already installed here, and this test would replace it", app.name);
        let mut found = releases::Found::default();
        found.take(releases::check(crate::catalog::Computer::Windows, &found, None, true), true);
        let versions = &found.apps[&app.id];
        let (new, old) = (&versions[0], versions.get(1).unwrap_or(&versions[0]));

        // As someone would by hand, choosing "Anyone who uses this computer".
        let file = temp("everyone").join(&old.file);
        download(old, &file, |_| ()).unwrap();
        assert_eq!(run_setup_as_administrator(app, &file, 0, || ()).unwrap(), Some(0));
        let first = find().unwrap();
        assert!(first.for_everyone);
        println!("by hand: {} {:?} {:?}", app.name, first.version, first.path);

        for v in [new, old, new] {
            let steps = std::cell::RefCell::new(vec![]);
            let result = install(app, v, find().as_ref(), false, &temp("install"), 0, |s| steps.borrow_mut().push(s)).unwrap();
            assert_eq!(result, Outcome::Installed);
            assert!(steps.borrow().ends_with(&[Step::Asking, Step::Placing]));
            let now = find().unwrap();
            println!("{} {:?} {:?} for everyone: {}", app.name, now.version, now.path, now.for_everyone);
            assert_eq!(now.version.as_deref(), Some(v.version.as_str()));
            assert!(now.for_everyone);
            assert_eq!(now.path, first.path, "it's the same copy, in the same place");
            assert!(now.path.unwrap().exists());
        }
        // find() looks at this user's own apps first, so there is no second copy.
    }

    /// Run by someone who isn't allowed to change the PC, with the app installed for everyone.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn everyone_refused() {
        let app = crate::catalog::find(&std::env::var("INSTALL_ID").expect("INSTALL_ID")).unwrap();
        let find = || crate::installed::find(std::slice::from_ref(app)).remove(0);
        let before = find().unwrap();
        assert!(before.for_everyone);
        let mut found = releases::Found::default();
        found.take(releases::check(crate::catalog::Computer::Windows, &found, None, true), true);
        let result = install(app, &found.apps[&app.id][1], Some(&before), false, &temp("refused"), 0, |_| ());
        println!("refused: {result:?}");
        assert_ne!(result, Ok(Outcome::Installed));
        let after = find().unwrap();
        assert_eq!((after.version, after.path, after.for_everyone), (before.version, before.path, true));
    }
}
