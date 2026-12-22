//! Starts the server and keeps what it says. Without a window, BOIII writes to
//! a console and nothing to the output it was started with. It takes the
//! console of the program that started it; if that has none, it opens a new
//! one. In the first case it would end together with somebody's terminal, in
//! the second with a click on the X of a black window.
//!
//! So the server is started by a helper, a copy of `bsm.exe` with a console
//! that nobody sees. The helper stays with the server, reads that console and
//! keeps the text in the log. It works with this program closed too, and it
//! still has the last words of a server that crashed.

use super::*;
use crate::plain_path::Way;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Console::{
    AllocConsole, AttachConsole, FillConsoleOutputCharacterW, FreeConsole, GetConsoleCP,
    GetConsoleScreenBufferInfo, GetConsoleWindow, ReadConsoleOutputCharacterW, SetConsoleCtrlHandler,
    SetConsoleCursorPosition, SetConsoleOutputCP, SetConsoleScreenBufferSize, CONSOLE_SCREEN_BUFFER_INFO,
    COORD,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};

/// First argument of the helper. Then: the log, the folder of the server, its
/// program, and its arguments in one piece.
const ASKED: &str = "--run-server";
/// Its name in the data folder. Run from the program's own folder, it would be
/// in the way of an update.
const HELPER: &str = "server-output.exe";
/// What the helper answers, each followed by a number: the process, or the
/// error of Windows.
const STARTED: &str = "started";
const FAILED: &str = "failed";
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
/// How long a start may take: a virus scanner may look at the program first.
const STARTING: Duration = Duration::from_secs(60);

/// A server that was started a moment ago.
pub(super) struct Started {
    pub pid: u32,
    /// None: it was gone at once.
    process: Option<proc::Watched>,
    helper: Option<Child>,
}

impl Started {
    pub fn new(pid: u32, helper: Option<Child>) -> Started {
        Started { pid, process: proc::Watched::open(pid, 0), helper }
    }

    pub fn has_ended(&self) -> bool {
        self.process.as_ref().is_none_or(|p| p.ends_within(Duration::ZERO))
    }

    /// After its end: waits until all it said is in the log. Returns the error
    /// of Windows that ended it, if it was one.
    pub fn last_words(&self) -> Option<u32> {
        if let Some(helper) = &self.helper {
            proc::Watched::open(helper.id(), 0).map(|h| h.ends_within(Duration::from_secs(3)));
        }
        self.process.as_ref()?.windows_error()
    }
}

/// Starts the server, with the helper if that is possible.
pub(super) fn start_server(
    env: &Env,
    exe: &Path,
    arguments: &str,
    log_path: &Path,
    log: &dyn Fn(&str),
) -> Result<Started> {
    proc::keep_std_handles_private();
    let way = Way::to(&env.server_dir, log)?;
    let readable = way.dir.join(CLIENT_EXE);
    let order = Order {
        log: log_path,
        dir: &way.dir,
        exe: &readable,
        arguments: OsStr::new(arguments),
        way: Some(&way),
    };
    let asked = helper(&env.data_dir).and_then(|helper| {
        let mut command = Command::new(&helper);
        command.current_dir(&env.data_dir);
        // The server gets it from there.
        way.show(&mut command);
        order.give(command)
    });
    match asked {
        Ok((helper, Ok(pid))) => Ok(Started::new(pid, Some(helper))),
        Ok((_, Err(error))) => io_ctx(Err(error), "start", exe),
        Err(e) => {
            log(&format!("What the server says cannot be kept: {e}"));
            let server = io_ctx(order.carry_out(), "start", exe)?;
            Ok(Started::new(server.id(), None))
        }
    }
}

/// What the helper is asked to start.
struct Order<'a> {
    log: &'a Path,
    dir: &'a Path,
    exe: &'a Path,
    arguments: &'a OsStr,
    /// None in the helper, which has it already.
    way: Option<&'a Way>,
}

