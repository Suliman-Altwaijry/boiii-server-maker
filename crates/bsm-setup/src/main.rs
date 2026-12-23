//! The installer. The files to install are a zip archive appended to this
//! program by `cargo xtask package` (see `bsm_core::payload`).
//!
//! Per-user install: no administrator rights, nothing written outside the
//! chosen folder, the user's Start Menu/Desktop and the user's own
//! "Apps & features" entry. The same program, copied as `uninstall.exe`,
//! removes exactly what it installed.
//!
//! Silent use:  BoiiiServerMakerSetup.exe --silent [--dir DIR] [--no-start-menu] [--desktop] [--launch]
//!              uninstall.exe --uninstall --silent
//!
//! An update goes to where the program is, with the shortcuts it has. The
//! window can also move it to another folder.
#![windows_subsystem = "windows"]

extern crate native_windows_gui as nwg;

use bsm_core::install::{self, Copy, Installed};
use bsm_core::proc::ProcInfo;
use bsm_core::server::{self, Env, State};
use bsm_core::settings::Settings;
use bsm_core::{autostart, background, paths, public, servers, update, window_icon};
use bsm_core::{APP_NAME, APP_TITLE, VERSION};
use std::cell::RefCell;
use std::fs;
use std::io::{Cursor, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use std::time::Duration;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const MAIN_EXE: &str = "BoiiiServerMaker.exe";
const CLASSIC_EXE: &str = "BoiiiServerMakerClassic.exe";
const UNINSTALLER: &str = "uninstall.exe";
/// How long an open window gets to close.
const CLOSING: Duration = Duration::from_secs(6);
/// How long Windows can hold on to the file of a program that was closed.
const LETTING_GO: Duration = Duration::from_secs(10);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
struct Options {
    dir: PathBuf,
    start_menu: bool,
    desktop: bool,
    launch: bool,
    /// The copy in another folder that this one takes the place of.
    moved_from: Option<Copy>,
}

/// The user's part of the registry.
fn user() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

/// What an update is told that somebody does not say otherwise: the folder
/// and the shortcuts stay as they are.
fn usual(there: Option<&Copy>) -> Options {
    let has = |link: Option<PathBuf>| {
        link.is_some_and(|l| there.is_some_and(|c| c.installed.shortcuts.contains(&l)) && l.is_file())
    };
    Options {
        dir: there.map_or_else(default_dir, |c| c.dir.clone()),
        start_menu: there.is_none() || has(start_menu_link()),
        desktop: has(desktop_link()),
        launch: true,
        moved_from: None,
    }
}

/// What installing does on this PC, and the button for it.
fn purpose(there: Option<&str>) -> (String, &'static str) {
    let stays = "Your settings stay, and a server that is running goes on.";
    match there {
        None => (format!("This installs {APP_TITLE} for your Windows account only. No administrator rights are needed."), "Install"),
        Some(old) if update::is_newer(VERSION, old) => {
            (format!("This updates {APP_TITLE} from version {old} to {VERSION}. {stays}"), "Update")
        }
        Some(new) if update::is_newer(new, VERSION) => {
            (format!("This is an older version, {VERSION}: {new} is on this PC now. {stays}"), "Go back")
        }
        Some(_) => (format!("Version {VERSION} is on this PC already. This installs it again. {stays}"), "Install again"),
    }
}

/// For when a program of the old version did not close.
fn still_open(moved_from: Option<&Copy>) -> String {
    match moved_from {
        None => "\r\n\r\nThe old version is still open. Close it, then open the new one.".into(),
        Some(old) => format!(
            "\r\n\r\nThe old version is still open, so it is still in {}. Close it, then run uninstall.exe in that folder.",
            old.dir.display()
        ),
    }
}

fn default_dir() -> PathBuf {
    paths::local_app_data().join("Programs").join(APP_NAME)
}

fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    unsafe {
        let mut ptr: *mut u16 = std::ptr::null_mut();
        let hr = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut ptr);
        if hr != 0 || ptr.is_null() {
            return None;
        }
        let mut len = 0;
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let path = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        CoTaskMemFree(ptr as *const _);
        Some(PathBuf::from(path))
    }
}

