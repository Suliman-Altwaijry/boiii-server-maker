//! The page in Microsoft Edge, without a window: no other test runs its
//! script. A second script, which only this test adds, presses the buttons.

use super::*;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

/// Tells what became of it, and shares the names of the page's own script.
const HAND: &str = r##"
const wrong = [];
window.onerror = text => { wrong.push(text); };
window.onunhandledrejection = e => { wrong.push(String(e.reason)); };
const until = async (what, is) => {
  for (let tries = 0; tries < 200; tries++) {
    if ($("note").className === "bad") { break; }
    if (is()) { return; }
    await new Promise(done => setTimeout(done, 50));
  }
  throw new Error(`waited for: ${what}; state: ${$("state").textContent}; note: ${$("note-text").textContent}`);
};
const press = (place, label) => {
  const button = [...document.querySelectorAll(place + " button")].find(b => b.textContent === label);
  if (!button || button.disabled) { throw new Error(`cannot press ${label} in ${place}`); }
  button.click();
};
const texts = place => [...document.querySelectorAll(place)].map(e => e.textContent).join("|");
(async () => {
  try {
    await until("the first look", () => $("state").textContent !== "One moment..." && $("maps").options.length);
    const seen = [$("state"), $("name"), $("map"), $("note-text")].map(e => e.textContent).join("|");
    if (seen !== "Running|Ali's <b>server</b>|Origins|") { throw new Error("it shows " + seen); }
    if (texts("#players li span") !== "Nova <i>x</i>") { throw new Error("players: " + texts("#players li")); }
    if (texts("#maps option") !== "Fun <b>|Shadows of Evil") { throw new Error("maps: " + texts("#maps option")); }
    if (texts("#lag-found li") !== "A slow <b>line</b>.") { throw new Error("lag: " + texts("#lag-found li")); }
    if (texts("#told li p:last-child") !== "No <b>router</b>") { throw new Error("told: " + texts("#told li")); }
    if (document.documentElement.scrollWidth > innerWidth) { throw new Error("wider than the screen"); }

    press("#guests", "Ban");
    press("#answers", "Cancel");
    press("#guests", "Ban");
    press("#answers", "Ban for good");
    await until("Rook is banned", () => $("banned").children.length === 1 && $("guests-box").hidden);
    press("#banned", "Allow again");
    await until("Rook may join", () => $("banned").children.length === 0 && !$("guests-box").hidden);

    $("rules-box").open = true;
    await until("the rules", () => $("rules").children.length > 5);
    controls.counter.click();
    await until("the counter is on", () => controls.counter.checked && !controls.counter.disabled);
    controls.welcome.value = "Hello";
    controls.welcome.onchange();

    $("maps").value = "zm_zod";
    press("main", "Play it");
    press("#answers", "Cancel");
    press("main", "Stop");
    press("#answers", "Stop");
    await until("it was stopped", () => $("note-text").textContent === "Stopping the server: done");
    if (wrong.length) { throw new Error(wrong.join("; ")); }
    await fetch("/done", { method: "POST", body: "all of it" });
  } catch (e) {
    await fetch("/done", { method: "POST", body: [e.message, ...wrong].join("; ") });
  }
})();
"##;

fn edge() -> Option<PathBuf> {
    let folders = ["ProgramFiles(x86)", "ProgramFiles"].into_iter().filter_map(std::env::var_os);
    let programs = folders.map(|folder| Path::new(&folder).join(r"Microsoft\Edge\Application\msedge.exe"));
    programs.into_iter().find(|program| program.is_file())
}

/// Ends it with all its processes, also when the test fails.
struct Browser(Child);

impl Drop for Browser {
    fn drop(&mut self) {
        let pid = self.0.id().to_string();
        let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &pid]).output();
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn every_part_of_the_page_works() {
    let Some(edge) = edge() else {
        assert!(std::env::var_os("CI").is_none(), "the page has to be tried somewhere");
        eprintln!("not tried: Microsoft Edge is not on this PC");
        return;
    };
    let t = Trial::new();
    let mut settings =
        Settings { server_name: "Ali's <b>server</b>".into(), phone: true, ..Settings::default() };
    settings.presets.insert("Fun <b>".into(), Preset { map: "zm_zod".into(), ..Preset::default() });
    settings.save(t.data.path()).unwrap();
    let now = autopilot::now();
    let guests = [player(0, "1100001", "Nova <i>x</i>"), player(1, "1100002", "Rook <i>x</i>")];
    visits::Visits::default().look(t.data.path(), Some(&guests), now);
    {
        let mut papers = t.desk.papers();
        papers.maps = Some((Instant::now(), vec![("zm_zod".into(), "Shadows of Evil".into())]));
        papers.lag = Some((now, vec![(Level::Warn, "A slow <b>line</b>.".to_string())]));
        let view = &mut papers.view;
        (view.state, view.map, view.port) = ("running".into(), "zm_tomb".into(), 27017);
        view.players = guests[..1].to_vec();
    }
    t.desk.told.hear("ERROR: no <b>router</b>");

    let (said, heard) = mpsc::channel();
    let desk = t.desk.clone();
    let answer = move |request: &Request| {
        if request.path == "/done" {
            let _ = said.send(String::from_utf8_lossy(&request.body).to_string());
            return Reply { status: 200, kind: "text/plain", headers: String::new(), body: Vec::new() };
        }
        let mut reply = desk.answer(request);
        if request.method == "GET" {
            if let Some((_, after)) = reply.headers.split_once("script-src 'nonce-") {
                let once = after.split('\'').next().unwrap();
                reply.body.extend(format!("<script nonce=\"{once}\">{HAND}</script>").into_bytes());
            }
        }
        reply
    };
    let page = Page::open(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0), Arc::new(answer)).unwrap();
    let profile = tempfile::tempdir().unwrap();
    let browser = Command::new(edge)
        .args(["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check"])
        .args(["--disable-extensions", "--disable-sync", "--disable-background-networking"])
        .args(["--disable-component-update", "--window-size=375,800"])
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg(format!("http://{}/#{KEY}", page.address))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let browser = Browser(browser);
    let done = heard.recv_timeout(Duration::from_secs(60));
    drop(browser);
    assert_eq!(done.as_deref(), Ok("all of it"));

    let rules = Settings::load(t.data.path()).rules;
    assert_eq!((rules.counter, rules.welcome.as_str()), (true, "Hello"));
    let notes = t.desk.papers().notes.join("\n");
    assert!(notes.contains("Rook <i>x</i> was banned.") && notes.contains("Stopping the server"), "{notes}");
}
