//! Whether an app is running, which program started it, and closing it.
//! An app with a window is only ever asked to quit, as its own menu would, so
//! that it can ask about unsaved work and stay. Only what has no window is ended:
//! copies that another program started, as Claude does with NexaJot, and on Windows
//! what stays near the clock after its windows have closed.

use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct InUse {
    /// The app itself is open, and may have unsaved work.
    pub open: bool,
    /// The program that runs a copy without a window.
    pub by: Option<String>,
}

struct Copy {
    pid: Pid,
    /// It has a window or an icon, or it can't be told.
    shown: bool,
    by: Option<String>,
}

pub fn in_use(path: &Path) -> Option<InUse> {
    let copies = copies(&look(), path);
    let by = copies.iter().filter(|c| !c.shown).find_map(|c| c.by.clone());
    let open = copies.iter().any(|c| c.shown || c.by.is_none());
    (!copies.is_empty()).then_some(InUse { open, by })
}

fn look() -> System {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always));
    system
}

/// The running copies of an app, without the processes that belong to another one of them.
fn copies(system: &System, path: &Path) -> Vec<Copy> {
    // The .app itself, or the folder the .exe is in.
    let folder = if cfg!(windows) { path.parent().unwrap_or(path) } else { path };
    let real = folder.canonicalize().ok();
    let folder = folder.to_string_lossy().to_lowercase();
    let last = Path::new(&folder).file_name().unwrap_or_default();
    let program = path.file_name().unwrap_or_default();
    let all = system.processes();
    let ours = |p: &Process| match p.exe() {
        Some(exe) => {
            let small = exe.to_string_lossy().to_lowercase();
            let small = Path::new(&small);
            // A program can be listed under a link to its place, or under the real one.
            small.starts_with(&folder)
                || small.components().any(|c| c.as_os_str() == last)
                    && real.as_ref().is_some_and(|real| exe.canonicalize().is_ok_and(|exe| exe.starts_with(real)))
        }
        // Windows doesn't say where another person's programs are, only their names.
        None => cfg!(windows) && p.name().eq_ignore_ascii_case(program),
    };
    // Linux lists threads too.
    let ours: HashSet<Pid> = all.values().filter(|p| p.thread_kind().is_none() && ours(p)).map(|p| p.pid()).collect();
    let windows = with_windows();
    ours.iter()
        .filter(|pid| !above(all, **pid).any(|p| ours.contains(&p.pid())))
        .map(|&pid| {
            let family = ours.iter().filter(|&&p| p == pid || above(all, p).any(|a| a.pid() == pid));
            Copy { pid, shown: all[&pid].exe().is_none() || family.into_iter().any(|p| is_shown(*p, &windows)), by: starter(all, pid) }
        })
        .collect()
}

/// The processes that started this one, from the nearest up.
fn above(all: &HashMap<Pid, Process>, pid: Pid) -> impl Iterator<Item = &Process> {
    let first = all.get(&pid);
    std::iter::successors(first, move |p| {
        // If that one has ended, another process may have its number by now.
        all.get(&p.parent()?).filter(|parent| parent.start_time() <= p.start_time() && parent.pid() != p.pid())
    })
    .skip(1)
    .take(50)
}

/// The name of the program that started a copy. None if that was the person, from
/// the Dock, the Start menu or this launcher.
fn starter(all: &HashMap<Pid, Process>, pid: Pid) -> Option<String> {
    const BETWEEN: [&str; 14] = ["sh", "bash", "zsh", "dash", "env", "node", "npx", "cmd", "conhost", "powershell", "pwsh", "python", "python3", "disclaimer"];
    const SYSTEM: [&str; 9] = ["launchd", "systemd", "init", "explorer", "svchost", "services", "sihost", "runtimebroker", "userinit"];
    for p in above(all, pid) {
        if p.pid().as_u32() == std::process::id() {
            return None;
        }
        let exe = p.exe().unwrap_or(Path::new(p.name()));
        // On a Mac a helper is often deep inside the app that people know.
        if let Some(app) = exe.components().find_map(|c| c.as_os_str().to_str()?.strip_suffix(".app").map(str::to_string)) {
            return Some(app);
        }
        let name = exe.file_name()?.to_string_lossy();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        let small = name.to_lowercase();
        if SYSTEM.contains(&small.as_str()) || p.pid().as_u32() <= 1 {
            return None;
        }
        if !BETWEEN.contains(&small.as_str()) {
            let mut letters = name.chars();
            return letters.next().map(|first| if name == small { first.to_uppercase().chain(letters).collect() } else { name.into() });
        }
    }
    None
}