fn start_menu_link() -> Option<PathBuf> {
    known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Programs)
        .map(|p| p.join(format!("{APP_TITLE}.lnk")))
}

fn desktop_link() -> Option<PathBuf> {
    known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Desktop).map(|p| p.join(format!("{APP_TITLE}.lnk")))
}

fn make_shortcut(target: &Path, link: &Path) -> Result<(), String> {
    let mut sl = mslnk::ShellLink::new(target).map_err(|e| format!("shortcut: {e:?}"))?;
    sl.set_working_dir(target.parent().map(|p| p.to_string_lossy().to_string()));
    sl.set_name(Some(APP_TITLE.to_string()));
    sl.create_lnk(link).map_err(|e| format!("shortcut {}: {e:?}", link.display()))
}

/// Returns false if a program of the old version is still open.
fn install(opts: &Options) -> Result<bool, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let payload = bsm_core::payload::read_payload(&me)
        .map_err(|e| e.to_string())?
        .ok_or("This installer file is incomplete (no program files inside). Download it again.")?;
    let dir = &opts.dir;
    if dir.as_os_str().is_empty() || !dir.is_absolute() {
        return Err("Choose a full folder path, for example a folder on your desktop or in Documents.".into());
    }
    let mut before = Installed::load(dir).unwrap_or_default();
    let mut open = before.open_programs(dir);
    if let Some(old) = &opts.moved_from {
        open.extend(old.installed.open_programs(&old.dir));
        before.shortcuts.extend(old.installed.shortcuts.iter().cloned());
    }
    let files = install::replace_files(Cursor::new(payload), dir)
        .map_err(|e| format!("{e}\r\n\r\nNothing was changed. Close {APP_TITLE} and try again."))?;
    for gone in before.files.iter().filter(|f| !files.contains(f)) {
        let _ = fs::remove_file(dir.join(gone));
    }

    let uninstaller = dir.join(UNINSTALLER);
    if paths::norm(&me) != paths::norm(&uninstaller) {
        bsm_core::fsutil::copy_file(&me, &uninstaller, &mut |_| {}).map_err(|e| e.to_string())?;
    }

    let target = dir.join(MAIN_EXE);
    let mut links = Vec::new();
    for (wanted, link) in [(opts.start_menu, start_menu_link()), (opts.desktop, desktop_link())] {
        let Some(link) = link else { continue };
        if wanted {
            // One that cannot be created is not worth failing the install.
            links.extend(make_shortcut(&target, &link).is_ok().then_some(link));
        } else if before.shortcuts.contains(&link) {
            let _ = fs::remove_file(link);
        }
    }
    // Any other from before stays on the list, so that it is removed one day.
    links.extend(before.shortcuts.into_iter().filter(|l| l.is_file()));
    links.sort();
    links.dedup();
    let installed = Installed { files, shortcuts: links };
    installed.save(dir).map_err(|e| e.to_string())?;

    // Entry in Settings > Apps for this user.
    let size_kb: u64 =
        installed.files.iter().filter_map(|f| fs::metadata(dir.join(f)).ok()).map(|m| m.len()).sum::<u64>()
            / 1024;
    if let Ok((key, _)) = user().create_subkey(install::APPS_ENTRY) {
        let q = |p: &Path| format!("\"{}\"", p.display());
        let _ = key.set_value("DisplayName", &APP_TITLE);
        let _ = key.set_value("DisplayVersion", &VERSION);
        let _ = key.set_value("Publisher", &"Boiii Server Maker");
        let _ = key.set_value("InstallLocation", &dir.display().to_string());
        let _ = key.set_value("DisplayIcon", &target.display().to_string());
        let _ = key.set_value("UninstallString", &format!("{} --uninstall", q(&uninstaller)));
        let _ = key.set_value("QuietUninstallString", &format!("{} --uninstall --silent", q(&uninstaller)));
        let _ = key.set_value("NoModify", &1u32);
        let _ = key.set_value("NoRepair", &1u32);
        let _ = key.set_value("EstimatedSize", &(size_kb as u32));
    }

    show_new_icons();

    // Windows of the old version are closed and opened again as the new one.
    let first = paths::first_data_dir();
    let all = servers::data_dirs(&first);
    let unseen: Vec<&PathBuf> = all.iter().filter(|dir| background::is_on(dir)).collect();
    let has_window = |dir: &&PathBuf| background::is_looked_after(dir) && !background::is_on(dir);
    let mut windows: Vec<&PathBuf> = all.iter().filter(has_window).collect();
    let still_open = install::close(&open, &all, CLOSING);
    // One that is still open keeps its file until the next update.
    let patience = if still_open.is_empty() { LETTING_GO } else { Duration::ZERO };
    install::remove_replaced(dir, patience);
    if let Some(old) = &opts.moved_from {
        let old_exe = old.dir.join(MAIN_EXE);
        autostart::move_all(&old_exe, &target);
        if still_open.is_empty() {
            clear(old);
        }
    }
    let was = |list: &[ProcInfo], exe: &str| {
        list.iter().any(|p| p.exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case(exe)))
    };
    let mut again: Vec<&str> =
        [MAIN_EXE, CLASSIC_EXE].into_iter().filter(|w| was(&open, w) && !was(&still_open, w)).collect();
    if again.is_empty() && opts.launch && still_open.is_empty() {
        again.push(MAIN_EXE);
    }
    // One that is there still is no window, but `bsm watch` in a terminal.
    windows.retain(|data| !background::is_looked_after(data));
    if again.is_empty() {
        windows.clear();
    } else if windows.is_empty() {
        windows.push(&first);
    }
    // Which server the classic window was for is not known when both were open.
    again.truncate(if windows.len() > 1 { 1 } else { 2 });
    // A window looks after a running server. Without one, that goes on unseen.
    for data in unseen.into_iter().filter(|data| !windows.contains(data)) {
        if !background::is_looked_after(data) {
            let _ = background::start(dir, data);
        }
    }
    for data in windows {
        for exe in &again {
            let mut window = std::process::Command::new(dir.join(exe));
            window.env(servers::VARIABLE, servers::name_of(data).unwrap_or_default());
            window.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            let _ = window.spawn();
        }
    }
    Ok(still_open.is_empty())
}