impl Order<'_> {
    /// Starts the helper. Returns it and the server's process id, or why the
    /// server did not start.
    fn give(&self, mut helper: Command) -> Result<(Child, std::io::Result<u32>)> {
        let mut helper = helper
            .arg(ASKED)
            .args([self.log, self.dir, self.exe])
            .arg(self.arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // Its own console, without a window.
            .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
            .spawn()?;
        let (tell, answer) = channel();
        if let Some(output) = helper.stdout.take() {
            std::thread::spawn(move || {
                for line in BufReader::new(output).lines().map_while(std::io::Result::ok) {
                    let _ = tell.send(line);
                }
            });
        }
        let until = Instant::now() + STARTING;
        while let Ok(line) = answer.recv_timeout(until.saturating_duration_since(Instant::now())) {
            match line.split_once(' ').map(|(what, number)| (what, number.parse::<i32>())) {
                Some((STARTED, Ok(pid))) => return Ok((helper, Ok(pid as u32))),
                Some((FAILED, Ok(code))) => {
                    return Ok((helper, Err(std::io::Error::from_raw_os_error(code))))
                }
                _ => {}
            }
        }
        let _ = helper.kill();
        Err(Error::other("the helper did not answer."))
    }

    /// Starts the server itself.
    fn carry_out(&self) -> std::io::Result<Child> {
        // Until it has its console, BOIII writes here. For appending: the
        // helper writes there as well.
        let out = fs::File::options().create(true).append(true).open(self.log)?;
        let mut server = Command::new(self.exe); // full path on purpose
        if let Some(way) = self.way {
            way.show(&mut server);
        }
        server
            .raw_arg(self.arguments)
            .current_dir(self.dir)
            .stdin(Stdio::null())
            .stderr(out.try_clone()?)
            .stdout(out)
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .spawn()
    }

    /// The work of the helper, until the server is gone.
    fn carry_out_and_listen(&self) {
        own_console();
        let mut screen = Screen::open().ok();
        proc::keep_std_handles_private();
        let server = self.carry_out();
        let answer = match &server {
            Ok(server) => format!("{STARTED} {}", server.id() as i32),
            Err(e) => format!("{FAILED} {}", e.raw_os_error().unwrap_or(0)),
        };
        let _ = writeln!(std::io::stdout(), "{answer}");
        let Ok(server) = server else { return };
        let mut pid = server.id();
        loop {
            let Some(process) = proc::Watched::open(pid, 0) else { return };
            let since = proc::info(pid).map_or(0, |p| p.created);
            listen(&process, screen.as_mut(), self.log);
            if let Some(code) = process.windows_error() {
                let _ = append(
                    self.log,
                    &[format!("The server ended with the Windows error 0x{code:08X}.")],
                    BIG_LOG,
                );
            }
            // BOIII that has updated itself goes on as a new process.
            let Some(next) = proc::started_by(pid, since, self.exe) else { return };
            pid = next.pid;
            screen = console_of(&next);
        }
    }
}

/// For the start of every program of this project: such a call is meant for the
/// helper, and does not come back.
pub fn keep_output_if_asked() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [asked, log, dir, exe, arguments] = &args[..] {
        if asked == ASKED {
            Order { log: Path::new(log), dir: Path::new(dir), exe: Path::new(exe), arguments, way: None }
                .carry_out_and_listen();
            std::process::exit(0);
        }
    }
}

/// The copy in the data folder, made anew after an update.
fn helper(data_dir: &Path) -> Result<PathBuf> {
    let small = crate::paths::exe_dir().join("bsm.exe");
    let from = if small.is_file() { small } else { std::env::current_exe()? };
    let to = data_dir.join(HELPER);
    let version = |path: &Path| fs::metadata(path).and_then(|m| Ok((m.len(), m.modified()?))).ok();
    if version(&to) != version(&from) {
        // The one of a server that ended a moment ago is still in use.
        let mut copied = fsutil::copy_file(&from, &to, &mut |_| {});
        for _ in 0..10 {
            if copied.is_err() {
                std::thread::sleep(Duration::from_millis(300));
                copied = fsutil::copy_file(&from, &to, &mut |_| {});
            }
        }
        copied?;
    }
    Ok(to)
}

/// Nothing is left of it after an uninstall.
pub fn remove_output_helper(data_dir: &Path) {
    let _ = crate::install::remove(vec![data_dir.join(HELPER)], Duration::from_secs(5));
}

/// Makes sure that there is a console, and that nobody sees it.
fn own_console() {
    // SAFETY: plain calls without memory of ours.
    unsafe {
        // Without `bsm.exe`, a window program does this work.
        if GetConsoleCP() == 0 {
            AllocConsole();
            ShowWindow(GetConsoleWindow(), SW_HIDE);
        }
        prepare_console();
    }
}

fn prepare_console() {
    // SAFETY: plain calls without memory of ours.
    unsafe {
        SetConsoleCtrlHandler(None, 1); // Ctrl+C is not for us
        SetConsoleOutputCP(UTF8);
    }
}

/// The console that a process has opened, or will in a moment.
fn console_of(server: &proc::ProcInfo) -> Option<Screen> {
    let process = proc::Watched::open(server.pid, server.created)?;
    let started = Instant::now();
    // SAFETY: plain calls without memory of ours.
    unsafe { FreeConsole() };
    while unsafe { AttachConsole(server.pid) } == 0 {
        if process.ends_within(Duration::from_millis(50)) || started.elapsed() > OPENING {
            return None;
        }
    }
    prepare_console();
    Screen::open().ok()
}