/// Closes every copy of the app, or says why that didn't work. Then nothing was ended
/// that had a window.
pub fn close(path: &Path, name: &str) -> Result<(), String> {
    let gone = |wait: u64, pid: Option<Pid>| {
        let until = Instant::now() + Duration::from_secs(wait);
        loop {
            let left = copies(&look(), path);
            if !left.iter().any(|c| if let Some(pid) = pid { c.pid == pid } else { c.shown }) {
                return true;
            }
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    };
    // More than once, because it can be open twice.
    for _ in 0..3 {
        let left = copies(&look(), path);
        let Some(copy) = left.iter().find(|c| c.shown) else { break };
        ask_to_quit(copy.pid);
        if !gone(if cfg!(windows) { 5 } else { 20 }, Some(copy.pid)) && only_in_background(copy.pid) {
            if let Some(p) = look().process(copy.pid) {
                p.kill();
            }
        }
        if !gone(5, Some(copy.pid)) {
            return Err(still_open(copy.pid, name));
        }
        // An app's helpers can outlive it for a moment, and end by themselves.
        if gone(5, None) {
            break;
        }
    }
    let mut by = None;
    for _ in 0..3 {
        let system = look();
        let left = copies(&system, path);
        let Some(first) = left.first() else { return Ok(()) };
        if left.iter().any(|c| c.shown) {
            return Err(format!("{name} was opened again. Close it, then try again."));
        }
        by = first.by.clone();
        if by.is_none() && !left.iter().all(|c| only_in_background(c.pid)) {
            return Err(format!("{name} is running in the background. Quit it, or restart this computer, then try again."));
        }
        end(&system, &left, path);
        // Its starter may bring it back.
        std::thread::sleep(Duration::from_secs(2));
    }
    if copies(&look(), path).is_empty() {
        return Ok(());
    }
    let by = by.unwrap_or_default();
    Err(format!("{by} keeps starting {name} again. Quit {by}, then try again."))
}

/// Ends copies without a window: politely first, where the system can do that.
fn end(system: &System, left: &[Copy], path: &Path) {
    use sysinfo::Signal;
    let asked = left.iter().filter_map(|c| system.process(c.pid)).filter(|p| p.kill_with(Signal::Term).unwrap_or(false)).count();
    let until = Instant::now() + Duration::from_secs(if asked > 0 { 3 } else { 0 });
    while Instant::now() < until && !copies(&look(), path).is_empty() {
        std::thread::sleep(Duration::from_millis(200));
    }
    let system = look();
    for copy in copies(&system, path).iter().filter(|c| left.iter().any(|l| l.pid == c.pid)) {
        if let Some(p) = system.process(copy.pid) {
            p.kill();
        }
    }
}

#[cfg(target_os = "macos")]
fn with_windows() -> HashMap<u32, bool> {
    HashMap::new()
}

#[cfg(target_os = "macos")]
fn running_app(pid: Pid) -> Option<objc2::rc::Retained<objc2_app_kit::NSRunningApplication>> {
    objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid.as_u32() as i32)
}

/// macOS knows every program that can have a window or a menu bar icon.
#[cfg(target_os = "macos")]
fn is_shown(pid: Pid, _: &HashMap<u32, bool>) -> bool {
    running_app(pid).is_some_and(|a| a.activationPolicy() != objc2_app_kit::NSApplicationActivationPolicy::Prohibited)
}

/// The same as Quit in its menu. The app can refuse.
#[cfg(target_os = "macos")]
fn ask_to_quit(pid: Pid) {
    if let Some(app) = running_app(pid) {
        app.terminate();
    }
}

#[cfg(target_os = "macos")]
fn still_open(_: Pid, name: &str) -> String {
    format!("{name} is still open. It may be asking about unsaved work. Quit it, then try again.")
}

/// Every program with a window of its own, and whether one of them can be seen.
/// Programs in the notification area have one that can't.
#[cfg(windows)]
fn with_windows() -> HashMap<u32, bool> {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
    };
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> i32 {
        // SAFETY: `found` is the map below, which outlives EnumWindows.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            *(*(found as *mut HashMap<u32, bool>)).entry(pid).or_default() |= IsWindowVisible(window) != 0;
        }
        1
    }
    let mut found = HashMap::new();
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(each), &raw mut found as LPARAM) };
    found
}

