//! BOIII's own files in `%LOCALAPPDATA%\boiii\data`. Started as the game, BOIII
//! downloads them itself. Started as a server it does not: without them it only
//! says "Missing required data" and ends. So on a PC where nobody has played
//! with BOIII yet, they are fetched here, from the place where BOIII gets them.
//! From then on BOIII keeps them up to date, also as a server.

use crate::download::{download, download_within, Batch};
use crate::error::{io_ctx, Error, Result};
use sha1::{Digest, Sha1};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Everything BOIII consists of: `[["data/launcher/main.html", size, "SHA1"], ...]`.
const LIST: &str = "https://r2.ezz.lol/boiii.json";
const FILES: &str = "https://r2.ezz.lol/boiii/";
/// The file that BOIII looks for at its start.
const NEEDED: &str = "data/launcher/main.html";
/// More than this is not what BOIII's data files are today (8 MB).
const MOST_BYTES: u64 = 500_000_000;
const AT_ONCE: usize = 50;

/// Whether a server would end with "Missing required data".
pub fn missing(boiii_dir: &Path) -> bool {
    !on_disk(boiii_dir, NEEDED).is_file()
}

/// Fetches the files if they are missing.
pub fn fetch_if_missing(boiii_dir: &Path, work_dir: &Path, log: &dyn Fn(&str)) -> Result<()> {
    if !missing(boiii_dir) {
        return Ok(());
    }
    log("BOIII has not run on this PC yet: getting its data files.");
    fetch(LIST, FILES, boiii_dir, work_dir, log).map_err(|e| {
        Error::Other(format!(
            "BOIII's data files are missing, and a server does not start without them. They could not be downloaded: {e} \
             Try again later, or start BOIII once as the game: it then gets them itself."
        ))
    })
}

#[derive(Debug, Clone, PartialEq)]
struct Item {
    name: String,
    size: u64,
    sha1: String,
}

impl Item {
    fn is(&self, path: &Path) -> bool {
        fs::read(path)
            .is_ok_and(|data| data.len() as u64 == self.size && hex(&data).eq_ignore_ascii_case(&self.sha1))
    }
}

