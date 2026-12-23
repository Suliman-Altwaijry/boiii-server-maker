//! Why a friend cannot get in. BOIII shows the friend a short message; the
//! host hears it over the phone and has to know what to do about it. The
//! messages are the ones that BOIII's client shows.

use crate::content::Needed;
use crate::net;
use crate::settings::Settings;

/// From where the server can be reached with the invite that is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The server is not running.
    Nowhere,
    /// The home network and a VPN.
    Home,
    Internet,
    Tunnel,
}

/// Whether BOIII's server list shows the server.
pub fn is_listed(s: &Settings, reach: Reach) -> bool {
    s.listed && reach == Reach::Internet
}

impl Reach {
    /// `open`: the server is open to the internet.
    pub fn of(s: &Settings, running: bool, open: bool) -> Reach {
        match (running, s.tunnel_address(), open) {
            (false, ..) => Reach::Nowhere,
            (_, Some(_), _) => Reach::Tunnel,
            (.., true) => Reach::Internet,
            _ => Reach::Home,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obstacle {
    /// What the friend sees.
    pub seen: &'static str,
    /// What to do about it, on this server.
    pub help: String,
}

/// What can keep a friend out, the usual reasons first.
/// `proof` says that others get in, or that the server answers from outside.
pub fn obstacles(
    s: &Settings,
    port: u16,
    reach: Reach,
    proof: Option<&str>,
    needed: &Needed,
) -> Vec<Obstacle> {
    let mut all = Vec::new();
    let mut add = |seen, help: String| all.push(Obstacle { seen, help });

    add("\"No response\"", no_response(port, reach, proof));
    add("Nothing: the console does not open", no_console(s, reach));
    add("\"Missing DLC map\" or \"Missing workshop/map dependencies\"", missing(needed));
    add(
        "\"Invalid protocol\" or \"Invalid sub-protocol\"",
        "Their BOIII and the one of the server have different versions. BOIII updates itself when it starts: \
         they close it and start it again, and you restart the server."
            .into(),
    );
    if !s.password.is_empty() {
        add(
            "Something about the password",
            "They paste the whole invite, from \"password\" on, and not only the part that starts with \
             \"connect\". A new password counts once the server has it: press \"Use now\" at the top of \
             the window, and then send them the invite again."
                .into(),
        );
    }
    add("The server is full", full(s.max_players));
    add(
        "It stays at \"Connecting\"",
        "After more than five tries in a row, BOIII does not listen to an address until it was quiet for ten \
         seconds. They wait that long and then try once."
            .into(),
    );
    add(
        "\"The host is in the menus\" or \"Invalid map\"",
        "The server runs without a map. This program says why, and offers a restart.".into(),
    );
    add("\"Bad name\"", "Their player name has a % or a ~ in it. They choose another one in BOIII.".into());
    add("\"different clientfields\"", other_scripts(!s.script_mods.is_empty()));
    all
}

fn no_console(s: &Settings, reach: Reach) -> String {
    let mut help =
        "It is the key under Esc, whatever is printed on it: ~ on an English keyboard, ^ on a German one, \
                    ² on a French one. They press it in the game's main menu."
            .to_string();
    if is_listed(s, reach) {
        help.push_str(&format!(" Or they {}", net::in_the_browser(s)));
    }
    help
}

fn no_response(port: u16, reach: Reach, proof: Option<&str>) -> String {
    let proof = proof.filter(|_| matches!(reach, Reach::Internet | Reach::Tunnel));
    match reach {
        Reach::Tunnel if proof.is_some() => format!(
            "{} So the way to it is open, and it is something at this friend's: send them the invite again, \
             and they restart BOIII before they try.",
            proof.unwrap_or_default()
        ),
        Reach::Internet if proof.is_some() => format!(
            "{} So the way to it is open, and it is something at this friend's: send them the invite again, \
             because your internet address changes now and then, and they restart BOIII before they try. \
             Somebody in your own home uses the address of this PC in your network instead.",
            proof.unwrap_or_default()
        ),
        Reach::Nowhere => "The server is not running. Start it, and they try again.".into(),
        Reach::Home => "Only your home network and a VPN reach this server now. For friends anywhere else, use \
                        \"Go public\" and send them the new invite. If it is somebody in your home, the Windows Firewall \
                        of this PC may keep them out: \"Check network\" on the Friends page tells you."
            .into(),
        Reach::Internet => "Send them the invite again: your internet address changes now and then. Somebody in \
                            your own home uses the address of this PC in your network instead, because many \
                            routers do not lead back to your own public address. If neither helps, let \"Check \
                            network\" on the Friends page look for the reason."
            .into(),
        Reach::Tunnel => format!(
            "Look whether the tunnel's program runs on this PC and leads to 127.0.0.1, UDP port {port}. Then \
             compare its address with the one in the invite."
        ),
    }
}

fn missing(needed: &Needed) -> String {
    let mut help = Vec::new();
    if !needed.add_ons.is_empty() {
        let names: Vec<String> = needed.add_ons.iter().map(|add_on| add_on.words()).collect();
        help.push(format!(
            "They need {} from Steam, and it must be installed: right-click the game in Steam > Properties > \
             DLC. A map that everybody has is Shadows of Evil.",
            names.join(" and ")
        ));
    }
    if !needed.workshop.is_empty() {
        let names: Vec<&str> = needed.workshop.iter().map(|(title, _)| title.as_str()).collect();
        help.push(format!(
            "They subscribe to {} in the Steam Workshop, or take the download that BOIII offers, and try again \
             when it has finished. \"Copy a message for friends\" has the links.",
            names.join(" and ")
        ));
    }
    if help.is_empty() {
        help.push(
            "Your map belongs to the game itself, so a part of their game is missing: right-click the game in \
             Steam > Properties > Installed Files > Verify."
                .into(),
        );
    }
    help.join(" ")
}

fn full(room: u8) -> String {
    let more = if room < 8 { " It can be up to 8; that needs a restart of the server." } else { "" };
    format!("There is room for {room} (Host page, \"Room for\").{more}")
}

fn other_scripts(script_mods: bool) -> String {
    let theirs =
        "A script or a mod in their own BOIII changes the game. BOIII's message names the file: they \
                  move it out of that folder and start BOIII again.";
    if script_mods {
        return format!(
            "{theirs} If everybody gets this message, one of your script mods is not for the server alone: \
             switch them off one after the other (Mods page)."
        );
    }
    theirs.into()
}

/// The same as text for the console.
pub fn text(obstacles: &[Obstacle]) -> String {
    let one = |o: &Obstacle| format!("  {}\n     {}\n", o.seen, o.help);
    format!(
        "IF A FRIEND CANNOT GET IN, WHAT DOES BOIII SAY?\n\n{}",
        obstacles.iter().map(one).collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content;

    fn help(s: &Settings, reach: Reach, seen: &str) -> Option<String> {
        let needed = content::needed(&[], &[], s);
        obstacles(s, 27017, reach, None, &needed).into_iter().find(|o| o.seen.contains(seen)).map(|o| o.help)
    }

    #[test]
    fn no_answer_is_explained_by_where_the_server_can_be_reached() {
        let mut s = Settings::default();
        assert_eq!(Reach::of(&s, false, true), Reach::Nowhere);
        assert_eq!(Reach::of(&s, true, false), Reach::Home);
        assert_eq!(Reach::of(&s, true, true), Reach::Internet);
        assert!(help(&s, Reach::Nowhere, "No response").unwrap().contains("not running"));
        assert!(help(&s, Reach::Home, "No response").unwrap().contains("Go public"));
        assert!(help(&s, Reach::Internet, "No response").unwrap().contains("invite again"));
        s.playit_address = "name.joinmc.link:12345".into();
        s.use_playit = true;
        assert_eq!(Reach::of(&s, true, true), Reach::Tunnel, "the invite has the address of the tunnel");
        assert!(help(&s, Reach::Tunnel, "No response").unwrap().contains("UDP port 27017"));

        // Once others get in, the server is not to blame.
        let said = |reach| no_response(27017, reach, Some("Friends get in."));
        for reach in [Reach::Internet, Reach::Tunnel] {
            assert!(said(reach).starts_with("Friends get in. So the way to it is open"));
        }
        assert!(
            !said(Reach::Home).contains("Friends get in.") && said(Reach::Nowhere).contains("not running")
        );
    }

    #[test]
    fn the_server_list_is_a_way_in_only_for_a_server_that_is_in_it() {
        let mut s = Settings { server_name: "Ali's".into(), ..Default::default() };
        let console = |s: &Settings, reach| help(s, reach, "console does not open").unwrap();
        assert!(console(&s, Reach::Internet).contains("Or they open the server browser"));
        assert!(!console(&s, Reach::Home).contains("browser"));
        assert!(!console(&s, Reach::Tunnel).contains("browser"));
        s.listed = false;
        assert!(!console(&s, Reach::Internet).contains("browser"));
    }

    #[test]
    fn only_what_can_happen_on_this_server_is_listed() {
        let mut s = Settings { map: "zm_zod".into(), max_players: 4, ..Default::default() };
        assert_eq!(help(&s, Reach::Home, "password"), None, "no password is set");
        assert!(help(&s, Reach::Home, "Missing").unwrap().contains("Verify"), "everybody has this map");
        assert!(help(&s, Reach::Home, "full").unwrap().contains("room for 4"));
        assert!(!help(&s, Reach::Home, "clientfields").unwrap().contains("one of your script mods"));

        s.password = "brains".into();
        s.map = "zm_castle".into();
        s.max_players = 8;
        s.script_mods = vec!["one".into()];
        assert!(help(&s, Reach::Home, "password").is_some());
        let missing = help(&s, Reach::Home, "Missing").unwrap();
        assert!(missing.contains("\"Awakening\" (for Der Eisendrache)") && !missing.contains("Verify"));
        assert!(!help(&s, Reach::Home, "full").unwrap().contains("up to"));
        assert!(help(&s, Reach::Home, "clientfields").unwrap().contains("one of your script mods"));
    }
}