/// Explorer remembers the picture of every program and shortcut, and would show
/// that of the old version until the next sign-in.
fn show_new_icons() {
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    // SAFETY: this event takes no items, so nothing is read from the pointers.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
}

/// Clears the folder that the program was in before it was moved. What the
/// setup program did not put there stays, and so does the folder then.
fn clear(old: &Copy) {
    install::remove_replaced(&old.dir, LETTING_GO);
    let mut files: Vec<PathBuf> = old.installed.files.iter().map(|f| old.dir.join(f)).collect();
    files.push(old.dir.join(UNINSTALLER));
    if install::remove(files, LETTING_GO).is_empty() {
        let _ = fs::remove_file(Installed::list(&old.dir));
        let _ = fs::remove_dir(&old.dir);
    }
}

/// A server without this program would run on unseen, with the router's port
/// open to it.
fn stop_server(data: &Path) {
    let env = Env::new(Settings::load(data), data.to_path_buf(), Vec::new());
    if server::status(&env).state != State::Stopped || public::current(&env).is_some() {
        let _ = public::stop(&env, &silent_log);
    }
}

/// Removes what [`install`] put into `dir`. The user's server folder and
/// settings (in the data folder) are left alone.
fn uninstall(dir: &Path) -> Result<(), String> {
    let list = Installed::list(dir);
    let installed = Installed::load(dir).ok_or_else(|| {
        format!(
            "{} is not a {APP_TITLE} install folder ({} is missing). Nothing was removed.",
            dir.display(),
            list.display()
        )
    })?;
    let all = servers::data_dirs(&paths::first_data_dir());
    let still_open = install::close(&installed.open_programs(dir), &all, CLOSING);
    if let Some(program) = still_open.first() {
        return Err(format!(
            "{} is still open (process {}). Nothing was removed. Close it and try again.",
            program.exe.file_name().unwrap_or_default().to_string_lossy(),
            program.pid
        ));
    }
    // Another copy was installed since: the server, the entry in Settings and
    // the shortcuts that it has too are its own now.
    let other = Copy::find(&user()).filter(|copy| !copy.is_in(dir));
    if other.is_none() {
        for data in &all {
            stop_server(data);
            server::remove_output_helper(data);
        }
        bsm_core::plain_path::remove_links();
    }
    install::remove_replaced(dir, LETTING_GO);
    let failed = install::remove(installed.files.iter().map(|f| dir.join(f)).collect(), LETTING_GO);
    let is_others = |link: &PathBuf| other.as_ref().is_some_and(|o| o.installed.shortcuts.contains(link));
    for link in installed.shortcuts.iter().filter(|link| !is_others(link)) {
        let _ = fs::remove_file(link);
    }
    if !failed.is_empty() {
        return Err(format!(
            "Could not remove:\r\n{}\r\n\r\nClose {APP_TITLE} and try again.",
            failed.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join("\r\n")
        ));
    }
    if other.is_none() {
        let _ = user().delete_subkey_all(install::APPS_ENTRY);
    }
    autostart::forget_all(&dir.join(MAIN_EXE));

    // This program cannot delete itself while running: a short delayed
    // command removes it, the list and then the folder if it is empty.
    let cmd = std::env::var_os("ComSpec").map(PathBuf::from).unwrap_or_else(|| "cmd.exe".into());
    let line = format!(
        "/c \"ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" \"{}\" & rmdir \"{}\"\"",
        dir.join(UNINSTALLER).display(),
        list.display(),
        dir.display()
    );
    let _ = std::process::Command::new(cmd)
        .raw_arg(line)
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    Ok(())
}