fn hex(data: &[u8]) -> String {
    Sha1::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha1_of(path: &Path) -> std::io::Result<String> {
    fs::read(path).map(|data| hex(&data))
}

/// The SHA1 of the newest `boiii.exe`. `BSM_BOIII_LIST_ADDRESS` replaces the
/// address for trials.
pub fn newest_program(work_dir: &Path, patience: Duration) -> Result<String> {
    let address = std::env::var("BSM_BOIII_LIST_ADDRESS").unwrap_or(LIST.to_string());
    let answer = work_dir.join("tmp").join("boiii-list.json");
    download_within(&address, &answer, patience)?;
    let list = fs::read_to_string(&answer);
    let _ = fs::remove_file(&answer);
    let program = list.ok().and_then(|list| program_in(&list));
    program.ok_or_else(|| Error::other("BOIII's list of files is not as expected."))
}

fn program_in(list: &str) -> Option<String> {
    let list: Vec<(String, u64, String)> = serde_json::from_str(list).ok()?;
    let (.., sha1) = list.into_iter().find(|(name, ..)| name == "boiii.exe")?;
    (sha1.len() == 40 && sha1.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha1)
}

fn on_disk(dir: &Path, name: &str) -> PathBuf {
    name.split('/').fold(dir.to_path_buf(), |path, part| path.join(part))
}

/// The data files of the list. One name that could lead out of the folder, and
/// the whole list is refused.
fn parse(list: &str) -> Option<Vec<Item>> {
    let list: Vec<(String, u64, String)> = serde_json::from_str(list).ok()?;
    let items: Vec<Item> = list
        .into_iter()
        .filter(|(name, ..)| name.starts_with("data/"))
        .map(|(name, size, sha1)| Item { name, size, sha1 })
        .collect();
    let fine = |part: &str| {
        let plain = |c: char| c.is_ascii_alphanumeric() || "._- ".contains(c);
        !part.is_empty() && part.chars().all(plain) && !part.starts_with('.') && !part.ends_with(['.', ' '])
    };
    let bytes = items.iter().try_fold(0u64, |sum, item| sum.checked_add(item.size))?;
    let complete = items.iter().any(|item| item.name == NEEDED);
    let safe = items.iter().all(|item| item.name.split('/').all(fine) && item.sha1.len() == 40);
    (complete && safe && bytes < MOST_BYTES).then_some(items)
}

fn fetch(list: &str, files: &str, boiii_dir: &Path, work_dir: &Path, log: &dyn Fn(&str)) -> Result<()> {
    let work = work_dir.join("boiii-files");
    let _ = fs::remove_dir_all(&work);
    let done = fetch_to(list, files, &work, boiii_dir, log);
    let _ = fs::remove_dir_all(&work);
    done
}

fn fetch_to(list: &str, files: &str, work: &Path, boiii_dir: &Path, log: &dyn Fn(&str)) -> Result<()> {
    let list_file = work.join("list.json");
    download(list, &list_file)?;
    let text = io_ctx(fs::read_to_string(&list_file), "read", &list_file)?;
    let mut items = parse(&text).ok_or_else(|| Error::other("the list of files is not as expected."))?;
    // What is there already is left alone: BOIII itself brings it up to date.
    items.retain(|item| !on_disk(boiii_dir, &item.name).is_file());
    // The one BOIII looks for goes last: when it is there, so are the others.
    items.sort_by_key(|item| item.name == NEEDED);

    let address = |item: &Item| format!("{files}{}?{}", item.name.replace(' ', "%20"), item.sha1);
    let new = work.join("new");
    let bytes: u64 = items.iter().map(|item| item.size).sum();
    log(&format!("  {} files, {}", items.len(), crate::fsutil::size_text(bytes)));
    let mut fetched = 0;
    for some in items.chunks(AT_ONCE) {
        let mut batch = Batch::new(&new);
        for item in some {
            let to = on_disk(&new, &item.name);
            if let Some(folder) = to.parent() {
                io_ctx(fs::create_dir_all(folder), "create", folder)?;
            }
            if item.size == 0 {
                io_ctx(fs::write(&to, b""), "create", &to)?;
            } else {
                batch.add(&address(item), &item.name);
            }
        }
        batch.run();
        for item in some {
            let got = on_disk(&new, &item.name);
            // One by one what did not arrive, also by the other way.
            if !item.is(&got) {
                download(&address(item), &got)?;
            }
            if !item.is(&got) {
                return Err(Error::Other(format!("{} did not arrive as it should be.", item.name)));
            }
        }
        fetched += some.len();
        if fetched < items.len() {
            log(&format!("  ... {fetched} of {} files", items.len()));
        }
    }
    for item in &items {
        let to = on_disk(boiii_dir, &item.name);
        if let Some(folder) = to.parent() {
            io_ctx(fs::create_dir_all(folder), "create", folder)?;
        }
        crate::fsutil::copy_file(&on_disk(&new, &item.name), &to, &mut |_| {})?;
    }
    log("BOIII's data files are complete.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_program_in_the_list() {
        let sha1 = "E9F4F541CC72EE56661306886305B6EB69D13821";
        let list = format!(r#"[["data/a.lua", 1, "00"], ["boiii.exe", 7720960, "{sha1}"]]"#);
        assert_eq!(program_in(&list).as_deref(), Some(sha1));
        for bad in ["", "<html>", "[]", r#"[["boiii.exe", 1, "00"]]"#, r#"[["data/boiii.exe", 1, "00"]]"#] {
            assert_eq!(program_in(bad), None, "{bad}");
        }
    }
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn sha1(data: &str) -> String {
        Sha1::digest(data).iter().map(|b| format!("{b:02X}")).collect()
    }

    /// A website with these files. Returns its address and what was asked for.
    fn website(files: Vec<(String, String)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (files, seen) = (files.clone(), seen.clone());
                std::thread::spawn(move || {
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let mut stream = stream;
                    // One connection can ask for several files.
                    while let Some(Ok(first)) = lines.next() {
                        while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
                        let path = first.split(' ').nth(1).unwrap_or("").trim_start_matches('/').to_string();
                        let name = path.split('?').next().unwrap();
                        let found = files.iter().find(|(n, _)| n == name).map(|(_, text)| text.as_str());
                        let status = if found.is_some() { "200 OK" } else { "404 Not Found" };
                        let text = found.unwrap_or("");
                        seen.lock().unwrap().push(path);
                        let answer =
                            format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{text}", text.len());
                        if stream.write_all(answer.as_bytes()).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        (address, asked)
    }

    fn list(files: &[(&str, &str)]) -> String {
        let items: Vec<_> = files.iter().map(|(name, text)| (name, text.len(), sha1(text))).collect();
        serde_json::to_string(&items).unwrap()
    }

    #[test]
    fn fetches_what_is_missing_and_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let (boiii, work) = (tmp.path().join("boiii"), tmp.path().join("tmp"));
        let files = [
            ("boiii.exe", "the program"),
            ("data/launcher/main.html", "<html>"),
            ("data/scripts/cp/empty.gsh", ""),
            ("data/scripts/zm/two words.gsc", "script"),
            ("data/lua/mine.lua", "theirs"),
        ];
        let mut served: Vec<(String, String)> = vec![("list".into(), list(&files))];
        served.extend(files.iter().map(|(n, t)| (n.replace(' ', "%20"), t.to_string())));
        let (address, asked) = website(served);
        fs::create_dir_all(boiii.join("data").join("lua")).unwrap();
        fs::write(boiii.join("data").join("lua").join("mine.lua"), "mine").unwrap();
        assert!(missing(&boiii));

        fetch(&format!("{address}list"), &address, &boiii, &work, &|_| {}).unwrap();
        assert!(!missing(&boiii));
        let read = |name: &str| fs::read_to_string(on_disk(&boiii, name)).unwrap();
        assert_eq!(read("data/launcher/main.html"), "<html>");
        assert_eq!(read("data/scripts/zm/two words.gsc"), "script");
        assert_eq!(
            (read("data/scripts/cp/empty.gsh"), read("data/lua/mine.lua")),
            ("".into(), "mine".into())
        );
        assert!(!boiii.join("boiii.exe").exists(), "the server has its own");
        assert!(!work.join("boiii-files").exists());
        let mut asked = asked.lock().unwrap().clone();
        asked.sort();
        let page = format!("data/launcher/main.html?{}", sha1("<html>"));
        let script = format!("data/scripts/zm/two%20words.gsc?{}", sha1("script"));
        assert_eq!(asked, [page, script, "list".into()]);

        // Nothing is asked when they are there.
        fetch_if_missing(&boiii, &work, &|line| panic!("{line}")).unwrap();
    }

    #[test]
    fn a_file_that_is_not_the_right_one_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let (boiii, work) = (tmp.path().join("boiii"), tmp.path().join("tmp"));
        let list = list(&[("data/launcher/main.html", "<html>"), ("data/lua/a.lua", "good")]);
        let served =
            [("list", list.as_str()), ("data/launcher/main.html", "<html>"), ("data/lua/a.lua", "evil")];
        let (address, _) = website(served.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect());
        let error =
            fetch(&format!("{address}list"), &address, &boiii, &work, &|_| {}).unwrap_err().to_string();
        assert!(error.contains("a.lua did not arrive"), "{error}");
        assert!(missing(&boiii) && !boiii.exists() && !work.join("boiii-files").exists());
    }

    #[test]
    fn a_list_must_not_lead_out_of_the_folder() {
        let page = ("data/launcher/main.html", "<html>");
        assert_eq!(parse(&list(&[page, ("boiii.exe", "x")])).unwrap().len(), 1);
        for bad in ["data/../x", "data/a\\..\\x", "data/c:x", "data//x", "data/.", "data/x.", "data/a\nb"] {
            assert_eq!(parse(&list(&[page, (bad, "x")])), None, "{bad}");
        }
        assert_eq!(parse(&list(&[("data/lua/a.lua", "x")])), None, "without the file that counts");
        assert_eq!(parse("<html>no such file</html>"), None);
        assert_eq!(parse(&format!("[[\"{}\", 900000000000, \"{}\"]]", page.0, sha1("x"))), None);
    }
}
