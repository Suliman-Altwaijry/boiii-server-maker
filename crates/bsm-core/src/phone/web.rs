//! The smallest web server that a phone's browser needs: one request for each
//! connection, short ones only, and nobody can keep it waiting.

use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddrV4, TcpListener, TcpStream};
use std::os::windows::io::AsRawSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinSock::{WSAPoll, POLLRDNORM, WSAPOLLFD};

const LONGEST_HEAD: usize = 8 * 1024;
const LONGEST_BODY: usize = 4 * 1024;

/// Connections at the same time.
const AT_ONCE: usize = 32;

/// Those from one device, so that no other one can keep the phone out. A
/// browser opens up to six, some of them unused.
const EACH: usize = 8;

/// Time for a whole request, and for a whole reply.
const PATIENCE: Duration = Duration::from_secs(5);

/// Between two looks at whether the page is to close, in milliseconds.
const BREATH: i32 = 500;

#[derive(Debug, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub seal: String,
    pub body: Vec<u8>,
    pub host: String,
}

pub struct Reply {
    pub status: u16,
    pub kind: &'static str,
    /// Further header lines, each with its end.
    pub headers: String,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(status: u16, value: &serde_json::Value) -> Reply {
        let body = value.to_string().into_bytes();
        Reply { status, kind: "application/json; charset=utf-8", headers: String::new(), body }
    }

    pub fn error(status: u16, text: &str) -> Reply {
        Reply::json(status, &serde_json::json!({ "error": text }))
    }

    fn bytes(&self) -> Vec<u8> {
        let mut all = format!(
            "HTTP/1.1 {} -\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\
             Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n{}\r\n",
            self.status,
            self.kind,
            self.body.len(),
            self.headers
        )
        .into_bytes();
        all.extend_from_slice(&self.body);
        all
    }
}

type Answer = dyn Fn(&Request) -> Reply + Send + Sync;

