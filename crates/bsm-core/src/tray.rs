//! An icon near the clock, with a menu and notifications. For the part of
//! this program that has no window, and for a window that is behind others:
//! the user can see that the server runs, and get at it.

use crate::window_icon;
use crate::APP_TITLE;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GlobalFree, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const FROM_ICON: u32 = WM_APP + 1;
const CHANGED: u32 = WM_APP + 2;
/// Enter on the icon. Windows sends it twice.
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const TEXT: u32 = 13; // CF_UNICODETEXT
/// More notifications than that do not wait for the icon.
const MOST_NEWS: usize = 5;
/// A double-click opens one window, not two.
const DOUBLE: Duration = Duration::from_secs(2);

/// What somebody picks in the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Open,
    CopyInvite,
    Stop,
    Quit,
}

/// The menu; the first entry is what a click on the icon does.
const MENU: [(Wish, &str); 3] =
    [(Wish::Open, "Open"), (Wish::CopyInvite, "Copy invite"), (Wish::Stop, "Stop server")];

/// The same while the server is closed and somebody waits for its opening.
const MENU_WHILE_CLOSED: [(Wish, &str); 2] =
    [(Wish::Open, "Open"), (Wish::Quit, "Quit: the server does not open by itself")];

/// What the icon says. Can be used from every thread.
#[derive(Clone, Default)]
pub struct Voice(Arc<Said>);

#[derive(Default)]
struct Said {
    window: AtomicIsize,
    /// Windows shows the icon.
    there: AtomicBool,
    closed: AtomicBool,
    state: Mutex<String>,
    news: Mutex<VecDeque<(String, String)>>,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

impl Voice {
    /// What the server does, for the icon's tooltip and its menu.
    pub fn say(&self, state: &str) {
        let new = std::mem::replace(&mut *held(&self.0.state), state.into()) != state;
        // After Windows has started, there is no place for icons at first.
        if new || !self.0.there.load(Ordering::Acquire) {
            self.changed();
        }
    }

    /// The server is closed until its opening time.
    pub fn is_closed(&self, closed: bool) {
        self.0.closed.store(closed, Ordering::Release);
    }

    /// Shows a notification.
    pub fn tell(&self, title: &str, text: &str) {
        let mut news = held(&self.0.news);
        news.push_back((title.into(), text.into()));
        if news.len() > MOST_NEWS {
            news.pop_front();
        }
        drop(news);
        self.changed();
    }

    fn next_news(&self) -> Option<(String, String)> {
        let next = held(&self.0.news).pop_front();
        next
    }

