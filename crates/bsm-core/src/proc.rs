//! Small process helpers on top of the Win32 API.

use std::path::PathBuf;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetPriorityClass, GetProcessTimes, GetSystemTimes, OpenProcess,
    QueryFullProcessImageNameW, SetPriorityClass, TerminateProcess, WaitForSingleObject,
    ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_TERMINATE,
};

const SYNCHRONIZE: u32 = 0x0010_0000;
const STILL_ACTIVE: u32 = 259;

#[derive(Debug, Clone, PartialEq)]
pub struct ProcInfo {
    pub pid: u32,
    /// Full path of the program file.
    pub exe: PathBuf,
    /// Creation time (Windows FILETIME). Together with the pid this identifies
    /// one process even after the pid number is reused.
    pub created: u64,
}

/// Details of a running process, or None if it does not exist, has exited or
/// may not be inspected.
pub fn info(pid: u32) -> Option<ProcInfo> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut result = None;
        let mut code = 0u32;
        if GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE {
            let mut buf = vec![0u16; 32768];
            let mut len = buf.len() as u32;
            let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let (mut c, mut e, mut k, mut u) = (zero, zero, zero, zero);
            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0
                && GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) != 0
            {
                result = Some(ProcInfo {
                    pid,
                    exe: PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])),
                    created: ((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64,
                });
            }
        }
        CloseHandle(h);
        result
    }
}

/// A process that is waited for.
pub struct Watched(HANDLE);

impl Watched {
    /// `created` as in [`ProcInfo`]; 0 if it is not known.
    pub fn open(pid: u32, created: u64) -> Option<Watched> {
        // SAFETY: a plain call; the handle is closed when the value is dropped.
        let handle = unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        let watched = (!handle.is_null()).then_some(Watched(handle))?;
        // Opened first: from now on the number belongs to nobody else.
        (created == 0 || info(pid).is_some_and(|p| p.created == created)).then_some(watched)
    }

    /// Waits that long at most. True if the process is gone.
    pub fn ends_within(&self, time: std::time::Duration) -> bool {
        unsafe { WaitForSingleObject(self.0, time.as_millis() as u32) == WAIT_OBJECT_0 }
    }

    /// The error of Windows that ended it, such as 0xC0000135 for a missing
    /// library. None if it runs, or has ended by itself.
    pub fn windows_error(&self) -> Option<u32> {
        let mut code = 0;
        let ok = unsafe { GetExitCodeProcess(self.0, &mut code) };
        // Above are the -1 and the like that programs end each other with.
        (ok != 0 && (0xC000_0000..0xF000_0000).contains(&code)).then_some(code)
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Memory a process uses, in bytes.
pub fn memory(pid: u32) -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        let ok = GetProcessMemoryInfo(h, &mut counters, size);
        CloseHandle(h);
        (ok != 0).then_some(counters.WorkingSetSize as u64)
    }
}

/// Whether this process gets the processor before the programs of the user, or
/// with them again. Leaves one alone that somebody has given another priority.
/// False if Windows does not let us.
pub fn go_first(pid: u32, first: bool) -> bool {
    let (from, to) = if first {
        (NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS)
    } else {
        (ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS)
    };
    // SAFETY: plain calls; the handle is closed.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let done = match GetPriorityClass(h) {
            0 => false,
            now if now == from => SetPriorityClass(h, to) != 0,
            _ => true,
        };
        CloseHandle(h);
        done
    }
}

/// The processor time that a process has used since its start.
#[derive(Debug, Clone)]
pub struct Used {
    pub pid: u32,
    /// Its file name.
    pub name: String,
    pub created: u64,
    /// In steps of 100 nanoseconds.
    pub time: u64,
}

/// Of every process that Windows lets us ask.
pub fn time_used() -> Vec<Used> {
    let ask = |p: Listed| {
        let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        // SAFETY: four places for the four times; the handle is closed.
        let ok = unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, p.pid);
            if h.is_null() {
                return None;
            }
            let [c, e, k, u] = &mut t;
            let ok = GetProcessTimes(h, c, e, k, u);
            CloseHandle(h);
            ok != 0
        };
        let [created, _, kernel, user] = t.map(number);
        ok.then_some(Used { pid: p.pid, name: p.name, created, time: kernel + user })
    };
    all().into_iter().filter_map(ask).collect()
}

