//! NexaShelf putting a new version of itself in place. A program can't replace
//! itself while it runs, so a second one finishes the job once this has closed:
//! on Windows a copy of this version, which also is the way back if the setup
//! fails, and on a Mac the new version, which is in place by then.

use crate::{
    catalog::LAUNCHER,
    install::{self, Step},
    installed::Installed,
    releases::Version,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const VERSION: &str = "--says-version";
const FINISH: &str = "--finish-update";

/// Written beside the download, for the second program and for the next start.
#[derive(Serialize, Deserialize, Clone)]
struct Plan {
    /// The version that is in place already.
    from: String,
    to: Version,
    /// The .app on a Mac, the .exe on Windows.
    place: PathBuf,
    /// The NexaShelf that has to close first.
    pid: u32,
    error: Option<String>,
}

/// How the last update went, for the first window after it.
#[derive(Serialize, Clone)]
pub struct Ended {
    version: String,
    error: Option<String>,
}

fn plan_in(folder: &Path) -> PathBuf {
    folder.join("plan.json")
}

fn write(folder: &Path, plan: &Plan) -> Result<(), String> {
    let text = serde_json::to_vec(plan).map_err(|e| e.to_string())?;
    fs::write(plan_in(folder), text).map_err(|e| format!("The update couldn't be prepared: {e}"))
}

fn read(folder: &Path) -> Option<Plan> {
    serde_json::from_slice(&fs::read(plan_in(folder)).ok()?).ok()
}

/// Started for something else than its window? Then this does that, and says true.
pub fn only_a_job(version: &str) -> bool {
    let mut words = std::env::args_os().skip(1);
    match words.next().as_deref().and_then(|w| w.to_str()) {
        Some(VERSION) => println!("{version}"),
        Some(FINISH) => {
            if let Some(folder) = words.next() {
                finish(Path::new(&folder));
            }
        }
        _ => return false,
    }
    true
}

/// Where this NexaShelf is, if it's in a place where it can be replaced.
fn place() -> Result<PathBuf, String> {
    let me = std::env::current_exe().and_then(fs::canonicalize).map_err(|e| e.to_string())?;
    if cfg!(windows) {
        let have = crate::installed::find(std::slice::from_ref(&*LAUNCHER)).remove(0).and_then(|i| i.path);
        return have.filter(|p| p.canonicalize().is_ok_and(|p| p == me)).ok_or_else(|| "This copy of NexaShelf wasn't put here by its setup, so it can't update itself. Get the new version from GitHub.".into());
    }
    let app = me.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).ok_or("This copy of NexaShelf isn't an app, so it can't update itself.")?;
    // macOS runs a downloaded app from a hidden place until someone moves it.
    let moved = !app.components().any(|c| c.as_os_str() == "AppTranslocation");
    if !moved || !app.parent().is_some_and(install::can_write) {
        return Err("NexaShelf can't be replaced where it is now. Quit it, move it to Applications, then open it from there.".into());
    }
    Ok(app.into())
}