    fn changed(&self) {
        // SAFETY: Windows checks the handle.
        unsafe { PostMessageW(self.0.window.load(Ordering::Acquire) as HWND, CHANGED, 0, 0) };
    }
}

/// The icon. It goes away with this value.
pub struct Tray {
    pub voice: Voice,
    thread: Option<JoinHandle<()>>,
}

impl Tray {
    /// `answer` is called on a thread of its own and may take its time.
    pub fn show(state: &str, answer: impl Fn(Wish, &Voice) + Send + Sync + 'static) -> Option<Tray> {
        let voice = Voice::default();
        *held(&voice.0.state) = state.into();
        let (tx, rx) = mpsc::channel();
        let theirs = voice.clone();
        let thread = std::thread::spawn(move || {
            let window = hidden_window();
            theirs.0.window.store(window as isize, Ordering::Release);
            let _ = tx.send(!window.is_null());
            if !window.is_null() {
                run(window, theirs, Arc::new(answer));
            }
        });
        rx.recv().is_ok_and(|there| there).then_some(Tray { voice, thread: Some(thread) })
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: Windows checks the handle.
        unsafe { PostMessageW(self.voice.0.window.load(Ordering::Acquire) as HWND, WM_CLOSE, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

type Answer = Arc<dyn Fn(Wish, &Voice) + Send + Sync>;

/// What the window's procedure needs.
struct Here {
    voice: Voice,
    answer: Answer,
    /// Windows' taskbar was started again and has forgotten the icon.
    forgotten: u32,
    opened: Cell<Option<Instant>>,
}

thread_local! {
    static HERE: RefCell<Option<Rc<Here>>> = const { RefCell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A window that nobody sees, for the icon's messages. Not a "message-only"
/// one: those are not told when the taskbar starts again.
fn hidden_window() -> HWND {
    let class = wide("BoiiiServerMakerTray");
    // SAFETY: all texts end with a zero and outlive the calls.
    unsafe {
        let program = GetModuleHandleW(std::ptr::null());
        let kind = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: program,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&kind); // fails the second time, which does no harm
        let none = std::ptr::null_mut();
        let name = wide(APP_TITLE);
        CreateWindowExW(
            0,
            class.as_ptr(),
            name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            none,
            none as _,
            program,
            std::ptr::null(),
        )
    }
}

fn run(window: HWND, voice: Voice, answer: Answer) {
    // SAFETY: plain calls for a window of this thread.
    unsafe {
        let forgotten = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        let here = Rc::new(Here { voice, answer, forgotten, opened: Cell::new(None) });
        HERE.set(Some(here.clone()));
        here.refresh(window);
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        HERE.set(None);
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(here) = HERE.with_borrow(|here| here.clone()) else {
        return DefWindowProcW(window, message, w, l);
    };
    match message {
        FROM_ICON => match (l & 0xFFFF) as u32 {
            NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK => here.wish(Wish::Open),
            WM_CONTEXTMENU => {
                // Two numbers that can be negative: a screen to the left.
                let (x, y) = ((w & 0xFFFF) as i16, ((w >> 16) & 0xFFFF) as i16);
                if let Some(wish) = here.menu(window, x.into(), y.into()) {
                    here.wish(wish);
                }
            }
            _ => {}
        },
        CHANGED => here.refresh(window),
        WM_CLOSE => drop(DestroyWindow(window)),
        WM_DESTROY => {
            Shell_NotifyIconW(NIM_DELETE, &here.icon(window));
            PostQuitMessage(0);
        }
        _ if message == here.forgotten => {
            here.voice.0.there.store(false, Ordering::Release);
            here.refresh(window);
        }
        _ => return DefWindowProcW(window, message, w, l),
    }
    0
}

impl Here {
    fn wish(&self, wish: Wish) {
        if wish == Wish::Open {
            let now = Instant::now();
            if self.opened.replace(Some(now)).is_some_and(|last| now - last < DOUBLE) {
                return;
            }
        }
        let (answer, voice) = (self.answer.clone(), self.voice.clone());
        std::thread::spawn(move || {
            if let Err(e) = crate::crash::contained(|| answer(wish, &voice)) {
                voice.tell(APP_TITLE, &e.to_string());
            }
        });
    }

    fn icon(&self, window: HWND) -> NOTIFYICONDATAW {
        // SAFETY: a plain structure, for which zero is a value.
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = window;
        data.uID = 1;
        data
    }

    fn refresh(&self, window: HWND) {
        let there = &self.voice.0.there;
        let mut data = self.icon(window);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = FROM_ICON;
        data.hIcon = window_icon::load(SM_CXSMICON) as _;
        put(&mut data.szTip, &format!("{APP_TITLE}\n{}", held(&self.voice.0.state)));
        // SAFETY: the structure is complete and outlives the calls.
        unsafe {
            if !there.load(Ordering::Acquire) {
                // It can have worked although Windows took too long to say so.
                if Shell_NotifyIconW(NIM_ADD, &data) == 0 && Shell_NotifyIconW(NIM_MODIFY, &data) == 0 {
                    return;
                }
                let mut version = self.icon(window);
                version.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &version);
                there.store(true, Ordering::Release);
            } else if Shell_NotifyIconW(NIM_MODIFY, &data) == 0 {
                there.store(false, Ordering::Release);
                return;
            }
            while let Some((title, text)) = self.voice.next_news() {
                let mut news = self.icon(window);
                news.uFlags = NIF_INFO;
                news.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
                news.hBalloonIcon = window_icon::load(SM_CXICON) as _;
                put(&mut news.szInfoTitle, &title);
                put(&mut news.szInfo, &text);
                Shell_NotifyIconW(NIM_MODIFY, &news);
            }
        }
    }

    fn menu(&self, window: HWND, x: i32, y: i32) -> Option<Wish> {
        // An "&" would underline the next letter.
        let state = wide(&held(&self.voice.0.state).replace('&', "&&"));
        let closed = self.voice.0.closed.load(Ordering::Acquire);
        let entries: &[(Wish, &str)] = if closed { &MENU_WHILE_CLOSED } else { &MENU };
        // SAFETY: the texts outlive the calls, which copy them.
        unsafe {
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, state.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            for (number, (_, text)) in entries.iter().enumerate() {
                AppendMenuW(menu, MF_STRING, number + 1, wide(text).as_ptr());
            }
            SetMenuDefaultItem(menu, 1, 0);
            // Or it would stay open when somebody clicks beside it.
            SetForegroundWindow(window);
            let how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let picked = TrackPopupMenuEx(menu, how, x, y, window, std::ptr::null());
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            entries.get((picked as usize).checked_sub(1)?).map(|(wish, _)| *wish)
        }
    }
}

/// As much of the text as there is room for, and a zero.
fn put<const N: usize>(room: &mut [u16; N], text: &str) {
    let mut used = 0;
    for letter in text.chars() {
        let mut units = [0; 2];
        let units = letter.encode_utf16(&mut units);
        if used + units.len() >= N {
            break;
        }
        room[used..used + units.len()].copy_from_slice(units);
        used += units.len();
    }
    room[used] = 0;
}

/// Somebody has switched off all notifications in Windows' settings.
pub fn notifications_are_off() -> bool {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\PushNotifications");
    key.and_then(|key| key.get_value::<u32, _>("ToastEnabled")).is_ok_and(|on| on == 0)
}

/// The user looks at this window (its `HWND` as a number).
pub fn is_in_front(window: isize) -> bool {
    // SAFETY: only asks for a number.
    window != 0 && unsafe { GetForegroundWindow() as isize } == window
}

/// Shows a window that is minimized or behind others.
pub fn bring_to_front(window: isize) {
    let window = window as HWND;
    // SAFETY: Windows checks the handle.
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindowAsync(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
    }
}

/// Brings the window with exactly this title to the front. False if there is none.
pub fn show_window(title: &str) -> bool {
    // SAFETY: the title ends with a zero and outlives the call.
    let window = unsafe { FindWindowW(std::ptr::null(), wide(title).as_ptr()) };
    if !window.is_null() {
        bring_to_front(window as isize);
    }
    !window.is_null()
}

/// Asks a question in a small window of its own.
pub fn ask(question: &str) -> bool {
    let (title, question) = (wide(APP_TITLE), wide(question));
    let how = MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND | MB_TOPMOST;
    // SAFETY: both texts end with a zero and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), question.as_ptr(), title.as_ptr(), how) == IDYES }
}

/// Puts a text on the clipboard. Another program may hold that for a moment.
pub fn copy(text: &str) -> bool {
    if crate::router::is_trial() {
        return true;
    }
    (0..10).any(|again| {
        if again > 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        try_to_copy(&wide(text))
    })
}

fn try_to_copy(text: &[u16]) -> bool {
    // SAFETY: the memory is as large as the text. It belongs to Windows once
    // the clipboard has taken it.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(text));
        let room = GlobalLock(memory).cast::<u16>();
        let mut done = false;
        if !room.is_null() {
            room.copy_from_nonoverlapping(text.as_ptr(), text.len());
            GlobalUnlock(memory);
            done = !SetClipboardData(TEXT, memory as _).is_null();
        }
        if !done && !memory.is_null() {
            GlobalFree(memory);
        }
        CloseClipboard();
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_and_ends_with_a_zero() {
        let mut room = [7u16; 6];
        put(&mut room, "ab");
        assert_eq!(room[..3], [97, 98, 0]);
        put(&mut room, "abcdefgh");
        assert_eq!(room, [97, 98, 99, 100, 101, 0]);
        // Never half a letter.
        put(&mut room, "abcd\u{1F9DF}");
        assert_eq!(room[..5], [97, 98, 99, 100, 0]);
    }
}
