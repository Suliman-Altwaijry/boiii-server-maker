//! What the server says. Without a window, BOIII writes to a hidden console of
//! its own, and nothing to the output it was started with. So a helper, a copy
//! of `bsm.exe`, stays with the server, reads that console and keeps the text
//! in the log. It works with this program closed too, and it still has the
//! last words of a server that crashed.

use super::*;
use std::os::windows::io::AsRawHandle;
use std::process::Child;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Console::{
    AttachConsole, FillConsoleOutputCharacterW, FreeConsole, GetConsoleScreenBufferInfo,
    ReadConsoleOutputCharacterW, SetConsoleCtrlHandler, SetConsoleCursorPosition, SetConsoleOutputCP,
    SetConsoleScreenBufferSize, CONSOLE_SCREEN_BUFFER_INFO, COORD,
};

/// First argument of the helper. Then: process id and creation time of the
/// server, and the log.
const ASKED: &str = "--keep-server-output";
/// Its name in the data folder. Run from the program's own folder, it would be
/// in the way of an update.
const HELPER: &str = "server-output.exe";
const DETACHED_PROCESS: u32 = 0x0000_0008;
const UTF8: u32 = 65001;

/// Room in the console: a line that is longer goes on in the next row, and
/// rows that are not read in time are lost.
const WIDTH: i16 = 300;
const ROWS: i16 = 9000;
/// From here on the console is used from the top again.
const NEARLY_FULL: i16 = ROWS / 2;
const OFTEN: Duration = Duration::from_millis(100);
/// When there was something new.
const SOON: Duration = Duration::from_millis(20);
/// How long a new process may take to open its console.
const OPENING: Duration = Duration::from_secs(10);
/// For the start of every program of this project: such a call is meant for the
/// helper, and does not come back.
pub fn keep_output_if_asked() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|first| first != ASKED) {
        return;
    }
    let mut number = || args.next()?.to_string_lossy().parse::<u64>().ok();
    if let (Some(pid), Some(created), Some(log)) = (number(), number(), args.next()) {
        keep(pid as u32, created, Path::new(&log));
    }
    std::process::exit(0);
}

/// Starts the helper for a server that was just started.
pub(super) fn keep_output(env: &Env, server: &Child, log: &Path) -> Result<Child> {
    let created = proc::info(server.id()).map_or(0, |p| p.created);
    let helper = helper(&env.data_dir)?;
    let child = std::process::Command::new(&helper)
        .args([ASKED, &server.id().to_string(), &created.to_string()])
        .arg(log)
        .current_dir(&env.data_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn();
    io_ctx(child, "start", &helper)
}

/// The copy in the data folder, made anew after an update.
fn helper(data_dir: &Path) -> Result<PathBuf> {
    let small = crate::paths::exe_dir().join("bsm.exe");
    let from = if small.is_file() { small } else { std::env::current_exe()? };
    let to = data_dir.join(HELPER);
    let version = |path: &Path| fs::metadata(path).and_then(|m| Ok((m.len(), m.modified()?))).ok();
    if version(&to) != version(&from) {
        let copied = fsutil::copy_file(&from, &to, &mut |_| {});
        // One that is still in use does its work as well.
        copied.or_else(|e| if to.is_file() { Ok(()) } else { Err(e) })?;
    }
    Ok(to)
}

/// Nothing is left of it after an uninstall.
pub fn remove_output_helper(data_dir: &Path) {
    let _ = crate::install::remove(vec![data_dir.join(HELPER)], Duration::from_secs(5));
}

/// The work of the helper, until the server is gone.
fn keep(pid: u32, created: u64, log: &Path) {
    let Some(server) = proc::Watched::open(pid, created) else { return };
    let started = Instant::now();
    // SAFETY: plain calls without memory of ours.
    unsafe { FreeConsole() };
    while unsafe { AttachConsole(pid) } == 0 {
        if server.ends_within(Duration::from_millis(50)) || started.elapsed() > OPENING {
            return;
        }
    }
    unsafe {
        SetConsoleCtrlHandler(None, 1); // Ctrl+C is not for us
        SetConsoleOutputCP(UTF8);
    }
    let Ok(mut screen) = Screen::open() else { return };
    let mut pause = SOON;
    loop {
        let over = server.ends_within(pause);
        let lines = screen.new_lines(over);
        pause = if lines.is_empty() { OFTEN } else { SOON };
        if !lines.is_empty() {
            // On a full drive these lines are lost; the next ones may fit.
            let _ = append(log, &lines);
        }
        if over {
            return;
        }
    }
}

fn append(log: &Path, lines: &[String]) -> std::io::Result<()> {
    if fs::metadata(log).is_ok_and(|m| m.len() > BIG_LOG) {
        let _ = fsutil::keep_end(log, BIG_LOG / 10);
    }
    let mut file = fs::File::options().create(true).append(true).open(log)?;
    file.write_all((lines.join("\r\n") + "\r\n").as_bytes())
}

/// The console this process is attached to.
struct Screen {
    file: fs::File,
    /// First row that was not read yet.
    next: i16,
    /// The start of a line that goes on in the next row.
    unfinished: String,
}

impl Screen {
    fn open() -> std::io::Result<Screen> {
        let file = fs::File::options().read(true).write(true).open("CONOUT$")?;
        let screen = Screen { file, next: 0, unfinished: String::new() };
        // SAFETY: the handle is open for as long as `screen` is there.
        unsafe { SetConsoleScreenBufferSize(screen.handle(), COORD { X: WIDTH, Y: ROWS }) };
        Ok(screen)
    }

    fn handle(&self) -> HANDLE {
        self.file.as_raw_handle() as HANDLE
    }

    /// Its size, and where the next text goes.
    fn state(&self) -> Option<(COORD, COORD)> {
        // SAFETY: plain numbers, for which zero is a value.
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetConsoleScreenBufferInfo(self.handle(), &mut info) };
        (ok != 0).then_some((info.dwSize, info.dwCursorPosition))
    }

    fn row(&self, y: i16, width: i16) -> String {
        let mut text = vec![0u16; width.max(0) as usize];
        let mut read = 0;
        // SAFETY: `text` has room for as many characters as are asked for.
        unsafe {
            let at = COORD { X: 0, Y: y };
            ReadConsoleOutputCharacterW(self.handle(), text.as_mut_ptr(), text.len() as u32, at, &mut read);
        }
        String::from_utf16_lossy(&text[..(read as usize).min(text.len())])
    }

    fn clear(&self, from: i16, rows: i16, width: i16) {
        let count = rows.max(0) as u32 * width.max(0) as u32;
        let mut done = 0;
        // SAFETY: only the console's own memory is written.
        unsafe {
            let at = COORD { X: 0, Y: from };
            FillConsoleOutputCharacterW(self.handle(), u16::from(b' '), count, at, &mut done);
        }
    }

    /// Whole lines written since the last look; `all`: also what has no end yet.
    fn new_lines(&mut self, all: bool) -> Vec<String> {
        let mut lines = Vec::new();
        let Some((size, cursor)) = self.state() else { return lines };
        if cursor.Y < self.next {
            self.next = 0; // the server cleared it
        }
        self.read_up_to(cursor.Y, size.X, &mut lines);
        // Not in the middle of a line, unless there is no more room.
        if cursor.Y >= NEARLY_FULL && (cursor.X == 0 || cursor.Y >= size.Y - 1) {
            if cursor.Y >= size.Y - 1 {
                lines.push("(more lines than could be read: some are missing here)".into());
            }
            self.start_over(cursor.Y, size, &mut lines);
        }
        if all {
            if let Some((size, cursor)) = self.state() {
                let begun = i16::from(cursor.X > 0);
                self.read_up_to(cursor.Y.saturating_add(begun).min(size.Y), size.X, &mut lines);
            }
            if !self.unfinished.is_empty() {
                lines.push(std::mem::take(&mut self.unfinished));
            }
        }
        lines
    }

    fn read_up_to(&mut self, end: i16, width: i16, lines: &mut Vec<String>) {
        for y in self.next..end {
            add_row(&self.row(y, width), &mut self.unfinished, lines);
        }
        self.next = self.next.max(end);
    }

    /// Uses the console from the top again. The server may write meanwhile:
    /// that stands below what was read, and is taken from there.
    fn start_over(&mut self, read: i16, size: COORD, lines: &mut Vec<String>) {
        self.clear(0, read, size.X);
        // SAFETY: a plain call without memory of ours.
        unsafe { SetConsoleCursorPosition(self.handle(), COORD { X: 0, Y: 0 }) };
        let mut below = read;
        while below < size.Y {
            let row = self.row(below, size.X);
            if row.trim_end().is_empty() {
                break;
            }
            add_row(&row, &mut self.unfinished, lines);
            below += 1;
        }
        self.clear(read, below - read, size.X);
        self.next = 0;
    }
}

