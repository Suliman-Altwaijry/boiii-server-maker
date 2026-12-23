//! The addresses in the invites that the user copied last: the one for the
//! internet, and the one for the home network. Many providers give out a new
//! internet address every day, and routers a new home address now and then.
//! Whoever got the old invite cannot join then, and only the user can send
//! them the new one. The same goes for a password that was changed.

use crate::fsutil;
use crate::net::{Addr, AddrKind};
use crate::public::Opening;
use crate::server::{live, Env};
use sha2::{Digest, Sha256};
use std::net::SocketAddrV4;
use std::path::Path;

const INTERNET: &str = "last-invite.txt";
const HOME: &str = "last-home-invite.txt";
/// Not the password itself: what was one before is nobody's business.
const PASSWORD: &str = "last-invite-password.txt";

/// Behind an address that can look like one at home.
const IN_A_VPN: &str = " VPN";

/// The user has the invite with this address now. Without the note nothing is
/// lost but the hint, so an error is not told.
pub fn note(data_dir: &Path, address: &str, password: &str) {
    write(data_dir, INTERNET, address);
    note_password(data_dir, password);
}

/// Enough for an invite through a tunnel, whose address stays the same.
pub fn note_password(data_dir: &Path, password: &str) {
    write(data_dir, PASSWORD, &fingerprint(password));
}

