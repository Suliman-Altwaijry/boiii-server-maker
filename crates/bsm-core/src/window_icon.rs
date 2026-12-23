//! The icon of this program's windows, in the title bar and the taskbar.

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, SM_CXICON,
    SM_CXSMICON, WM_SETICON,
};

/// The number that `build.rs` gives the icon. Windows takes it for a name.
const ICON: usize = 1;

/// This program's icon in one of Windows' sizes, such as `SM_CXSMICON`. 0 if there is none.
pub(crate) fn load(size: i32) -> isize {
    // SAFETY: only reads this program's own resource. Windows keeps a shared icon until the
    // program ends.
    unsafe {
        let (program, pixels) = (GetModuleHandleW(std::ptr::null()), GetSystemMetrics(size));
        LoadImageW(program, ICON as _, IMAGE_ICON, pixels, pixels, LR_SHARED) as isize
    }
}

/// Gives the window (its `HWND` as a number) the icons that `build.rs` put into the running
/// program. The small ones are drawn for their size; egui and Native Windows
/// GUI would shrink a big one.
pub fn set(window: isize) {
    if window == 0 {
        return;
    }
    for (which, size) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
        let icon = load(size);
        if icon != 0 {
            // SAFETY: Windows checks the window's handle.
            unsafe { SendMessageW(window as _, WM_SETICON, which as usize, icon) };
        }
    }
}