/// Open for as long as this exists.
pub struct Page {
    pub address: SocketAddrV4,
    closing: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Page {
    /// Listens at this address of the PC only, not at all it has.
    pub fn open(address: SocketAddrV4, answer: Arc<Answer>) -> std::io::Result<Page> {
        let listener = TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;
        let address = SocketAddrV4::new(*address.ip(), listener.local_addr()?.port());
        let closing = Arc::new(AtomicBool::new(false));
        let closed = closing.clone();
        let thread = std::thread::Builder::new()
            .name("phone page".into())
            .spawn(move || serve(&listener, address, &closed, &answer))?;
        Ok(Page { address, closing, thread: Some(thread) })
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::SeqCst);
        // Until then the port is taken, and the page could not open again.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// From where somebody is connected at the moment, once for each connection.
#[derive(Clone, Default)]
struct Guests(Arc<Mutex<Vec<IpAddr>>>);

/// One connection, counted for as long as this exists.
struct Guest(IpAddr, Guests);

impl Guests {
    fn list(&self) -> MutexGuard<'_, Vec<IpAddr>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// None if it is one too many.
    fn let_in(&self, from: IpAddr) -> Option<Guest> {
        let mut all = self.list();
        let same = all.iter().filter(|other| **other == from).count();
        (is_at_home(from) && same < EACH && all.len() < AT_ONCE).then(|| {
            all.push(from);
            Guest(from, self.clone())
        })
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        let mut all = self.1.list();
        if let Some(at) = all.iter().position(|other| *other == self.0) {
            all.swap_remove(at);
        }
    }
}

/// Waits for a moment. The PC may have lost this address, with its network: a
/// listener that waits for good would never hear that the page is to close.
fn somebody_comes(listener: &TcpListener) -> bool {
    let mut one = WSAPOLLFD { fd: listener.as_raw_socket() as _, events: POLLRDNORM, revents: 0 };
    // SAFETY: one entry, and the listener is open.
    unsafe { WSAPoll(&mut one, 1, BREATH) > 0 }
}

fn serve(listener: &TcpListener, address: SocketAddrV4, closing: &AtomicBool, answer: &Arc<Answer>) {
    let guests = Guests::default();
    while !closing.load(Ordering::SeqCst) {
        if !somebody_comes(listener) {
            continue;
        }
        let came = listener.accept().and_then(|(stream, from)| {
            stream.set_nonblocking(false)?;
            Ok((stream, from))
        });
        let Ok((stream, from)) = came else {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        let Some(guest) = guests.let_in(from.ip()) else { continue };
        let answer = answer.clone();
        let _ = std::thread::Builder::new().name("phone".into()).spawn(move || {
            let _guest = guest;
            let _ = handle(stream, address, &*answer);
        });
    }
}

fn is_at_home(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(ip) if ip.is_private() || ip.is_loopback() || ip.is_link_local())
}

fn handle(mut stream: TcpStream, address: SocketAddrV4, answer: &Answer) -> std::io::Result<()> {
    let reply = match read(&mut stream, Instant::now() + PATIENCE) {
        // A website could give this address a name of its own, to get at it
        // through the browser of somebody at home.
        Ok(request) if request.host != address.to_string() => {
            Reply::error(403, "Open the page with the link from the PC.")
        }
        Ok(request) => answer(&request),
        // It went away, or never said anything.
        Err(0) => return Ok(()),
        Err(status) => Reply::error(status, "This is not a request from the page."),
    };
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(&reply.bytes())?;
    stream.shutdown(Shutdown::Write)?;
    // Windows throws the reply away if something is left unread.
    stream.set_read_timeout(Some(Duration::from_millis(300)))?;
    let mut rest = [0u8; 4096];
    for _ in 0..16 {
        if stream.read(&mut rest)? == 0 {
            break;
        }
    }
    Ok(())
}

/// The status to answer with if it is no request; 0 = none.
fn read(stream: &mut TcpStream, until: Instant) -> Result<Request, u16> {
    let mut bytes = Vec::new();
    let mut more = |bytes: &mut Vec<u8>| -> Result<(), u16> {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return Err(0);
        }
        let mut part = [0u8; 2048];
        match stream.read(&mut part) {
            Ok(0) | Err(_) => Err(0),
            Ok(length) => {
                bytes.extend_from_slice(&part[..length]);
                Ok(())
            }
        }
    };
    let end = loop {
        if let Some(end) = bytes.windows(4).position(|four| four == b"\r\n\r\n") {
            break end;
        }
        if bytes.len() > LONGEST_HEAD {
            return Err(431);
        }
        more(&mut bytes)?;
    };
    let (mut request, length) = read_head(&bytes[..end])?;
    request.body = bytes.split_off(end + 4);
    while request.body.len() < length {
        more(&mut request.body)?;
    }
    request.body.truncate(length);
    Ok(request)
}

/// The request without its body, and how long that is.
fn read_head(head: &[u8]) -> Result<(Request, usize), u16> {
    let head = std::str::from_utf8(head).map_err(|_| 400u16)?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(path), Some("HTTP/1.1" | "HTTP/1.0"), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return Err(400);
    };
    let mut request = Request { method: method.into(), path: path.into(), ..Request::default() };
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(400u16)?;
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "host" if request.host.is_empty() => request.host = value.to_string(),
            "x-seal" => request.seal = value.to_string(),
            "content-length" if length.is_none() => {
                length = Some(value.parse::<usize>().map_err(|_| 400u16)?);
            }
            // Twice the same, or in pieces: nothing that a browser does here.
            "host" | "content-length" | "transfer-encoding" => return Err(400),
            _ => {}
        }
    }
    match length.unwrap_or(0) {
        length if length > LONGEST_BODY => Err(413),
        length => Ok((request, length)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn page() -> Page {
        let answer = |request: &Request| {
            assert_ne!(request.path, "/mistake", "a mistake in this program");
            Reply::json(
                200,
                &serde_json::json!([request.method, request.path, request.seal, request.body.len()]),
            )
        };
        Page::open(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0), Arc::new(answer)).unwrap()
    }

    /// Sends the parts with a pause between them. `HOST` is the page's own address.
    fn ask(page: &Page, parts: &[&str]) -> String {
        let mut stream = TcpStream::connect(page.address).unwrap();
        for part in parts {
            let _ = stream.write_all(part.replace("HOST", &page.address.to_string()).as_bytes());
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    #[test]
    fn answers_what_a_browser_asks() {
        let page = page();
        let answer = ask(&page, &["GET / HTTP/1.1\r\nHost: HOST\r\nAccept: */*\r\n\r\n"]);
        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
        assert!(answer.contains("\r\nX-Content-Type-Options: nosniff\r\n"), "{answer}");
        assert!(answer.ends_with("\r\n\r\n[\"GET\",\"/\",\"\",0]"), "{answer}");
        let parts =
            ["POST /ask HTTP/1.1\r\nhost: HOST\r\nx-se", "al: ab\r\nContent-Length: 6\r\n\r\nabc", "defgh"];
        assert!(ask(&page, &parts).ends_with("[\"POST\",\"/ask\",\"ab\",6]"));
    }

    #[test]
    fn nothing_else_gets_through() {
        let page = page();
        let status = |text: &str| ask(&page, &[text]).split(' ').nth(1).unwrap_or("none").to_string();
        assert_eq!(status("GET / HTTP/1.1\r\nHost: evil.example:27080\r\n\r\n"), "403");
        assert_eq!(status("GET / HTTP/1.1\r\n\r\n"), "403");
        assert_eq!(status("GET / HTTP/1.1\r\nHost: HOST\r\nHost: HOST\r\n\r\n"), "400");
        assert_eq!(status("hello\r\n\r\n"), "400");
        assert_eq!(status("GET / HTTP/1.1\r\nHost: HOST\r\nContent-Length: -1\r\n\r\n"), "400");
        assert_eq!(
            status("POST / HTTP/1.1\r\nHost: HOST\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"),
            "400"
        );
        assert_eq!(status("POST / HTTP/1.1\r\nHost: HOST\r\nContent-Length: 99999\r\n\r\n"), "413");
        assert_eq!(status(&format!("GET / HTTP/1.1\r\nA: {}", "x".repeat(20_000))), "431");
        // A mistake costs one answer and not the page.
        assert_eq!(status("GET /mistake HTTP/1.1\r\nHost: HOST\r\n\r\n"), "none");
        assert_eq!(status("GET / HTTP/1.1\r\nHost: HOST\r\n\r\n"), "200");
    }

    #[test]
    fn whoever_says_nothing_is_not_waited_for() {
        let page = page();
        let address = page.address;
        let silent: Vec<TcpStream> = (0..EACH).map(|_| TcpStream::connect(address).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(100));
        // Too many at once: this one is turned away.
        assert_eq!(ask(&page, &["GET / HTTP/1.1\r\nHost: HOST\r\n\r\n"]), "");
        drop(silent);
        std::thread::sleep(Duration::from_millis(200));
        assert!(ask(&page, &["GET / HTTP/1.1\r\nHost: HOST\r\n\r\n"]).starts_with("HTTP/1.1 200 "));
        let before = Instant::now();
        drop(page);
        assert!(before.elapsed() < Duration::from_secs(1));
        assert!(TcpListener::bind(address).is_ok(), "the port is free again");
    }

    #[test]
    fn one_device_cannot_keep_the_others_out() {
        let guests = Guests::default();
        let from = |last: u8| IpAddr::from([192, 168, 1, last]);
        let mut greedy: Vec<Guest> = (0..EACH).map(|_| guests.let_in(from(66)).unwrap()).collect();
        assert!(guests.let_in(from(66)).is_none());
        let phone = guests.let_in(from(7)).expect("there is room for the phone");
        greedy.pop();
        assert!(guests.let_in(from(66)).is_some(), "one of them is gone");
        assert!(guests.let_in([203, 0, 113, 7].into()).is_none(), "not from here");
        drop((greedy, phone));
        assert!(guests.list().is_empty());
        let many: Vec<_> = (0..=AT_ONCE as u8).map(|last| guests.let_in(from(last))).collect();
        assert!(many[AT_ONCE - 1].is_some() && many[AT_ONCE].is_none());
    }

    #[test]
    fn only_people_at_home() {
        for (ip, home) in [
            ("192.168.1.7", true),
            ("10.0.0.7", true),
            ("172.20.1.1", true),
            ("127.0.0.1", true),
            ("172.32.0.1", false),
            ("203.0.113.7", false),
            ("100.64.0.9", false),
            ("::1", false),
        ] {
            assert_eq!(is_at_home(ip.parse().unwrap()), home, "{ip}");
        }
    }
}
