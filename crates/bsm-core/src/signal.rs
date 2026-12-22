//! Named signs between copies of this program that run at the same time.
//! Windows keeps them, and takes one down when the program that put it up
//! ends or crashes.

use std::iter;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
};

/// A sign that others can see, and can touch once.
pub struct Signal(HANDLE);

// SAFETY: Windows allows the use of a handle from every thread.
unsafe impl Send for Signal {}

/// For the programs of the user who is signed in.
fn wide(name: &str) -> Vec<u16> {
    format!("Local\\{name}").encode_utf16().chain(iter::once(0)).collect()
}

impl Signal {
    /// None if somebody else has put up the same sign.
    pub fn put_up(name: &str) -> Option<Signal> {
        // SAFETY: the name ends with a zero and outlives the call.
        let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, wide(name).as_ptr()) };
        let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if handle.is_null() {
            return None;
        }
        let signal = Signal(handle);
        (!taken).then_some(signal)
    }

    /// Somebody has touched it.
    pub fn is_touched(&self) -> bool {
        // SAFETY: the handle is open for as long as `self`.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY: nobody else closes it.
        unsafe { CloseHandle(self.0) };
    }
}

fn with(name: &str, then: impl FnOnce(HANDLE)) -> bool {
    // SAFETY: as above.
    let handle = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr()) };
    if handle.is_null() {
        return false;
    }
    then(handle);
    unsafe { CloseHandle(handle) };
    true
}

pub fn is_up(name: &str) -> bool {
    with(name, |_| ())
}

/// Returns false if the sign is not up.
pub fn touch(name: &str) -> bool {
    with(name, |handle| {
        // SAFETY: the handle is open.
        unsafe { SetEvent(handle) };
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_is_seen_touched_and_taken_down() {
        let name = format!("bsm-test-sign-{}", std::process::id());
        assert!(!is_up(&name) && !touch(&name));
        let sign = Signal::put_up(&name).unwrap();
        assert!(is_up(&name) && !sign.is_touched());
        assert!(Signal::put_up(&name).is_none(), "one is enough");
        assert!(touch(&name) && sign.is_touched());
        drop(sign);
        assert!(!is_up(&name));
        assert!(!Signal::put_up(&name).unwrap().is_touched(), "a new one is untouched");
    }
}