fn silent_log(text: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(install::silent_log()) {
        let _ = writeln!(f, "{text}");
    }
}

#[derive(Default)]
struct Ui {
    window: nwg::Window,
    labels: Vec<nwg::Label>,
    dir: nwg::TextInput,
    browse: nwg::Button,
    start_menu: nwg::CheckBox,
    desktop: nwg::CheckBox,
    launch: nwg::CheckBox,
    install: nwg::Button,
    cancel: nwg::Button,
    dialog: nwg::FileDialog,
    done: RefCell<bool>,
}

fn checked(c: &nwg::CheckBox) -> bool {
    c.check_state() == nwg::CheckBoxState::Checked
}

fn install_window(defaults: Options, there: Option<Copy>) -> Result<(), nwg::NwgError> {
    let (purpose, button) = purpose(there.as_ref().map(|c| c.version.as_str()));
    let mut ui = Ui::default();
    nwg::Window::builder()
        .size((580, 286))
        .position((300, 200))
        .title(&format!("{APP_TITLE} {VERSION} Setup"))
        .flags(nwg::WindowFlags::WINDOW | nwg::WindowFlags::VISIBLE)
        .build(&mut ui.window)?;
    if let Some(window) = ui.window.handle.hwnd() {
        window_icon::set(window as isize);
    }
    nwg::FileDialog::builder()
        .title("Install folder")
        .action(nwg::FileDialogAction::OpenDirectory)
        .build(&mut ui.dialog)?;
    let w = &ui.window;
    let mut labels = Vec::new();
    for (text, y, h) in [
        (purpose.as_str(), 12, 40),
        ("It contains no game files. Black Ops III, the dedicated server files and the BOIII client are found or fetched on this PC by the tool itself.", 52, 40),
        ("Install to:", 104, 20),
    ] {
        let mut l = nwg::Label::default();
        nwg::Label::builder().text(text).position((12, y)).size((556, h)).parent(w).build(&mut l)?;
        labels.push(l);
    }
    nwg::TextInput::builder()
        .text(&defaults.dir.display().to_string())
        .position((12, 126))
        .size((456, 24))
        .parent(w)
        .build(&mut ui.dir)?;
    nwg::Button::builder()
        .text("Browse...")
        .position((476, 124))
        .size((92, 28))
        .parent(w)
        .build(&mut ui.browse)?;
    let on = |b: bool| if b { nwg::CheckBoxState::Checked } else { nwg::CheckBoxState::Unchecked };
    nwg::CheckBox::builder()
        .text("Start Menu shortcut")
        .check_state(on(defaults.start_menu))
        .position((12, 162))
        .size((250, 22))
        .parent(w)
        .build(&mut ui.start_menu)?;
    nwg::CheckBox::builder()
        .text("Desktop shortcut")
        .check_state(on(defaults.desktop))
        .position((12, 186))
        .size((250, 22))
        .parent(w)
        .build(&mut ui.desktop)?;
    nwg::CheckBox::builder()
        .text("Start Boiii Server Maker when finished")
        .check_state(on(defaults.launch))
        .position((12, 210))
        .size((320, 22))
        .parent(w)
        .build(&mut ui.launch)?;
    nwg::Button::builder()
        .text(button)
        .position((366, 244))
        .size((96, 30))
        .parent(w)
        .build(&mut ui.install)?;
    nwg::Button::builder()
        .text("Cancel")
        .position((472, 244))
        .size((96, 30))
        .parent(w)
        .build(&mut ui.cancel)?;
    ui.labels = labels;

    let ui = Rc::new(ui);
    let h = ui.clone();
    let handler = nwg::full_bind_event_handler(&ui.window.handle, move |event, _data, handle| match event {
        nwg::Event::OnWindowClose if handle == h.window.handle => nwg::stop_thread_dispatch(),
        nwg::Event::OnButtonClick if handle == h.cancel.handle => nwg::stop_thread_dispatch(),
        nwg::Event::OnButtonClick if handle == h.browse.handle => {
            if h.dialog.run(Some(&h.window)) {
                if let Ok(picked) = h.dialog.get_selected_item() {
                    let mut p = PathBuf::from(picked);
                    // Install into a folder of its own, not loose into e.g. Documents.
                    if p.file_name().map(|n| n != APP_NAME).unwrap_or(true) {
                        p = p.join(APP_NAME);
                    }
                    h.dir.set_text(&p.display().to_string());
                }
            }
        }
        nwg::Event::OnButtonClick if handle == h.install.handle => {
            if *h.done.borrow() {
                return;
            }
            let dir = PathBuf::from(h.dir.text().trim());
            let opts = Options {
                moved_from: there.clone().filter(|copy| !copy.is_in(&dir)),
                dir,
                start_menu: checked(&h.start_menu),
                desktop: checked(&h.desktop),
                launch: checked(&h.launch),
            };
            let is_open = |dir: &Path| Installed::load(dir).is_some_and(|i| !i.open_programs(dir).is_empty());
            let open = is_open(&opts.dir) || opts.moved_from.as_ref().is_some_and(|c| is_open(&c.dir));
            let mut news = Vec::new();
            if let Some(old) = &opts.moved_from {
                news.push(format!(
                    "{APP_TITLE} is in {} now. Setup moves it to {}. Your settings stay as they are.",
                    old.dir.display(),
                    opts.dir.display()
                ));
            }
            if open {
                news.push(format!("{APP_TITLE} is open. Setup closes it and opens the new version."));
                news.push("A server that is running keeps running.".into());
            }
            let question = nwg::MessageParams {
                title: APP_TITLE,
                content: &news.join("\r\n\r\n"),
                buttons: nwg::MessageButtons::OkCancel,
                icons: nwg::MessageIcons::Info,
            };
            if !news.is_empty() && nwg::modal_message(&h.window, &question) != nwg::MessageChoice::Ok {
                return;
            }
            // This can take some seconds, and the window does not answer meanwhile.
            h.install.set_enabled(false);
            h.install.set_text("Please wait...");
            let result = install(&opts);
            h.install.set_text(button);
            h.install.set_enabled(true);
            match result {
                Ok(all_new) => {
                    *h.done.borrow_mut() = true;
                    nwg::modal_info_message(
                        &h.window,
                        APP_TITLE,
                        &format!("Installed to {}.{}\r\n\r\nTo remove it later: Windows Settings > Apps, or run uninstall.exe in that folder.", opts.dir.display(), if all_new { String::new() } else { still_open(opts.moved_from.as_ref()) }),
                    );
                    nwg::stop_thread_dispatch();
                }
                Err(e) => {
                    nwg::modal_error_message(&h.window, APP_TITLE, &e);
                }
            }
        }
        _ => {}
    });
    nwg::dispatch_thread_events();
    nwg::unbind_event_handler(&handler);
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |names: &[&str]| args.iter().any(|a| names.iter().any(|n| a.eq_ignore_ascii_case(n)));
    let value = |name: &str| {
        args.iter().position(|a| a.eq_ignore_ascii_case(name)).and_then(|i| args.get(i + 1)).cloned()
    };
    let silent = has(&["--silent", "/S", "/silent", "/quiet"]);
    let me = std::env::current_exe().unwrap_or_default();
    let is_uninstaller = me.file_name().map(|n| n.eq_ignore_ascii_case(UNINSTALLER)).unwrap_or(false);
    let uninstall_mode = has(&["--uninstall", "/uninstall"]) || (is_uninstaller && !has(&["--install"]));

    if silent {
        let result = if uninstall_mode {
            uninstall(&paths::exe_dir()).map(|()| true)
        } else {
            // Never moves: whoever names another folder here may want both.
            let there = Copy::find(&user())
                .filter(|copy| value("--dir").is_none_or(|dir| copy.is_in(Path::new(&dir))));
            let usual = usual(there.as_ref());
            install(&Options {
                dir: value("--dir").map_or(usual.dir, PathBuf::from),
                start_menu: usual.start_menu && !has(&["--no-start-menu"]),
                desktop: usual.desktop || has(&["--desktop"]),
                launch: has(&["--launch"]),
                moved_from: None,
            })
        };
        match result {
            Ok(all_new) => {
                silent_log(match (uninstall_mode, all_new) {
                    (true, _) => "uninstall: ok",
                    (false, true) => "install: ok",
                    (false, false) => "install: ok (the old version is still open)",
                });
                std::process::exit(0)
            }
            Err(e) => {
                silent_log(&format!("error: {e}"));
                std::process::exit(1)
            }
        }
    }

    if nwg::init().is_err() {
        std::process::exit(1);
    }
    let mut font = nwg::Font::default();
    if nwg::Font::builder().family("Segoe UI").size(16).build(&mut font).is_ok() {
        nwg::Font::set_global_default(Some(font));
    }

    if uninstall_mode {
        let params = nwg::MessageParams {
            title: APP_TITLE,
            content: &format!(
                "Remove {APP_TITLE} from this PC?\r\n\r\nYour server folder, settings and logs in\r\n{}\r\nare kept. Delete that folder yourself if you no longer want them.\r\n\r\nA server that is running is stopped.",
                paths::local_app_data().join(APP_NAME).display()
            ),
            buttons: nwg::MessageButtons::YesNo,
            icons: nwg::MessageIcons::Question,
        };
        if nwg::message(&params) != nwg::MessageChoice::Yes {
            return;
        }
        match uninstall(&paths::exe_dir()) {
            Ok(()) => {
                nwg::simple_message(APP_TITLE, &format!("{APP_TITLE} was removed."));
            }
            Err(e) => {
                nwg::error_message(APP_TITLE, &e);
                std::process::exit(1);
            }
        }
        return;
    }

    let there = Copy::find(&user());
    let mut defaults = usual(there.as_ref());
    if let Some(dir) = value("--dir") {
        defaults.dir = dir.into();
    }
    if let Err(e) = install_window(defaults, there) {
        nwg::error_message(APP_TITLE, &format!("Could not show the setup window: {e}"));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_says_what_it_does() {
        assert_eq!(purpose(None).1, "Install");
        let (text, button) = purpose(Some("0.1.0"));
        assert_eq!(button, "Update");
        assert!(text.contains(&format!("from version 0.1.0 to {VERSION}")), "{text}");
        assert_eq!(purpose(Some(VERSION)).1, "Install again");
        assert_eq!(purpose(Some("999.0.0")).1, "Go back");
        assert_eq!(purpose(Some("")).1, "Install again", "an entry without a version");
    }
}