/// Puts what the server says into the log until it is gone.
fn listen(server: &proc::Watched, screen: Option<&mut Screen>, log: &Path) {
    let Some(screen) = screen else {
        while !server.ends_within(Duration::from_secs(3600)) {}
        return;
    };
    let mut pause = SOON;
    loop {
        let over = server.ends_within(pause);
        let lines = screen.new_lines(over);
        pause = if lines.is_empty() { OFTEN } else { SOON };
        if !lines.is_empty() {
            // On a full drive these lines are lost; the next ones may fit.
            let _ = append(log, &lines, BIG_LOG);
        }
        if over {
            return;
        }
    }
}

/// `big`: from this size on, the log is shortened.
fn append(log: &Path, lines: &[String], big: u64) -> std::io::Result<()> {
    if fs::metadata(log).is_ok_and(|m| m.len() > big) {
        let _ = fsutil::keep_ends(log, server_log::BEGINNING, big / 10);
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

    const ORDER: &str = "BSM_TEST_SERVER";

    /// Not a test: the helper's side of the next ones, in a process of its own.
    #[test]
    fn helper_of_the_next_tests() {
        let Ok(order) = std::env::var(ORDER) else { return };
        let parts: Vec<&str> = order.split('|').collect();
        let [log, exe, arguments] = parts[..] else { panic!("{order}") };
        let dir = std::env::temp_dir();
        Order {
            log: Path::new(log),
            dir: &dir,
            exe: Path::new(exe),
            arguments: OsStr::new(arguments),
            way: None,
        }
        .carry_out_and_listen();
        std::process::exit(0); // before the test program adds anything
    }

    /// The helper as a command: this test program, asked for the test above.
    fn a_helper(order: &Order) -> Command {
        let mut helper = Command::new(std::env::current_exe().unwrap());
        let parts =
            [order.log.as_os_str(), order.exe.as_os_str(), order.arguments].map(|p| p.to_string_lossy());
        helper.args(["--exact", "server::output::tests::helper_of_the_next_tests", "--"]);
        helper.env(ORDER, parts.join("|"));
        helper
    }

    #[test]
    fn keeps_what_a_program_writes_to_its_console() {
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
        let order =
            Order { log: &log, dir: tmp.path(), exe: &shell, arguments: OsStr::new(&line), way: None };
        let (mut helper, server) = order.give(a_helper(&order)).unwrap();
        assert!(proc::info(server.unwrap()).is_some());
        helper.wait().unwrap();
        let text = fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[..2], ["first", &long], "{}", &text[..200.min(text.len())]);
        assert_eq!((lines.len(), lines[lines.len() - 1]), (12_003, "last words"));
        assert!(lines[2..12_002].iter().copied().eq((1..=12_000).map(|n| format!("line {n}"))));
    }

    #[test]
    fn a_long_log_still_says_which_port_the_server_has() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("server-1.log");
        let say = |lines: &[String]| append(&log, lines, 1_000_000).unwrap();
        say(&["[NET] Socket bound on port 27018".into(), "[WARNING] Map 'zm_x' was not found".into()]);
        let chatter = vec!["a map that repeats itself".to_string(); 1000];
        for _ in 0..90 {
            say(&chatter);
        }
        // A player can write this, but not before the server does.
        say(&["[NET] Socket bound on port 1".into()]);
        let size = fs::metadata(&log).unwrap().len();
        assert!(size < 1_100_000, "it was shortened: {size}");
        assert_eq!(server_log::bound_port(&log), Some(27018));
        assert_eq!(server_log::setup_warnings(&log), ["Map 'zm_x' was not found"]);
    }

    #[test]
    fn says_why_the_server_does_not_start() {
        let tmp = tempfile::tempdir().unwrap();
        let (log, exe) = (tmp.path().join("server.log"), tmp.path().join("boiii.exe"));
        fs::write(&exe, "no program").unwrap();
        let order = Order {
            log: &log,
            dir: tmp.path(),
            exe: &exe,
            arguments: OsStr::new("+set a \"b c\""),
            way: None,
        };
        let (_, server) = order.give(a_helper(&order)).unwrap();
        // ERROR_BAD_EXE_FORMAT, or what older Windows says about it.
        assert!(matches!(server.unwrap_err().raw_os_error(), Some(193 | 216)));
        // A program that is no helper of ours.
        let other = Command::new(crate::paths::system32().unwrap().join("whoami.exe"));
        assert!(order.give(other).unwrap_err().to_string().contains("did not answer"));
    }
}
