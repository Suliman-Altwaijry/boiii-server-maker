use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;

mod in_a_browser;

const KEY: &str = "00112233445566778899aabbccddeeff";

/// An open page and a phone that knows the key.
struct Trial {
    data: tempfile::TempDir,
    page: Page,
    desk: Arc<Desk>,
    number: String,
    count: u64,
}

impl Trial {
    fn new() -> Trial {
        let data = tempfile::tempdir().unwrap();
        let nowhere = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
        let (page, desk) = open_at(nowhere, data.path().to_path_buf(), KEY.into(), Told::default()).unwrap();
        Trial { data, page, desk, number: String::new(), count: 0 }
    }

    fn post(&self, body: &str, seal: &str) -> (u16, Value) {
        let mut stream = TcpStream::connect(self.page.address).unwrap();
        let head = format!("Host: {}\r\nX-Seal: {seal}\r\nContent-Length: {}", self.page.address, body.len());
        write!(stream, "POST /ask HTTP/1.1\r\n{head}\r\n\r\n{body}").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        (head.split(' ').nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap())
    }

    fn sealed(&self, body: &str) -> (u16, Value) {
        let seal: String = seal(KEY.as_bytes(), body.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        self.post(body, &seal)
    }

    fn body(&mut self, wish: Value) -> String {
        self.count += 1;
        let mut ask = json!({ "n": self.number, "who": "phone", "c": self.count });
        ask.as_object_mut().unwrap().extend(wish.as_object().unwrap().clone());
        ask.to_string()
    }

    /// As the page does it.
    fn ask(&mut self, wish: Value) -> Value {
        let body = self.body(wish.clone());
        let (status, answer) = self.sealed(&body);
        if status == 409 {
            self.number = answer["n"].as_str().unwrap().into();
            return self.ask(wish);
        }
        assert_eq!(status, 200, "{answer}");
        answer
    }

    fn wait_for_the_job(&mut self) -> Value {
        for _ in 0..200 {
            let seen = self.ask(json!({ "do": "look" }));
            if seen["job"].is_null() {
                return seen["news"].clone();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the job does not end");
    }
}

fn player(slot: u8, id: &str, name: &str) -> Player {
    Player { slot, id: id.into(), name: name.into(), ping: Some(20), from: None }
}

#[test]
fn the_seal_is_hmac_sha256() {
    // Test cases 1, 2 and 6 of RFC 4231.
    for (key, message, start) in [
        (vec![0x0b; 20], &b"Hi There"[..], [0xb0, 0x34, 0x4c, 0x61]),
        (b"Jefe".to_vec(), b"what do ya want for nothing?", [0x5b, 0xdc, 0xc1, 0x46]),
        (
            vec![0xaa; 131],
            b"Test Using Larger Than Block-Size Key - Hash Key First",
            [0x60, 0xe4, 0x31, 0x59],
        ),
    ] {
        assert_eq!(seal(&key, message)[..4], start);
    }
    let right: String = seal(b"k", b"m").iter().map(|b| format!("{b:02x}")).collect();
    assert!(is_sealed("k", b"m", &right));
    assert!(
        !is_sealed("k", b"m", "") && !is_sealed("k", b"m", &right[..62]) && !is_sealed("k", b"n", &right)
    );
}

#[test]
fn nothing_happens_without_the_key_and_nothing_twice() {
    let mut t = Trial::new();
    let stop = json!({ "do": "stop" });
    let body = t.body(stop.clone());
    assert_eq!(t.post(&body, "").0, 403);
    assert_eq!(t.post(&body, &"0".repeat(64)).0, 403);
    // Without the number of this opening of the page it is not done either.
    let (status, answer) = t.sealed(&body);
    assert_eq!((status, answer["n"].as_str().unwrap().len()), (409, 32));
    assert!(t.desk.papers().notes.is_empty());

    t.number = answer["n"].as_str().unwrap().into();
    let body = t.body(json!({ "do": "look" }));
    assert_eq!(t.sealed(&body).0, 200);
    assert_eq!(t.sealed(&body).0, 400, "somebody has listened");
    assert_eq!(t.post(&body.replace("look", "stop"), &"0".repeat(64)).0, 403);
    assert_eq!(t.sealed(&t.number.clone()).0, 400, "no request");
    let body = t.body(json!({ "do": "format" }));
    assert_eq!(t.sealed(&body).0, 400);
    assert!(t.desk.papers().notes.is_empty());

    // Many browsers: who is forgotten cannot be imitated.
    let old = t.body(json!({ "do": "look" }));
    assert_eq!(t.sealed(&old).0, 200);
    for n in 0..MOST_GUESTS {
        let body = json!({ "n": t.number, "who": format!("other {n}"), "c": 1, "do": "look" }).to_string();
        t.sealed(&body);
    }
    assert_eq!(t.sealed(&old).0, 409);
}

#[test]
fn the_page_holds_no_secret_and_runs_only_its_own_script() {
    let t = Trial::new();
    let reply = t.desk.answer(&Request { method: "GET".into(), path: "/?a=b".into(), ..Request::default() });
    let text = String::from_utf8(reply.body).unwrap();
    assert!(reply.status == 200 && !text.contains(KEY) && !text.contains("{once}"));
    let once = reply.headers.split("script-src 'nonce-").nth(1).unwrap().split('\'').next().unwrap();
    assert_eq!((once.len(), text.matches(&format!("nonce=\"{once}\"")).count()), (32, 2));
    assert!(reply.headers.ends_with("\r\n") && reply.headers.matches("\r\n").count() == 1);
    // Nothing on it comes from the internet, and names are never read as HTML.
    for bad in ["https://", "http://", "innerHTML", "insertAdjacentHTML", " style=", " onclick="] {
        assert!(!text.contains(bad), "{bad}");
    }
}

/// A preset whose mod is not on the PC changes nothing, and stops nothing.
#[test]
fn a_preset_is_used_only_if_all_of_it_is_there() {
    let mut t = Trial::new();
    let mut settings = Settings { phone: true, ..Settings::default() };
    let preset = Preset { map: "zm_nowhere".into(), double_points: true, ..Preset::default() };
    settings.presets.insert("Fun".into(), preset);
    settings.save(t.data.path()).unwrap();
    t.desk.papers().maps = Some((Instant::now(), vec![("zm_zod".into(), "Shadows of Evil".into())]));
    let shown = t.ask(json!({ "do": "maps" }))["presets"].clone();
    let expected = json!([{ "name": "Fun", "map": "zm_nowhere", "with": "double points", "there": false }]);
    assert_eq!(shown, expected);
    let before = Settings::load(t.data.path());
    assert_eq!(t.ask(json!({ "do": "preset", "name": "Fun" })), json!({}));
    assert_eq!(t.wait_for_the_job()["bad"], true);
    assert_eq!(Settings::load(t.data.path()), before);
}

#[test]
fn shows_who_plays_and_what_became_of_a_wish() {
    let mut t = Trial::new();
    let settings = Settings { server_name: "Ali's <b>server</b>".into(), phone: true, ..Settings::default() };
    settings.save(t.data.path()).unwrap();
    {
        let mut papers = t.desk.papers();
        let view = &mut papers.view;
        (view.state, view.map, view.port) = ("running".into(), "zm_tomb".into(), 27017);
        view.players = vec![player(0, "1100001", "Nova"), player(1, "bot1", "Bot")];
    }
    let seen = t.ask(json!({ "do": "look" }));
    assert_eq!((&seen["name"], &seen["map"]), (&json!("Ali's <b>server</b>"), &json!("Origins")));
    assert_eq!(seen["players"], json!([{ "slot": 0, "id": "1100001", "name": "Nova", "ping": 20 }]));
    assert!(seen["invite"].as_str().unwrap().contains("connect "), "{seen}");
    assert!(t.desk.papers().asked.is_some());

    // Who has left can be banned too: not twice, and nobody who was never here.
    let now = autopilot::now();
    let guests = [player(1, "1100002", "Rook"), player(0, "1100001", "Nova")];
    visits::Visits::default().look(t.data.path(), Some(&guests), now);
    let seen = t.ask(json!({ "do": "look" }));
    assert_eq!((&seen["guests"][0]["id"], &seen["guests"][1]), (&json!("1100002"), &Value::Null));
    assert_eq!(t.ask(json!({ "do": "banguest", "id": "1100002" })), json!({}));
    let seen = t.ask(json!({ "do": "look" }));
    assert_eq!((&seen["guests"], &seen["banned"][0]["name"]), (&json!([]), &json!("Rook")));
    assert!(t.ask(json!({ "do": "banguest", "id": "1100009" }))["error"].is_string());
    assert_eq!(std::mem::take(&mut t.desk.papers().notes), ["From the phone: Rook was banned."]);

    // The number may belong to somebody else by now.
    let gone = t.ask(json!({ "do": "kick", "slot": 0, "id": "1100009" }));
    assert_eq!(gone["error"], "This player is not in the game any more.");
    let gone = t.ask(json!({ "do": "say", "text": "Hello" }));
    assert!(gone["error"].is_string(), "no server runs here");
    assert_eq!(t.ask(json!({ "do": "play", "map": "zm_nowhere" }))["error"], "This map is not on the PC.");

    assert_eq!(
        t.ask(json!({ "do": "preset", "name": "Gone" }))["error"],
        "This preset is not on the PC any more."
    );

    assert_eq!(t.ask(json!({ "do": "stop" })), json!({}));
    let news = t.wait_for_the_job();
    assert_eq!(news, json!({ "number": 1, "text": "Stopping the server: done", "bad": false }));
    let notes = std::mem::take(&mut t.desk.papers().notes);
    assert_eq!(notes[0], "--- From the phone: Stopping the server ---");

    // The one who looks after the server hears of a start once.
    let mut phone = Phone { open: Some((t.page, t.desk.clone())), reach: Reach::Open, told: Told::default() };
    assert_eq!(phone.start(), None, "it was a stop");
    t.desk.papers().job = Some(STARTING);
    assert_eq!(phone.start(), Some(Start::Underway));
    (t.desk.papers().job, t.desk.papers().started) = (None, true);
    assert_eq!((phone.start(), phone.start()), (Some(Start::Done), None));
    t.page = phone.open.take().unwrap().0;
    assert_eq!(phone.start(), None);

    let seen = t.ask(json!({ "do": "look" }));
    assert_eq!(seen["again"], false, "it runs");
    (t.desk.papers().view.state, t.desk.papers().view.was_public) = ("stopped".into(), true);
    assert_eq!(t.ask(json!({ "do": "look" }))["again"], true);

    // Why it lags is looked up for a server that runs, and shown until the next job.
    assert_eq!(t.ask(json!({ "do": "lag" })), json!({}));
    let news = t.wait_for_the_job();
    assert!(news["bad"] == true && news["text"].as_str().unwrap().contains("not running"), "{news}");
    let found = vec![(Level::Warn, "A slow <b>line</b>.".to_string()), (Level::Info, "Nova: 20 ms.".into())];
    (t.desk.papers().view.state, t.desk.papers().lag) = ("running".into(), Some((autopilot::now(), found)));
    let seen = t.ask(json!({ "do": "look" }));
    assert_eq!(seen["lag"]["found"][0], json!({ "bad": true, "text": "A slow <b>line</b>." }));
    assert_eq!((&seen["lag"]["found"][1]["bad"], &seen["looks"]), (&json!(false), &json!(false)));
    t.desk.papers().job = Some(LOOKING);
    assert_eq!(t.ask(json!({ "do": "look" }))["looks"], true);
    t.desk.papers().job = None;
    t.ask(json!({ "do": "stop" }));
    t.wait_for_the_job();
    assert!(t.ask(json!({ "do": "look" }))["lag"].is_null());

    // Only one thing at a time.
    t.desk.papers().job = Some("Changing the map");
    assert_eq!(t.ask(json!({ "do": "restart" }))["error"], "The PC is not ready yet: Changing the map...");
}

#[test]
fn tells_what_happened_and_why_nobody_can_join() {
    let mut t = Trial::new();
    assert_eq!(t.ask(json!({ "do": "look" }))["told"], json!([]));
    for line in [
        "--- The server stopped unexpectedly: starting it again ---",
        "Nova joined the game.",
        "ERROR in the script mod hud: hud.gsc, line 4: undefined is not an int",
        "--- From the phone: Stopping the server ---",
        "ERROR: boiii.exe exited right after starting.\r\nFull log: C:\\Users\\Ali\\x.log",
    ] {
        t.desk.told.hear(line);
    }
    let seen = t.ask(json!({ "do": "look" }));
    let told = seen["told"].as_array().unwrap();
    let line = |i: usize| (told[i]["text"].as_str().unwrap(), told[i]["bad"].as_bool().unwrap());
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(line(0), ("Boiii.exe exited right after starting.", true));
    assert_eq!(line(1), ("The server stopped unexpectedly: starting it again", false));
    assert!(told[0]["when"].as_str().unwrap().starts_with("at "));
    // The same again is one line, and the oldest go.
    for n in 0..MOST_TOLD {
        t.desk.told.hear("ERROR: no router");
        t.desk.told.hear(&format!("--- {n} ---"));
    }
    let told = t.desk.told.list();
    assert_eq!(
        (told.len(), &told[0]["text"], &told[1]["text"]),
        (MOST_TOLD, &json!("5"), &json!("No router"))
    );

    let address = "x.joinmc.link:1";
    let tunnel = Settings { use_playit: true, playit_address: address.into(), ..Settings::default() };
    let env = Env::new(Settings { phone: true, ..tunnel }, t.data.path().into(), Vec::new());
    let phone = Phone { open: Some((t.page, t.desk.clone())), reach: Reach::Open, told: Told::default() };
    let mut status = Status {
        state: State::Running,
        pid: None,
        port: 27017,
        managed: true,
        info: Default::default(),
        log: None,
        stopped_by: Some(crate::server::Culprit {
            error: crate::script_errors::ScriptError {
                file: "hud.gsc".into(),
                line: 4,
                text: "no such function".into(),
                stops: true,
            },
            part: None,
            how: crate::server::How::Mistake,
            report: None,
        }),
        warnings: Vec::new(),
    };
    phone.see(&env, &status, false);
    let view = |desk: &Desk| {
        let papers = desk.papers();
        (papers.view.state.clone(), papers.view.trouble.clone())
    };
    let (state, trouble) = view(&t.desk);
    assert!(state == "broken" && trouble.unwrap().contains("hud.gsc"));
    status.stopped_by = None;
    phone.see(&env, &status, false);
    assert_eq!(view(&t.desk), ("running".into(), None));
    // The map is up, but friends do not get to it.
    tunnel::note(t.data.path(), address, tunnel::Answer::Silent);
    phone.see(&env, &status, false);
    assert!(view(&t.desk).1.unwrap().contains(address) && t.desk.papers().view.cut_off);
    status.state = State::Starting;
    phone.see(&env, &status, false);
    assert!(view(&t.desk).1.is_none() && !t.desk.papers().view.cut_off);
}

#[test]
fn a_new_link_ends_the_old_one() {
    let tmp = tempfile::tempdir().unwrap();
    let first = key(tmp.path()).unwrap();
    assert_eq!(key(tmp.path()).unwrap(), first);
    assert_ne!(new_key(tmp.path()).unwrap(), first);
    assert_ne!(key(tmp.path()).unwrap(), first);
    std::fs::write(key_file(tmp.path()), "short").unwrap();
    assert_eq!(key(tmp.path()).unwrap().len(), 32);
    let code = qr("http://192.168.178.123:27080/#00112233445566778899aabbccddeeff");
    assert!(code.len() <= 37 && code.iter().all(|row| row.len() == code.len()), "{}", code.len());
}

#[test]
fn bans_are_taken_back_and_rules_are_changed() {
    let mut t = Trial::new();
    let data = t.data.path().to_path_buf();
    assert_eq!(t.ask(json!({ "do": "look" }))["banned"], json!([]));
    rcon::ban(&data, &player(1, "11", "Nova")).unwrap();
    rcon::ban(&data, &player(2, "22", "<b>Moth")).unwrap();
    let seen = t.ask(json!({ "do": "look" }));
    assert_eq!((&seen["banned"][0]["name"], &seen["banned"][1]["id"]), (&json!("<b>Moth"), &json!("11")));
    for _ in 0..2 {
        // The second time it was somebody at the PC.
        assert_eq!(t.ask(json!({ "do": "unban", "id": "22" })), json!({}));
    }
    assert_eq!(rcon::banned(&data).len(), 1);

    let of = |all: &Value, name: &str| {
        all["rules"].as_array().unwrap().iter().find(|rule| rule["name"] == name).unwrap().clone()
    };
    let all = t.ask(json!({ "do": "rules" }));
    assert_eq!(all["rules"].as_array().unwrap().len(), HELP.len());
    assert_eq!(of(&all, "counter")["title"], "Zombie counter");
    assert_eq!(of(&all, "start_round")["value"], 1);
    assert_eq!(of(&all, "weapon_set")["choices"][2], json!({ "id": "ar", "title": "Assault rifles" }));

    let mut set = |name: &str, value: &str| t.ask(json!({ "do": "rule", "name": name, "value": value }));
    assert_eq!(of(&set("counter", "on"), "counter")["value"], true);
    set("weapon_set", "ar");
    assert_eq!(of(&set("box_contents", "set"), "box_contents")["value"], "set");
    // Without a set there is nothing to fill the box with.
    assert_eq!(of(&set("weapon_set", ""), "box_contents")["value"], "");
    assert_eq!(set("start_round", "many")["error"], "Start in round needs a number.");
    assert_eq!(set("start_round", "900")["error"], "900 is too much for Start in round.");
    assert!(set("password", "x")["error"].as_str().unwrap().contains("no rule"));
    set("counter", "on");
    let rules = Settings::load(&data).rules;
    assert_eq!(rules, Rules { counter: true, ..Rules::default() });

    let notes = t.desk.papers().notes.clone();
    assert_eq!(
        notes[..2],
        ["From the phone: <b>Moth may join again.", "From the phone: Zombie counter: switched on"]
    );
    assert_eq!(notes.len(), 6, "what changes nothing is not told: {notes:?}");

    // The server was started with other rules.
    let seen = t.ask(json!({ "do": "look" }));
    assert_eq!(
        (&seen["rules"], &seen["waits"], &seen["ready"]),
        (&json!("zombie counter"), &json!(""), &json!(""))
    );
    let started = serde_json::to_string(&Settings::default().at_start()).unwrap();
    std::fs::write(data.join("started-with.json"), started).unwrap();
    let run = |listens: Value| {
        let run = json!({ "pid": 0, "created": 1, "exe": "", "port": 27017, "map": "zm_zod", "log": "", "listens": listens });
        std::fs::write(data.join("server-run.json"), run.to_string()).unwrap();
    };
    t.desk.papers().view.state = "running".into();
    let changes = |t: &mut Trial| {
        let seen = t.ask(json!({ "do": "look" }));
        (seen["ready"].as_str().unwrap().to_string(), seen["waits"].as_str().unwrap().to_string())
    };
    run(json!({ "server": true, "menu": true, "rules": false }));
    assert_eq!(changes(&mut t), ("".into(), "Zombie counter".into()), "without the script");
    run(json!({ "server": true, "menu": true, "rules": true }));
    assert_eq!(changes(&mut t), ("Zombie counter".into(), "".into()));
    t.ask(json!({ "do": "rule", "name": "counter", "value": "off" }));
    assert_eq!(changes(&mut t), ("".into(), "".into()));
    t.ask(json!({ "do": "rule", "name": "counter", "value": "on" }));
    let mut changed = Settings::load(&data);
    (changed.server_name, changed.max_players, changed.password) = ("New".into(), 8, "new".into());
    changed.save(&data).unwrap();
    let seen = t.ask(json!({ "do": "look" }));
    let usual = Settings::default();
    assert_eq!(
        (&seen["name"], &seen["room"], &seen["rules"]),
        (&json!(usual.server_name), &json!(usual.max_players), &json!("")),
        "what the server has now"
    );
    assert!(!seen["invite"].as_str().unwrap().contains("new"));
}

/// A name that is written nowhere else than where it is used stops the page
/// halfway, and only a browser says so.
#[test]
fn the_page_declares_what_it_changes() {
    let script = PAGE.split_once("<script nonce=\"{once}\">").unwrap().1.split_once("</script>").unwrap().0;
    let is_name = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphanumeric());
    let changed: Vec<&str> = script
        .split(['\n', ';', '{', '}'])
        .filter_map(|part| part.trim().split_once(" = "))
        .map(|(name, _)| name)
        .filter(|name| is_name(name))
        .collect();
    assert!(changed.contains(&"shown"), "{changed:?}");
    for name in changed {
        let declared = ["let ", "const ", ", "].map(|before| format!("{before}{name}"));
        assert!(declared.iter().any(|words| script.contains(words)), "{name} is not declared");
    }
}
