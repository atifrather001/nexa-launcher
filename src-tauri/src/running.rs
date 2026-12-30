//! Whether an app is running, which program started it, and closing it.
//! An app with a window is only ever asked to quit, as its own menu would, so
//! that it can ask about unsaved work and stay. Only copies without any window
//! that another program started, as Claude does with NexaJot, are ended.

use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct InUse {
    /// The program that runs it without a window. None if the app itself is open.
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
    let hidden = copies.iter().all(|c| !c.shown && c.by.is_some());
    copies.into_iter().next().map(|c| InUse { by: c.by.filter(|_| hidden) })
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
    let folder = folder.to_string_lossy().to_lowercase();
    let program = path.file_name().unwrap_or_default();
    let all = system.processes();
    let ours = |p: &Process| match p.exe() {
        Some(exe) => Path::new(&exe.to_string_lossy().to_lowercase()).starts_with(&folder),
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
    for copy in copies(&look(), path).iter().filter(|c| c.shown) {
        ask_to_quit(copy.pid);
        if !gone(20, Some(copy.pid)) {
            return Err(still_open(copy.pid, name));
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
        if by.is_none() {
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

/// Closes its windows as their X would. If it then only runs in the background, asks
/// it to end the way Windows does before an update. The app can refuse both.
#[cfg(windows)]
fn ask_to_quit(pid: Pid) {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE},
    };
    unsafe extern "system" fn each(window: HWND, pid: LPARAM) -> i32 {
        // SAFETY: plain calls with a window that Windows just gave.
        unsafe {
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            if owner == pid as u32 && IsWindowVisible(window) != 0 {
                PostMessageW(window, WM_CLOSE, 0, 0);
            }
        }
        1
    }
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(each), pid.as_u32() as LPARAM) };
    for _ in 0..16 {
        std::thread::sleep(Duration::from_millis(500));
        match with_windows().get(&pid.as_u32()) {
            None => return,
            Some(true) => {}
            Some(false) => break,
        }
    }
    // A window that's still there may be asking about unsaved work.
    if with_windows().get(&pid.as_u32()) == Some(&false) {
        end_session(pid.as_u32());
    }
}

#[cfg(windows)]
fn end_session(pid: u32) {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME},
        System::{
            RestartManager::{RmEndSession, RmRegisterResources, RmShutdown, RmStartSession, CCH_RM_SESSION_KEY, RM_UNIQUE_PROCESS},
            Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    };
    // SAFETY: every pointer is to a local that outlives the call, and both handles are closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return;
        }
        let mut times: [FILETIME; 4] = std::mem::zeroed();
        let [started, ended, kernel, user] = &mut times;
        let known = GetProcessTimes(process, started, ended, kernel, user) != 0;
        CloseHandle(process);
        let (mut session, mut key) = (0, [0u16; CCH_RM_SESSION_KEY as usize + 1]);
        if !known || RmStartSession(&mut session, 0, key.as_mut_ptr()) != 0 {
            return;
        }
        let one = RM_UNIQUE_PROCESS { dwProcessId: pid, ProcessStartTime: times[0] };
        if RmRegisterResources(session, 0, std::ptr::null(), 1, &one, 0, std::ptr::null()) == 0 {
            const DONT_FORCE: u32 = 0;
            RmShutdown(session, DONT_FORCE, None);
        }
        RmEndSession(session);
    }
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

    /// A stand-in for Claude, which starts an app without a window.
    #[test]
    #[cfg(unix)]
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
        assert_eq!(in_use(&app), Some(InUse { by: Some("Claude".into()) }));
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
        assert_eq!(in_use(&app), Some(InUse { by: None }));
        assert!(close(&app, "App").is_err());
        assert!(mine.try_wait().unwrap().is_none());
        mine.kill().unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
