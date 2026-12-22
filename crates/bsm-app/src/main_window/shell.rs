//! Handing things over to Windows: open a folder in Explorer, open a URL.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FlashWindowEx, GetForegroundWindow, FLASHWINFO, FLASHW_TIMERNOFG, FLASHW_TRAY,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn open_in_explorer(path: &Path) {
    let explorer = std::env::var_os("SystemRoot")
        .map(|r| PathBuf::from(r).join("explorer.exe"))
        .unwrap_or_else(|| "explorer.exe".into());
    let _ = Command::new(explorer).arg(path).spawn();
}

/// Lights up the window's button in the taskbar, unless the user is looking at
/// the window: what takes a while is waited for somewhere else. (egui's own
/// command does nothing for a window that was opened behind another one.)
pub fn call_for_attention(window: HWND) {
    let flash = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: window,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: both only read what they are given; Windows checks the handle.
    unsafe {
        if !window.is_null() && GetForegroundWindow() != window {
            FlashWindowEx(&flash);
        }
    }
}

pub fn open_url(url: &str) {
    let cmd = std::env::var_os("ComSpec").map(PathBuf::from).unwrap_or_else(|| "cmd.exe".into());
    let _ = Command::new(cmd).args(["/c", "start", "", url]).creation_flags(CREATE_NO_WINDOW).spawn();
}
