//! Copying a text, in a window station of this test's own: that has another
//! clipboard than the desktop, and what the user has copied stays.

use bsm_core::tray;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::StationsAndDesktops::{
    CreateWindowStationW, GetProcessWindowStation, GetUserObjectInformationW, SetProcessWindowStation,
    UOI_NAME,
};

const EVERYTHING: u32 = 0x37F; // WINSTA_ALL_ACCESS
const TEXT: u32 = 13; // CF_UNICODETEXT

/// The name of the station that this program belongs to.
fn station() -> String {
    let mut name = [0u16; 200];
    let mut bytes = 0;
    let room = std::mem::size_of_val(&name) as u32;
    // SAFETY: no more than there is room for is written.
    let known = unsafe {
        let station = GetProcessWindowStation();
        GetUserObjectInformationW(station as _, UOI_NAME, name.as_mut_ptr().cast(), room, &mut bytes)
    };
    assert_ne!(known, 0);
    String::from_utf16_lossy(&name[..bytes as usize / 2]).trim_end_matches('\0').to_string()
}

#[test]
fn a_text_gets_onto_the_clipboard() {
    // SAFETY: the station stays open until the test program ends, and the
    // text is read while the clipboard is open.
    unsafe {
        let ours = CreateWindowStationW(std::ptr::null(), 0, EVERYTHING, std::ptr::null());
        if ours.is_null() || SetProcessWindowStation(ours) == 0 {
            eprintln!("Not tested: Windows gives this program no station of its own here.");
            return;
        }
        assert_ne!(station(), "WinSta0", "this is the user's clipboard");

        let text = "password brains; connect 192.0.2.1:27017 \u{1F9DF}";
        assert!(tray::copy("before") && tray::copy(text));
        assert_ne!(OpenClipboard(std::ptr::null_mut()), 0);
        let memory = GetClipboardData(TEXT);
        let units = GlobalLock(memory as _).cast::<u16>();
        assert!(!units.is_null());
        let length = (0..).take_while(|at| *units.add(*at) != 0).count();
        let found = String::from_utf16_lossy(std::slice::from_raw_parts(units, length));
        GlobalUnlock(memory as _);
        EmptyClipboard();
        CloseClipboard();
        assert_eq!(found, text);
    }
}