fn fingerprint(password: &str) -> String {
    let all = Sha256::digest(format!("invite {password}"));
    all[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The same for an address of this PC, while the server is not public.
pub fn note_at_home(data_dir: &Path, address: &Addr, port: u16, password: &str) {
    let mut text = SocketAddrV4::new(address.ip, port).to_string();
    if matches!(address.kind, AddrKind::Vpn | AddrKind::Together(_)) {
        text.push_str(IN_A_VPN);
    }
    write(data_dir, HOME, &text);
    note_password(data_dir, password);
}

fn write(data_dir: &Path, file: &str, address: &str) {
    if last(data_dir, file).as_deref() != Some(address) {
        let _ = fsutil::write_whole(&data_dir.join(file), address);
    }
}

fn last(data_dir: &Path, file: &str) -> Option<String> {
    String::from_utf8(fsutil::read(&data_dir.join(file)).ok()?).ok()
}

/// The address that friends may still have, if the server is at another one
/// now. A tunnel keeps its address.
pub fn outdated(env: &Env, open: Option<&Opening>) -> Option<String> {
    let open = open.filter(|_| env.settings.tunnel_address().is_none())?;
    last(&env.data_dir, INTERNET).filter(|sent| *sent != open.address)
}

/// The same for a server that is not public. `port` is where it runs, and
/// `here` are the addresses of this PC.
pub fn outdated_at_home(env: &Env, port: u16, here: &[Addr]) -> Option<String> {
    let sent = last(&env.data_dir, HOME).filter(|_| env.settings.tunnel_address().is_none())?;
    let in_a_vpn = sent.ends_with(IN_A_VPN);
    let sent: SocketAddrV4 = sent.trim_end_matches(IN_A_VPN).trim().parse().ok()?;
    // Addresses in a VPN stay the same; one that is missing is switched off,
    // and the home address is of no use to those friends. Without a home
    // network nobody can join, and the old address may well come back.
    let mut at_home = here.iter().filter(|a| a.kind == AddrKind::Lan).peekable();
    let moved = !in_a_vpn
        && sent.ip().is_private()
        && at_home.peek().is_some()
        && at_home.all(|a| a.ip != *sent.ip());
    (moved || sent.port() != port).then(|| sent.to_string())
}

/// The running server has another password than the invite that friends have.
/// Without one, the old invite works as well.
pub fn has_old_password(env: &Env) -> bool {
    let now = live::met(env).password;
    !now.is_empty() && last(&env.data_dir, PASSWORD).is_some_and(|sent| sent != fingerprint(&now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Together;
    use crate::settings::Settings;

    #[test]
    fn an_invite_is_outdated_until_the_new_one_is_copied() {
        let tmp = tempfile::tempdir().unwrap();
        let mut env = Env::new(Settings::default(), tmp.path().to_path_buf(), Vec::new());
        let at = |address: &str| Opening { address: address.into(), port: 27017, mapping: None, vpn: false };
        let (monday, tuesday) = (at("51.235.8.110:27017"), at("51.235.9.4:27017"));
        assert_eq!(outdated(&env, Some(&monday)), None, "nobody has an invite yet");
        note(&env.data_dir, &monday.address, "");
        assert_eq!(outdated(&env, Some(&monday)), None);
        assert_eq!(outdated(&env, None), None, "not public");
        assert_eq!(outdated(&env, Some(&tuesday)).as_deref(), Some("51.235.8.110:27017"));
        // The port is a part of it.
        assert!(outdated(&env, Some(&at("51.235.8.110:27018"))).is_some());

        env.settings.playit_address = "abc.playit.gg:1234".into();
        env.settings.use_playit = true;
        assert_eq!(outdated(&env, Some(&tuesday)), None, "friends use the tunnel");
        env.settings.use_playit = false;
        note(&env.data_dir, &tuesday.address, "");
        assert_eq!(outdated(&env, Some(&tuesday)), None);
    }

    #[test]
    fn an_invite_with_another_password_is_outdated() {
        let tmp = tempfile::tempdir().unwrap();
        let with = |password: &str| {
            let settings = Settings { password: password.into(), ..Settings::default() };
            Env::new(settings, tmp.path().to_path_buf(), Vec::new())
        };
        assert!(!has_old_password(&with("brains")), "nobody has an invite yet");
        note(tmp.path(), "51.235.8.110:27017", "");
        assert!(has_old_password(&with("brains")), "there was none before");
        note_password(tmp.path(), "brains");
        assert!(!has_old_password(&with("brains")));
        assert!(has_old_password(&with("Brains")));
        assert!(!has_old_password(&with("")), "whoever sends one gets in, too");
        let kept = std::fs::read_to_string(tmp.path().join(PASSWORD)).unwrap();
        assert!(!kept.contains("brains") && kept.len() == 16);
    }

    #[test]
    fn an_invite_for_home_is_outdated_when_the_router_gave_another_address() {
        let tmp = tempfile::tempdir().unwrap();
        let mut env = Env::new(Settings::default(), tmp.path().to_path_buf(), Vec::new());
        let addr = |ip: &str, kind| Addr { adapter: String::new(), ip: ip.parse().unwrap(), kind };
        let (before, after) = (addr("192.168.1.20", AddrKind::Lan), addr("192.168.1.77", AddrKind::Lan));
        let (cable, vpn) =
            (addr("192.168.1.21", AddrKind::Lan), addr("26.1.2.3", AddrKind::Together(Together::Radmin)));
        let at_home = |env: &Env, port, here: &[&Addr]| {
            outdated_at_home(env, port, &here.iter().map(|a| (*a).clone()).collect::<Vec<_>>())
        };
        assert_eq!(at_home(&env, 27017, &[&after]), None, "nobody has an invite yet");

        note_at_home(&env.data_dir, &before, 27017, "");
        assert_eq!(at_home(&env, 27017, &[&cable, &before]), None, "one of two adapters");
        assert_eq!(at_home(&env, 27017, &[&after]).as_deref(), Some("192.168.1.20:27017"));
        assert_eq!(at_home(&env, 27017, &[]), None, "no network at the moment");
        assert_eq!(at_home(&env, 27017, &[&vpn]), None);
        assert!(at_home(&env, 27018, &[&before]).is_some(), "the server is on another port");
        // The invite for the internet is a matter of its own.
        let open = Opening { address: "51.235.8.110:27017".into(), port: 27017, mapping: None, vpn: false };
        assert_eq!(outdated(&env, Some(&open)), None);

        env.settings.playit_address = "abc.playit.gg:1234".into();
        env.settings.use_playit = true;
        assert_eq!(at_home(&env, 27017, &[&after]), None, "friends use the tunnel");
        env.settings.use_playit = false;
        note_at_home(&env.data_dir, &vpn, 27017, "");
        assert_eq!(at_home(&env, 27017, &[&after]), None, "the VPN is only switched off");
        note_at_home(&env.data_dir, &addr("10.147.17.5", AddrKind::Together(Together::ZeroTier)), 27017, "");
        assert_eq!(at_home(&env, 27017, &[&after]), None, "its address looks like one at home");
        assert_eq!(at_home(&env, 27018, &[&after]).as_deref(), Some("10.147.17.5:27017"));
    }
}