fn number(time: FILETIME) -> u64 {
    (time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64
}

/// How long all cores together had nothing to do, and how long there were.
pub fn system_times() -> Option<(u64, u64)> {
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 3];
    let [i, k, u] = &mut t;
    // SAFETY: three places for the three times.
    let ok = unsafe { GetSystemTimes(i, k, u) };
    // The time of the kernel includes the idle one.
    let [idle, kernel, user] = t.map(number);
    (ok != 0).then_some((idle, kernel + user))
}

/// How much of the processor was in use between two of those, in percent.
pub fn busy_between(before: Option<(u64, u64)>, after: Option<(u64, u64)>) -> Option<u32> {
    let ((idle, all), (idle_now, all_now)) = (before?, after?);
    let all = all_now.checked_sub(all).filter(|all| *all > 0)?;
    Some((100 - (idle_now.saturating_sub(idle) * 100 / all).min(100)) as u32)
}

/// Free memory and all of it, in megabytes.
pub fn free_memory() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: only numbers, for which 0 is a value; Windows is told the size.
    let mut memory: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    memory.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&mut memory) };
    (ok != 0).then_some((memory.ullAvailPhys >> 20, memory.ullTotalPhys >> 20))
}

/// Whether this PC runs on its battery.
pub fn on_battery() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: only numbers, for which 0 is a value.
    let mut power: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // 1: plugged in. 255: Windows does not know.
    unsafe { GetSystemPowerStatus(&mut power) != 0 && power.ACLineStatus == 0 }
}

/// A process' creation time as seconds since 1970.
pub fn since_1970(created: u64) -> u64 {
    // Windows counts tenths of microseconds since 1601.
    (created / 10_000_000).saturating_sub(11_644_473_600)
}

/// A line of Windows' list of processes.
struct Listed {
    pid: u32,
    /// Who started it. The number can belong to another process by now.
    parent: u32,
    /// Its file name at the start.
    name: String,
}

fn all() -> Vec<Listed> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                out.push(Listed {
                    pid: entry.th32ProcessID,
                    parent: entry.th32ParentProcessID,
                    name: String::from_utf16_lossy(&entry.szExeFile[..len]),
                });
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

/// Pids of all processes whose file name matches (case-insensitive).
pub fn pids_by_name(name: &str) -> Vec<u32> {
    all().into_iter().filter(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.pid).collect()
}

/// A running process of this program file that the process `parent`, which was
/// there from `since` on, has started.
pub fn started_by(parent: u32, since: u64, exe: &std::path::Path) -> Option<ProcInfo> {
    let children = all().into_iter().filter(|p| p.parent == parent);
    children.filter_map(|p| info(p.pid)).find(|p| p.created >= since && same_file(&p.exe, exe))
}

/// True if both paths name the same file. Windows can report a different
/// spelling for a running program than the one it was started with (a folder
/// reached through a link, or app-data redirection for packaged apps), so the
/// fully resolved paths are compared as well as the plain text.
pub fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    use crate::paths::norm;
    if norm(a) == norm(b) {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => norm(&x) == norm(&y),
        _ => false,
    }
}

/// Running processes started from exactly this program file.
pub fn running_from(exe: &std::path::Path) -> Vec<ProcInfo> {
    let Some(name) = exe.file_name().map(|n| n.to_string_lossy().to_string()) else {
        return Vec::new();
    };
    pids_by_name(&name).into_iter().filter_map(info).filter(|p| same_file(&p.exe, exe)).collect()
}

/// True if the console window is this program's own and goes away with it:
/// somebody opened the program by a double-click.
pub fn has_own_console() -> bool {
    let mut users = [0u32; 2];
    // SAFETY: the list has room for as many numbers as it says.
    let count = unsafe { windows_sys::Win32::System::Console::GetConsoleProcessList(users.as_mut_ptr(), 2) };
    count == 1
}