/// A row that is full to its last place goes on in the next one.
fn add_row(row: &str, unfinished: &mut String, lines: &mut Vec<String>) {
    let text = row.trim_end();
    unfinished.push_str(text);
    if text.len() < row.len() || row.is_empty() {
        lines.push(std::mem::take(unfinished));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_put_together_again() {
        let (mut unfinished, mut lines) = (String::new(), Vec::new());
        for row in ["one   ", "", "a long", "er lin", "e     ", "      ", "é     "] {
            add_row(row, &mut unfinished, &mut lines);
        }
        assert_eq!(lines, ["one", "", "a longer line", "", "é"]);
        assert!(unfinished.is_empty());
    }

    const LOG: &str = "BSM_TEST_OUTPUT_LOG";

    /// Not a test: the helper's side of the next one, in a process of its own.
    #[test]
    fn helper_of_the_next_test() {
        let Ok(log) = std::env::var(LOG) else { return };
        let (pid, log) = log.split_once('|').unwrap();
        let pid = pid.parse().unwrap();
        keep(pid, proc::info(pid).unwrap().created, Path::new(log));
    }

    #[test]
    fn keeps_what_a_program_writes_to_its_hidden_console() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("server.log");
        let shell = crate::paths::system32().unwrap().join("cmd.exe");
        // In the end more rows than the console has room for, and no line end.
        let long = "x".repeat(900);
        let line = format!(
            "/c \"(echo first& ping -n 2 127.0.0.1 >nul& echo {long}& \
             (for /l %i in (1,1,4000) do @echo line %i)& ping -n 2 127.0.0.1 >nul& \
             (for /l %i in (4001,1,8000) do @echo line %i)& ping -n 2 127.0.0.1 >nul& \
             (for /l %i in (8001,1,12000) do @echo line %i)& set /p=last words<nul)>con\""
        );
        // Whatever output it is given, it opens the console, as BOIII does.
        let mut server = std::process::Command::new(shell)
            .raw_arg(line)
            .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .unwrap();
        let helper = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "server::output::tests::helper_of_the_next_test"])
            .env(LOG, format!("{}|{}", server.id(), log.display()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(DETACHED_PROCESS)
            .spawn();
        helper.unwrap().wait().unwrap();
        server.wait().unwrap();
        let text = fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[..2], ["first", &long], "{}", &text[..200.min(text.len())]);
        assert_eq!((lines.len(), lines[lines.len() - 1]), (12_003, "last words"));
        assert!(lines[2..12_002].iter().copied().eq((1..=12_000).map(|n| format!("line {n}"))));
    }
}
