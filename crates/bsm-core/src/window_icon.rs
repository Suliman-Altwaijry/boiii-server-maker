//! The icon of this program's windows, in the title bar and the taskbar.

use std::ffi::c_void;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, SM_CXICON,
    SM_CXSMICON, WM_SETICON,
};

/// The number that `build.rs` gives the icon. Windows takes it for a name.
const ICON: usize = 1;

/// Gives the window (its `HWND`) the icons that `build.rs` put into the running
/// program. The small ones are drawn for their size; egui and Native Windows
/// GUI would shrink a big one.
pub fn set(window: *mut c_void) {
    if window.is_null() {
        return;
    }
    for (which, size) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
        // SAFETY: only reads this program's own resource. Windows keeps a
        // shared icon until the program ends, and checks the window's handle.
        unsafe {
            let (program, pixels) = (GetModuleHandleW(std::ptr::null()), GetSystemMetrics(size));
            let icon = LoadImageW(program, ICON as _, IMAGE_ICON, pixels, pixels, LR_SHARED);
            if !icon.is_null() {
                SendMessageW(window, WM_SETICON, which as usize, icon as isize);
            }
        }
    }
}