/// Stops child processes started afterwards from inheriting this program's
/// own input/output handles. Without this a long-running child (the server)
/// keeps the caller's output pipe open, and a script reading this program's
/// output waits until the server exits.
pub fn keep_std_handles_private() {
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    unsafe {
        for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let h = GetStdHandle(id);
            if !h.is_null() && h != INVALID_HANDLE_VALUE {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

/// Windows is shutting down, or signing the user out, and ends one program
/// after the other.
pub fn windows_is_ending() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: only asks for a number.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

/// Keeps the PC from going to sleep by itself for as long as the calling
/// thread runs, or until it is called with false. The screen may still turn off.
pub fn keep_awake(on: bool) {
    use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
    unsafe {
        SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS });
    }
}

/// Wakes this PC from sleep at a time, if Windows allows that: its power
/// options have a setting for it, which is often off on battery. Dropping this
/// calls it off.
pub struct WakeTimer(isize);

impl WakeTimer {
    /// `time`: in seconds since 1970.
    pub fn at(time: i64) -> Option<WakeTimer> {
        use windows_sys::Win32::System::Threading::{CreateWaitableTimerW, SetWaitableTimer};
        // Windows counts in steps of 100 nanoseconds since 1601.
        let due = time.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
        // SAFETY: a timer without a name, which nobody else has.
        unsafe {
            let timer = CreateWaitableTimerW(std::ptr::null(), 1, std::ptr::null());
            if timer.is_null() {
                return None;
            }
            let timer = WakeTimer(timer as isize);
            let set = SetWaitableTimer(timer.0 as _, &due, 0, None, std::ptr::null(), 1);
            (set != 0).then_some(timer)
        }
    }
}

impl Drop for WakeTimer {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's own.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0 as _) };
    }
}

/// Asks a program to close, as a click on the X of its window does. False if
/// it has no window.
pub fn ask_to_close(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
    };
    struct Search {
        pid: u32,
        found: bool,
    }
    unsafe extern "system" fn window(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: the value below, which outlives the search.
        let search = unsafe { &mut *(search as *mut Search) };
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(window, &mut pid);
            if pid == search.pid && IsWindowVisible(window) != 0 {
                search.found |= PostMessageW(window, WM_CLOSE, 0, 0) != 0;
            }
        }
        TRUE
    }
    let mut search = Search { pid, found: false };
    unsafe { EnumWindows(Some(window), std::ptr::addr_of_mut!(search) as LPARAM) };
    search.found
}

/// Ends a process and waits up to five seconds for it to be gone.
pub fn terminate(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 1) != 0;
        if ok {
            WaitForSingleObject(h, 5000);
        }
        CloseHandle(h);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::IDLE_PRIORITY_CLASS;

    #[test]
    fn windows_takes_an_alarm() {
        let in_a_year = crate::autopilot::now() as i64 + 365 * 24 * 60 * 60;
        assert!(WakeTimer::at(in_a_year).is_some());
        assert!(WakeTimer::at(i64::MAX).is_none());
    }

    #[test]
    fn same_file_sees_through_links() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("a.exe"), b"x").unwrap();
        std::fs::write(real.join("b.exe"), b"x").unwrap();
        let link = tmp.path().join("link");
        crate::fsutil::make_junction(&real, &link).unwrap();
        assert!(same_file(&link.join("a.exe"), &real.join("a.exe")));
        assert!(same_file(&real.join("A.EXE"), &real.join("a.exe")));
        assert!(!same_file(&link.join("a.exe"), &real.join("b.exe")));
        assert!(!same_file(&real.join("missing.exe"), &real.join("a.exe")));
    }

    #[test]
    fn windows_is_not_ending_now() {
        assert!(!windows_is_ending());
    }

    #[test]
    fn sees_itself_and_can_end_a_child() {
        let me = info(std::process::id()).expect("own process");
        assert!(same_file(&me.exe, &std::env::current_exe().unwrap()));
        assert!(running_from(&me.exe).iter().any(|p| p.pid == me.pid));

        let sys = crate::paths::system32().unwrap();
        let mut child = std::process::Command::new(sys.join("ping.exe"))
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let ci = info(child.id()).expect("child visible");
        assert!(ci.created >= me.created);

        let priority = || unsafe { GetPriorityClass(child.as_raw_handle()) };
        unsafe { SetPriorityClass(child.as_raw_handle(), NORMAL_PRIORITY_CLASS) };
        assert!(go_first(child.id(), true));
        assert_eq!(priority(), ABOVE_NORMAL_PRIORITY_CLASS);
        assert!(go_first(child.id(), true) && go_first(child.id(), false));
        assert_eq!(priority(), NORMAL_PRIORITY_CLASS);
        // Somebody has chosen it in the Task Manager.
        unsafe { SetPriorityClass(child.as_raw_handle(), IDLE_PRIORITY_CLASS) };
        assert!(go_first(child.id(), true) && priority() == IDLE_PRIORITY_CLASS);
        assert!(terminate(child.id()));
        let _ = child.wait();
        assert!(info(child.id()).is_none());
        assert!(info(0xFFFF_FFF0).is_none());
    }
}
