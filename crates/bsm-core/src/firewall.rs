//! Adds the Windows Firewall rule that lets players reach the server.
//!
//! Changing the firewall needs an administrator, so Windows shows its own
//! "Do you want to allow this app to make changes?" question. Only `netsh`,
//! Windows' own firewall command, runs with those rights; this program never
//! does. Reading the rules needs no rights: see [`crate::netcheck::firewall_for`].

use crate::error::{Error, Result};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};

/// Name of the rule in Windows' firewall list.
pub const RULE_NAME: &str = "Boiii Server Maker";
const PAGE_RULE_NAME: &str = "Boiii Server Maker: page for the phone";
const SW_HIDE: i32 = 0;
const WAIT_MILLISECONDS: u32 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The rule is there now.
    Added,
    /// The user said no to Windows' question.
    Declined,
}

/// The path Windows compares with a rule: the real one, with links resolved.
/// The program itself may not be there yet, before the first setup.
pub fn rule_path(exe: &Path) -> PathBuf {
    let plain = |p: PathBuf| match p.to_string_lossy().strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => Some(PathBuf::from(rest)),
        Some(_) => None,
        None => Some(p.clone()),
    };
    if let Some(real) = std::fs::canonicalize(exe).ok().and_then(plain) {
        return real;
    }
    let folder = exe.parent().and_then(|d| std::fs::canonicalize(d).ok()).and_then(plain);
    match (folder, exe.file_name()) {
        (Some(folder), Some(name)) => folder.join(name),
        _ => exe.to_path_buf(),
    }
}

fn add_arguments(program: &str) -> String {
    format!(
        "advfirewall firewall add rule name=\"{RULE_NAME}\" dir=in action=allow program=\"{program}\" protocol=UDP profile=any enable=yes"
    )
}

/// What runs as administrator: (program inside System32, its arguments).
///
/// A block rule always wins over an allow rule, so when there is one (Windows
/// adds it when its own network question is cancelled), the inbound rules for
/// this one program are replaced. That takes two commands but only one question.
fn command(exe: &Path, replace_block: bool, system32: &Path) -> Result<(PathBuf, String)> {
    let program = exe.display().to_string();
    // Neither can be in a Windows path that exists, but this text runs as administrator.
    if program.contains(['"', '\r', '\n']) {
        return Err(Error::other("The server folder has a name the firewall cannot use."));
    }
    let netsh = system32.join("netsh.exe");
    if !replace_block {
        return Ok((netsh, add_arguments(&program)));
    }
    if program.contains('%') {
        return Err(Error::other("Windows Firewall blocks boiii.exe, and the % in the server folder's name keeps this program from changing that. Remove the block rule in Windows Security > Firewall > Advanced settings > Inbound Rules."));
    }
    let netsh = netsh.display();
    let delete = format!("advfirewall firewall delete rule name=all dir=in program=\"{program}\"");
    let both = format!("/d /s /c \"\"{netsh}\" {delete} & \"{netsh}\" {}\"", add_arguments(&program));
    Ok((system32.join("cmd.exe"), both))
}

/// Lets the page for the phone be reached, by devices in the same network only.
/// Each of these programs may serve it. Waits for the user's answer.
pub fn allow_page(programs: &[PathBuf]) -> Result<Answer> {
    if crate::router::is_trial() {
        return Err(Error::other("This is a trial with a stand-in router, so the firewall stays as it is."));
    }
    let system32 =
        crate::paths::system32().ok_or_else(|| Error::other("The Windows folder was not found."))?;
    let programs: Vec<PathBuf> = programs.iter().map(|program| rule_path(program)).collect();
    ask_for(page_command(&programs, &system32)?)
}

/// A rule of Windows' own question allows more than this, or blocks. So all
/// that name these programs are replaced.
fn page_command(programs: &[PathBuf], system32: &Path) -> Result<(PathBuf, String)> {
    let netsh = system32.join("netsh.exe").display().to_string();
    let mut all = Vec::new();
    for program in programs {
        let program = program.display().to_string();
        // This text runs as administrator, and cmd would read more into these.
        if program.contains(['"', '\r', '\n', '%']) {
            return Err(Error::other("The folder of this program has a name the firewall cannot use."));
        }
        all.push(format!(
            "\"{netsh}\" advfirewall firewall delete rule name=all dir=in program=\"{program}\" & \
             \"{netsh}\" advfirewall firewall add rule name=\"{PAGE_RULE_NAME}\" dir=in action=allow \
             program=\"{program}\" protocol=TCP remoteip=localsubnet profile=any enable=yes"
        ));
    }
    Ok((system32.join("cmd.exe"), format!("/d /s /c \"{}\"", all.join(" & "))))
}

fn ask_for((file, arguments): (PathBuf, String)) -> Result<Answer> {
    match run_as_administrator(&file, &arguments)? {
        None => Ok(Answer::Declined),
        Some(0) => Ok(Answer::Added),
        Some(code) => Err(Error::Other(format!(
            "Windows Firewall did not accept the rule (netsh ended with code {code})."
        ))),
    }
}