#[cfg(windows)]
fn is_shown(pid: Pid, windows: &HashMap<u32, bool>) -> bool {
    windows.contains_key(&pid.as_u32())
}

/// Closes its windows as their X would. If it then only runs in the background, tells
/// it to end the way Windows does when a person signs out. The app can refuse both.
#[cfg(windows)]
fn ask_to_quit(pid: Pid) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsWindowVisible, PostMessageW, SendMessageTimeoutW, ENDSESSION_CLOSEAPP, SMTO_ABORTIFHUNG, WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION,
    };
    for window in windows_of(pid) {
        // SAFETY: plain calls. Windows ignores a window that has gone.
        unsafe {
            if IsWindowVisible(window) != 0 {
                PostMessageW(window, WM_CLOSE, 0, 0);
            }
        }
    }
    // A window that's still there may be asking about unsaved work.
    let until = Instant::now() + Duration::from_secs(8);
    while with_windows().get(&pid.as_u32()) == Some(&true) {
        if Instant::now() > until {
            return;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    // Time to save and end by itself.
    std::thread::sleep(Duration::from_secs(3));
    let tell = |message, first| {
        windows_of(pid).into_iter().all(|window| {
            let mut answer = 0;
            // SAFETY: `answer` outlives the call.
            let heard = unsafe { SendMessageTimeoutW(window, message, first, ENDSESSION_CLOSEAPP as isize, SMTO_ABORTIFHUNG, 2000, &mut answer) };
            heard == 0 || answer != 0 || message == WM_ENDSESSION
        })
    };
    let agreed = tell(WM_QUERYENDSESSION, 0);
    tell(WM_ENDSESSION, agreed as usize);
}

#[cfg(windows)]
fn windows_of(pid: Pid) -> Vec<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId},
    };
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> i32 {
        // SAFETY: `found` is the pair below, which outlives EnumWindows.
        unsafe {
            let (pid, list) = &mut *(found as *mut (u32, Vec<HWND>));
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            if owner == *pid {
                list.push(window);
            }
        }
        1
    }
    let mut found = (pid.as_u32(), Vec::new());
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(each), &raw mut found as LPARAM) };
    found.1
}

/// Its windows have closed and it only stays near the clock, like NexaJot. Its own
/// setup would end it too. Not if it's another person's, which has no known path.
#[cfg(windows)]
fn only_in_background(pid: Pid) -> bool {
    with_windows().get(&pid.as_u32()) != Some(&true) && look().process(pid).is_some_and(|p| p.exe().is_some())
}

/// On a Mac, Quit is all it takes, with or without a window.
#[cfg(not(windows))]
fn only_in_background(_: Pid) -> bool {
    false
}

