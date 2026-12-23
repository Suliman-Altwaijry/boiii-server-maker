//! Handing things over to Windows: open a folder in Explorer, open a URL.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUERY_USER_NOTIFICATION_STATE, QUNS_ACCEPTS_NOTIFICATIONS, QUNS_BUSY,
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FlashWindowEx, GetForegroundWindow, FLASHWINFO, FLASHWINFO_FLAGS, FLASHW_TIMERNOFG, FLASHW_TRAY,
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
    flash(window, FLASHW_TRAY | FLASHW_TIMERNOFG, 0);
}

/// The same for what is only good to know: three times, and not while a game
/// fills the screen, as the taskbar can come up over it. Friends often join
/// while the host plays.
pub fn mention(window: HWND) {
    let mut state = QUNS_ACCEPTS_NOTIFICATIONS;
    // SAFETY: writes one number. If it fails, the first value stays.
    unsafe { SHQueryUserNotificationState(&mut state) };
    if !fills_the_screen(state) {
        flash(window, FLASHW_TRAY, 3);
    }
}

fn fills_the_screen(state: QUERY_USER_NOTIFICATION_STATE) -> bool {
    [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&state)
}

fn flash(window: HWND, how: FLASHWINFO_FLAGS, times: u32) {
    let flash = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: window,
        dwFlags: how,
        uCount: times,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_that_fills_the_screen_is_left_alone() {
        assert!(fills_the_screen(QUNS_RUNNING_D3D_FULL_SCREEN));
        assert!(fills_the_screen(QUNS_BUSY), "a full-screen window without a border counts too");
        assert!(!fills_the_screen(QUNS_ACCEPTS_NOTIFICATIONS));
    }
}