/// Lets the server program receive players, on every kind of network. Waits
/// for the user's answer to Windows' administrator question.
pub fn allow(exe: &Path, replace_block: bool) -> Result<Answer> {
    if crate::router::is_trial() {
        return Err(Error::other("This is a trial with a stand-in router, so the firewall stays as it is."));
    }
    let system32 =
        crate::paths::system32().ok_or_else(|| Error::other("The Windows folder was not found."))?;
    ask_for(command(&rule_path(exe), replace_block, &system32)?)
}

/// Runs a program with administrator rights and returns its exit code, or
/// None if the user said no.
fn run_as_administrator(file: &Path, arguments: &str) -> Result<Option<u32>> {
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, arguments) = (wide("runas".as_ref()), wide(file.as_os_str()), wide(arguments.as_ref()));
    unsafe {
        let mut run: SHELLEXECUTEINFOW = std::mem::zeroed();
        run.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        run.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        run.lpVerb = verb.as_ptr();
        run.lpFile = file.as_ptr();
        run.lpParameters = arguments.as_ptr();
        run.nShow = SW_HIDE;
        if ShellExecuteExW(&mut run) == 0 {
            return match GetLastError() {
                ERROR_CANCELLED => Ok(None),
                code => Err(std::io::Error::from_raw_os_error(code as i32).into()),
            };
        }
        if run.hProcess.is_null() {
            return Err(Error::other("Windows did not start the firewall command."));
        }
        let finished = WaitForSingleObject(run.hProcess, WAIT_MILLISECONDS) == WAIT_OBJECT_0;
        let mut code = 0u32;
        let read = GetExitCodeProcess(run.hProcess, &mut code) != 0;
        CloseHandle(run.hProcess);
        if finished && read {
            Ok(Some(code))
        } else {
            Err(Error::other("The firewall command did not finish."))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_name_only_this_program() {
        let system32 = Path::new(r"C:\Windows\System32");
        let exe = Path::new(r"D:\My & Games\UnrankedServer\boiii.exe");
        let (file, arguments) = command(exe, false, system32).unwrap();
        assert_eq!(file, system32.join("netsh.exe"));
        assert_eq!(
            arguments,
            r#"advfirewall firewall add rule name="Boiii Server Maker" dir=in action=allow program="D:\My & Games\UnrankedServer\boiii.exe" protocol=UDP profile=any enable=yes"#
        );

        let (file, both) = command(exe, true, system32).unwrap();
        assert_eq!(file, system32.join("cmd.exe"));
        let delete = r#"delete rule name=all dir=in program="D:\My & Games\UnrankedServer\boiii.exe" & "#;
        assert!(both.contains(delete), "{both}");
        assert!(both.ends_with(&format!("{arguments}\"")), "the allow rule comes last: {both}");

        // Nothing in the path can end the quoted text or be expanded by cmd.
        assert!(command(Path::new("C:\\a\" & calc & \"\\boiii.exe"), false, system32).is_err());
        assert!(command(Path::new(r"C:\%TEMP%\boiii.exe"), true, system32).is_err());
        assert!(command(Path::new(r"C:\100%\boiii.exe"), false, system32).is_ok());
    }

    #[test]
    fn the_page_is_for_the_home_network_only() {
        let programs = [r"D:\My & Games\BoiiiServerMaker.exe", r"D:\My & Games\bsm.exe"].map(PathBuf::from);
        let (file, all) = page_command(&programs, Path::new(r"C:\Windows\System32")).unwrap();
        assert_eq!(file, Path::new(r"C:\Windows\System32\cmd.exe"));
        assert_eq!(all.matches("remoteip=localsubnet").count(), 2, "{all}");
        assert_eq!(all.matches("action=allow").count(), 2, "{all}");
        assert_eq!(all.matches("delete rule name=all dir=in program=").count(), 2, "{all}");
        assert!(all.contains(r#"program="D:\My & Games\bsm.exe" protocol=TCP"#), "{all}");
        for bad in [r"C:\%TEMP%\bsm.exe", "C:\\a\" & calc & \"\\bsm.exe"] {
            assert!(page_command(&[bad.into()], Path::new(r"C:\Windows\System32")).is_err(), "{bad}");
        }
    }

    #[test]
    fn rules_use_the_real_path() {
        let tmp = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(tmp.path()).unwrap().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = tmp.path().join("link");
        crate::fsutil::make_junction(&real, &link).unwrap();

        // Before setup the program is not there yet; afterwards it is.
        let before = rule_path(&link.join("boiii.exe"));
        std::fs::write(real.join("boiii.exe"), b"x").unwrap();
        let after = rule_path(&link.join("boiii.exe"));
        assert_eq!(before, after);
        assert!(!after.to_string_lossy().starts_with(r"\\?\"), "{}", after.display());
        assert!(after.ends_with(r"real\boiii.exe"), "{}", after.display());

        let missing = Path::new(r"Q:\nowhere\boiii.exe");
        assert_eq!(rule_path(missing), missing);
    }
}