#[cfg(windows)]
fn still_open(pid: Pid, name: &str) -> String {
    if with_windows().get(&pid.as_u32()) == Some(&true) {
        format!("{name} is still open. It may be asking about unsaved work. Close it, then try again.")
    } else {
        format!("{name} is still running in the background. Quit it from its icon near the clock, then try again.")
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn with_windows() -> HashMap<u32, bool> {
    HashMap::new()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn is_shown(_: Pid, _: &HashMap<u32, bool>) -> bool {
    false
}

#[cfg(not(any(target_os = "macos", windows)))]
fn ask_to_quit(_: Pid) {}

#[cfg(not(any(target_os = "macos", windows)))]
fn still_open(_: Pid, name: &str) -> String {
    format!("{name} is still open. Quit it, then try again.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_a_running_program() {
        let me = std::env::current_exe().unwrap();
        assert!(in_use(if cfg!(windows) { &me } else { me.parent().unwrap() }).is_some());
        assert_eq!(in_use(Path::new("/nowhere/App.app/x.exe")), None);
    }

    /// An app that asks about unsaved work, in REFUSES, stays open:
    /// REFUSES=/tmp/Refuses.app cargo test keeps_unsaved_work -- --ignored
    #[test]
    #[ignore]
    #[cfg(any(target_os = "macos", windows))]
    fn keeps_unsaved_work() {
        let path = std::path::PathBuf::from(std::env::var("REFUSES").expect("REFUSES"));
        let mut open = std::process::Command::new(if cfg!(windows) { path.clone() } else { path.join("Contents/MacOS/Refuses") }).spawn().unwrap();
        std::thread::sleep(Duration::from_secs(5));
        let seen = in_use(&path);
        let started = Instant::now();
        let result = close(&path, "Refuses");
        println!("{seen:?}, {result:?} after {:?}", started.elapsed());
        let alive = open.try_wait().unwrap().is_none();
        open.kill().unwrap();
        assert!(seen.is_some_and(|u| u.open));
        assert!(result.unwrap_err().contains("unsaved work"));
        assert!(alive, "it was ended although it said no");
    }

    /// NexaJot run by a stand-in for Claude, on a Mac that has the real ones. COPY is a copy of
    /// NexaJot.app in a temporary folder, and STAND_IN is scripts/stand_in. HOME is a temporary
    /// folder too, so no real notes are opened, and the installed NexaJot isn't touched:
    /// COPY=/tmp/x/NexaJot.app STAND_IN=/tmp/x/Claude.app/Contents/MacOS/Claude cargo test closes_a_copy -- --ignored --nocapture
    #[test]
    #[ignore]
    #[cfg(target_os = "macos")]
    fn closes_a_copy() {
        let path = std::fs::canonicalize(std::env::var("COPY").expect("COPY")).unwrap();
        assert!(!path.starts_with("/Applications"), "this must be a copy");
        let home = path.parent().unwrap().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let program = std::fs::read_dir(path.join("Contents/MacOS")).unwrap().flatten().next().unwrap().path();
        for how in ["once", "again"] {
            let mut claude = std::process::Command::new(std::env::var("STAND_IN").expect("STAND_IN"));
            let mut claude = claude.arg(&program).arg(how).env("HOME", &home).spawn().unwrap();
            std::thread::sleep(Duration::from_secs(4));
            let seen = in_use(&path);
            let closed = close(&path, "NexaJot");
            let left = in_use(&path);
            let alive = claude.try_wait().unwrap().is_none();
            claude.kill().unwrap();
            std::thread::sleep(Duration::from_secs(1));
            println!("{how}: {seen:?}, {closed:?}, left {left:?}");
            assert_eq!(seen, Some(InUse { open: false, by: Some("Claude".into()) }));
            assert!(alive, "the program that started it was closed too");
            if how == "once" {
                assert_eq!((closed, left), (Ok(()), None));
            } else {
                assert!(closed.unwrap_err().contains("Claude keeps starting"));
            }
        }
    }

    /// A stand-in for Claude, which starts an app without a window. A Mac doesn't run
    /// copies of its own bash and sleep, so closes_a_copy does this there.
    #[test]
    #[cfg(target_os = "linux")]
    fn closes_copies_that_another_program_started() {
        use std::process::Command;
        let folder = std::env::temp_dir().join(format!("nexashelf-running-{}", std::process::id()));
        let app = folder.join("App.app");
        std::fs::create_dir_all(&app).unwrap();
        let tool = |name: &str, to: &Path| {
            let from = ["/bin", "/usr/bin"].iter().map(|f| Path::new(f).join(name)).find(|p| p.exists()).unwrap();
            std::fs::copy(from, to).unwrap();
        };
        tool("sleep", &app.join("app"));
        tool("bash", &folder.join("claude"));
        let start = |script: &str| {
            let started = Command::new(folder.join("claude")).args(["-c", script]).arg("claude").arg(app.join("app")).spawn().unwrap();
            std::thread::sleep(Duration::from_millis(700));
            started
        };
        let mut claude = start(r#""$1" 60 & "$1" 61 & wait; sleep 60"#);
        let seen = Some(InUse { open: false, by: Some("Claude".into()) });
        assert_eq!(in_use(&app), seen);
        let link = folder.join("link");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        assert_eq!(in_use(&link.join("App.app")), seen);
        close(&app, "App").unwrap();
        assert_eq!(in_use(&app), None);
        assert!(claude.try_wait().unwrap().is_none(), "the program that started them goes on");
        claude.kill().unwrap();

        let mut claude = start(r#"while true; do "$1" 60; done"#);
        assert_eq!(close(&app, "App").unwrap_err(), "Claude keeps starting App again. Quit Claude, then try again.");
        claude.kill().unwrap();
        for p in look().processes().values().filter(|p| p.exe().is_some_and(|e| e.starts_with(&app))) {
            p.kill();
        }

        // Started by the person: not a hidden copy, so it's never ended.
        let mut mine = Command::new(app.join("app")).arg("60").spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(in_use(&app), Some(InUse { open: true, by: None }));
        assert!(close(&app, "App").is_err());
        assert!(mine.try_wait().unwrap().is_none());
        mine.kill().unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