/// Downloads the new version, checks it, and gets it ready. If this goes well,
/// NexaShelf has to close now. If not, nothing has changed.
pub fn update(to: &Version, from: &str, folder: &Path, progress: impl Fn(Step)) -> Result<(), String> {
    let place = place()?;
    let work = install::Work::new(folder)?;
    let file = install::fetch(&LAUNCHER, to, folder, &progress)?;
    let plan = Plan { from: from.into(), to: to.clone(), place, pid: std::process::id(), error: None };
    let second = if cfg!(windows) {
        let copy = folder.join("nexashelf-update.exe");
        fs::copy(std::env::current_exe().map_err(|e| e.to_string())?, &copy).map_err(|e| format!("The update couldn't be prepared: {e}"))?;
        copy
    } else {
        let have = Installed { version: Some(from.into()), path: Some(plan.place.clone()), for_everyone: false };
        install::put_in_place(&LAUNCHER, to, Some(&have), &file, folder, 0, &progress)?;
        program(&plan.place)?
    };
    let started = write(folder, &plan).and_then(|()| {
        let mut second = Command::new(second);
        second.arg(FINISH).arg(folder).current_dir(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut second, windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        second.spawn().map_err(|e| format!("The update couldn't be started: {e}"))
    });
    match started {
        Ok(_) => {
            std::mem::forget(work); // the second program needs the folder
            Ok(())
        }
        // On a Mac the new version is there by now.
        Err(_) if !cfg!(windows) => Err(format!("NexaShelf {} is in place. Quit NexaShelf and open it again to use it.", to.version)),
        Err(why) => Err(why),
    }
}

/// The program inside an app on a Mac. On Windows they are the same.
fn program(place: &Path) -> Result<PathBuf, String> {
    if cfg!(windows) {
        return Ok(place.into());
    }
    let inside = fs::read_dir(place.join("Contents/MacOS")).map_err(|e| e.to_string())?;
    inside.flatten().map(|e| e.path()).find(|p| p.is_file()).ok_or_else(|| "The new version has no program in it.".into())
}

/// Whether the new version starts on this computer. It's asked for its version only,
/// so it shows no window.
pub fn starts(place: &Path, version: &str) -> Result<(), String> {
    let wrong = || format!("NexaShelf {version} doesn't start on this computer.");
    let mut new = Command::new(program(place)?).arg(VERSION).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| wrong())?;
    let until = Instant::now() + Duration::from_secs(60);
    while new.try_wait().map_err(|_| wrong())?.is_none() {
        if Instant::now() > until {
            let _ = new.kill();
            let _ = new.wait();
            return Err(wrong());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let out = new.wait_with_output().map_err(|_| wrong())?;
    if out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == version {
        Ok(())
    } else {
        Err(wrong())
    }
}

/// What the second program does.
fn finish(folder: &Path) {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let Some(mut plan) = read(folder) else { return };
    wait_until_closed(plan.pid);
    #[cfg(windows)]
    if let Err(why) = run_setup(&plan, folder) {
        plan.error = Some(why + &put_back(&plan.place).err().unwrap_or_default());
        let _ = write(folder, &plan);
    }
    let mut open = if cfg!(windows) { Command::new(&plan.place) } else { Command::new("/usr/bin/open") };
    if !cfg!(windows) {
        open.arg(&plan.place);
    }
    // Not from the folder of the update, which couldn't be removed then.
    if let Some(folder) = plan.place.parent() {
        open.current_dir(folder);
    }
    let _ = open.spawn().map(|mut o| if cfg!(windows) { Ok(None) } else { o.wait().map(Some) });
}

fn wait_until_closed(pid: u32) {
    use sysinfo::{Pid, ProcessesToUpdate, System};
    let (pid, until) = (Pid::from_u32(pid), Instant::now() + Duration::from_secs(20));
    let mut system = System::new();
    while Instant::now() < until {
        system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
        if system.process(pid).is_none() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(windows)]
fn run_setup(plan: &Plan, folder: &Path) -> Result<(), String> {
    let have = Installed { version: Some(plan.from.clone()), path: Some(plan.place.clone()), for_everyone: false };
    install::put_in_place(&LAUNCHER, &plan.to, Some(&have), &folder.join(&plan.to.file), folder, 0, |_| ())?;
    starts(&plan.place, &plan.to.version)
}

/// Puts this version back, if the setup changed or removed it.
#[cfg_attr(not(windows), allow(dead_code))]
fn put_back(place: &Path) -> Result<(), String> {
    let me = std::env::current_exe().and_then(fs::read).map_err(|e| e.to_string())?;
    let (beside, mut last) = (place.with_extension("back"), String::new());
    // Windows' virus scanner can hold on to a file for a moment.
    for _ in 0..20 {
        if fs::read(place).is_ok_and(|now| now == me) {
            return Ok(());
        }
        let copied = place.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&beside, &me)).and_then(|()| fs::rename(&beside, place));
        last = copied.err().map(|e| e.to_string()).unwrap_or_default();
        std::thread::sleep(Duration::from_millis(500));
    }
    let _ = fs::remove_file(&beside);
    Err(format!(" The version before it couldn't be put back: {last}"))
}

/// For every start: how the update before it went, if there was one. Also clears
/// away what that left.
pub fn after(folder: &Path, version: &str) -> Option<Ended> {
    let plan = read(folder);
    let _ = fs::remove_file(plan_in(folder));
    if folder.exists() {
        let folder = folder.to_path_buf();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(10));
            // It can't be removed while it runs, and then it still needs the rest.
            let copy = folder.join("nexashelf-update.exe");
            if !plan_in(&folder).exists() && (!copy.exists() || fs::remove_file(copy).is_ok()) {
                let _ = fs::remove_dir_all(folder);
            }
        });
    }
    let plan = plan?;
    let error = (plan.to.version != version).then(|| plan.error.unwrap_or_else(|| "The update stopped before it was finished.".into()));
    Some(Ended { version: plan.to.version, error })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(to: &str, error: Option<&str>) -> Plan {
        let to = Version { version: to.into(), date: String::new(), size: 1, file: "f".into(), digest: None, page: String::new(), url: String::new() };
        Plan { from: "1.0.0".into(), to, place: "p".into(), pid: 1, error: error.map(Into::into) }
    }

    #[test]
    fn the_next_start_tells_how_it_went() {
        let folder = std::env::temp_dir().join(format!("nexashelf-after-{}", std::process::id()));
        assert!(after(&folder, "1.0.0").is_none());
        fs::create_dir_all(&folder).unwrap();
        for (now, error, expected) in [
            ("1.1.0", None, None),
            ("1.0.0", Some("The setup failed."), Some("The setup failed.")),
            ("1.0.0", None, Some("The update stopped before it was finished.")),
        ] {
            write(&folder, &plan("1.1.0", error)).unwrap();
            let ended = after(&folder, now).unwrap();
            assert_eq!((ended.version.as_str(), ended.error.as_deref()), ("1.1.0", expected));
            assert!(after(&folder, now).is_none(), "it's only told once");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn puts_this_version_back() {
        let folder = std::env::temp_dir().join(format!("nexashelf-back-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (place, me) = (folder.join("app.exe"), fs::read(std::env::current_exe().unwrap()).unwrap());
        for broken in [Some("half"), None] {
            let _ = fs::remove_file(&place);
            broken.map(|b| fs::write(&place, b).unwrap());
            put_back(&place).unwrap();
            assert!(fs::read(&place).unwrap() == me);
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "nothing is left behind");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_version_that_does_not_start_is_noticed() {
        use std::os::unix::fs::PermissionsExt;
        let app = std::env::temp_dir().join(format!("nexashelf-starts-{}/A.app", std::process::id()));
        let inside = app.join("Contents/MacOS");
        fs::create_dir_all(&inside).unwrap();
        let say = |script: &str| {
            fs::write(inside.join("a"), format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(inside.join("a"), fs::Permissions::from_mode(0o755)).unwrap();
            starts(&app, "1.1.0")
        };
        assert_eq!(say(r#"[ "$1" = --says-version ] && echo 1.1.0"#), Ok(()));
        assert!(say("echo 1.0.0").is_err());
        assert!(say("echo 1.1.0; exit 3").is_err());
        fs::remove_dir_all(app.parent().unwrap()).unwrap();
    }
}
