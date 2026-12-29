//! Keeps a Windows machine awake when power settings are locked.
//!
//! Two mechanisms are combined:
//! 1. `SetThreadExecutionState` tells the power manager the system and display
//!    are in use (same API video players and PowerToys Awake use).
//! 2. A periodic 1px mouse nudge via `SendInput` resets the user idle timer,
//!    which covers idle-based screen lock and "away" presence status.
//!
//! Every launch toggles: if a daemon is running it is told to stop, otherwise a
//! daemon is started. The running state is a named event in the session
//! namespace, so the check is atomic and does not depend on process names.

// Release builds run without a console window; debug builds keep it for output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    env, mem,
    process::{self, Command, Stdio},
    ptr, thread,
    time::Duration,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, WAIT_TIMEOUT},
    Security::SECURITY_ATTRIBUTES,
    System::{
        LibraryLoader::GetModuleHandleW,
        Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState},
        Threading::{CreateEventW, SetEvent, WaitForSingleObject},
    },
    UI::{
        Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput},
        Shell::{
            NIF_ICON, NIF_INFO, NIF_TIP, NIIF_LARGE_ICON, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY,
            NOTIFYICONDATAW, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetSystemMetrics, HICON, HWND_MESSAGE, IMAGE_ICON, LR_DEFAULTCOLOR,
            LoadImageW, SM_CXICON, SM_CXSMICON, SYSTEM_METRICS_INDEX, SetProcessDPIAware,
        },
    },
};

const DEFAULT_INTERVAL_SECS: u64 = 4 * 60 + 55;
const EVENT_NAME: &str = r"Local\sleepless-stop";
const DAEMON_FLAG: &str = "--daemon";
// Keep the tray icon alive long enough for the OFF notification to be shown.
const OFF_NOTICE_DELAY: Duration = Duration::from_secs(5);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(n)) {
        *d = c;
    }
}

fn nudge_mouse(dx: i32) -> bool {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy: 0, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE, time: 0, dwExtraInfo: 0 },
        },
    };
    unsafe { SendInput(1, &input, mem::size_of::<INPUT>() as i32) == 1 }
}

/// Loads the embedded application icon (resource ID 1) at the given system metric size.
fn load_icon(metric: SYSTEM_METRICS_INDEX) -> HICON {
    unsafe {
        let size = GetSystemMetrics(metric);
        LoadImageW(GetModuleHandleW(ptr::null()), ptr::without_provenance(1), IMAGE_ICON, size, size, LR_DEFAULTCOLOR)
    }
}

/// Tray icon used to show balloon notifications (rendered as toasts on Windows 10+).
struct Tray {
    hwnd: HWND,
    data: NOTIFYICONDATAW,
}

impl Tray {
    fn new(tip: &str) -> Option<Self> {
        let class = wide("STATIC");
        let hwnd = unsafe {
            CreateWindowExW(0, class.as_ptr(), ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, ptr::null_mut(), ptr::null_mut(), ptr::null())
        };
        if hwnd.is_null() {
            return None;
        }
        let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
        data.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = 1;
        data.uFlags = NIF_ICON | NIF_TIP;
        data.hIcon = load_icon(SM_CXSMICON);
        data.hBalloonIcon = load_icon(SM_CXICON);
        copy_wide(&mut data.szTip, tip);
        if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
            unsafe { DestroyWindow(hwnd) };
            return None;
        }
        Some(Self { hwnd, data })
    }

    fn notify(&mut self, title: &str, text: &str) {
        self.data.uFlags = NIF_INFO | NIF_TIP;
        self.data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
        self.data.szInfoTitle = [0; 64];
        self.data.szInfo = [0; 256];
        copy_wide(&mut self.data.szInfoTitle, title);
        copy_wide(&mut self.data.szInfo, text);
        copy_wide(&mut self.data.szTip, title);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.data);
            DestroyWindow(self.hwnd);
        }
    }
}

fn parse_interval(arg: Option<String>) -> Duration {
    let Some(arg) = arg else {
        return Duration::from_secs(DEFAULT_INTERVAL_SECS);
    };
    match arg.parse::<u64>() {
        Ok(secs) if secs > 0 => Duration::from_secs(secs),
        _ => {
            eprintln!("usage: sleepless [interval-seconds]  (default {DEFAULT_INTERVAL_SECS})");
            process::exit(2);
        }
    }
}

/// Stops a running daemon or starts a new one.
fn toggle(interval: Option<String>) {
    let _ = parse_interval(interval.clone());

    // The handle is inheritable so the daemon owns the event as soon as it starts,
    // even if this process exits before the daemon gets scheduled.
    let sa = SECURITY_ATTRIBUTES {
        nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: ptr::null_mut(),
        bInheritHandle: 1,
    };
    let name = wide(EVENT_NAME);
    let event = unsafe { CreateEventW(&sa, 1, 0, name.as_ptr()) };
    if event.is_null() {
        eprintln!("error: CreateEventW failed");
        process::exit(1);
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // The daemon shows the OFF notification itself.
        unsafe { SetEvent(event) };
        return;
    }

    let exe = env::current_exe().unwrap_or_else(|e| {
        eprintln!("error: cannot locate own executable: {e}");
        process::exit(1);
    });
    let mut cmd = Command::new(exe);
    cmd.arg(DAEMON_FLAG).arg((event as usize).to_string());
    cmd.args(interval);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Err(e) = cmd.spawn() {
        eprintln!("error: cannot start daemon: {e}");
        process::exit(1);
    }
}

fn run_daemon(event: HANDLE, interval: Duration) {
    // The flags stay in effect until reset or the thread exits.
    if unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) } == 0 {
        eprintln!("warning: SetThreadExecutionState failed, relying on mouse nudges only");
    }

    // Without DPI awareness the icon sizes are reported for 100% scaling and look blurry.
    unsafe { SetProcessDPIAware() };
    let mut tray = Tray::new("Sleepless");
    if let Some(tray) = tray.as_mut() {
        tray.notify("Sleepless ON", "Keeping the computer awake");
    }

    let timeout_ms = u32::try_from(interval.as_millis()).unwrap_or(u32::MAX - 1);
    let mut dx = -1;
    while unsafe { WaitForSingleObject(event, timeout_ms) } == WAIT_TIMEOUT {
        if !nudge_mouse(dx) {
            eprintln!("warning: SendInput failed");
        }
        dx = -dx;
    }

    // Release the event first so a new launch can start a fresh daemon right away.
    unsafe {
        CloseHandle(event);
        SetThreadExecutionState(ES_CONTINUOUS);
    }
    if let Some(tray) = tray.as_mut() {
        tray.notify("Sleepless OFF", "Normal sleep settings restored");
        thread::sleep(OFF_NOTICE_DELAY);
    }
}

fn main() {
    let mut args = env::args().skip(1);
    match args.next() {
        Some(flag) if flag == DAEMON_FLAG => {
            // Invoked by `toggle` with the inherited event handle value.
            let event = args.next().and_then(|h| h.parse::<usize>().ok()).unwrap_or_else(|| {
                eprintln!("error: {DAEMON_FLAG} requires an event handle");
                process::exit(2);
            }) as HANDLE;
            run_daemon(event, parse_interval(args.next()));
        }
        interval => toggle(interval),
    }
}
