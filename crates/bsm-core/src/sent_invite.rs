//! The internet address in the invite that the user copied last. Many
//! providers give out a new one every day; whoever got the old invite cannot
//! join then, and only the user can send them the new one.

use crate::fsutil;
use crate::public::Opening;
use crate::server::Env;
use std::path::{Path, PathBuf};

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("last-invite.txt")
}

/// The user has the invite with this address now. Without the note nothing is
/// lost but the hint, so an error is not told.
pub fn note(data_dir: &Path, address: &str) {
    if last(data_dir).as_deref() != Some(address) {
        let _ = fsutil::write_whole(&file(data_dir), address);
    }
}

fn last(data_dir: &Path) -> Option<String> {
    String::from_utf8(fsutil::read(&file(data_dir)).ok()?).ok()
}

/// The address that friends may still have, if the server is at another one
/// now. A tunnel keeps its address.
pub fn outdated(env: &Env, open: Option<&Opening>) -> Option<String> {
    let open = open.filter(|_| env.settings.tunnel_address().is_none())?;
    last(&env.data_dir).filter(|sent| *sent != open.address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn an_invite_is_outdated_until_the_new_one_is_copied() {
        let tmp = tempfile::tempdir().unwrap();
        let mut env = Env::new(Settings::default(), tmp.path().to_path_buf(), Vec::new());
        let at = |address: &str| Opening { address: address.into(), port: 27017, mapping: None };
        let (monday, tuesday) = (at("51.235.8.110:27017"), at("51.235.9.4:27017"));
        assert_eq!(outdated(&env, Some(&monday)), None, "nobody has an invite yet");
        note(&env.data_dir, &monday.address);
        assert_eq!(outdated(&env, Some(&monday)), None);
        assert_eq!(outdated(&env, None), None, "not public");
        assert_eq!(outdated(&env, Some(&tuesday)).as_deref(), Some("51.235.8.110:27017"));
        // The port is a part of it.
        assert!(outdated(&env, Some(&at("51.235.8.110:27018"))).is_some());

        env.settings.playit_address = "abc.playit.gg:1234".into();
        env.settings.use_playit = true;
        assert_eq!(outdated(&env, Some(&tuesday)), None, "friends use the tunnel");
        env.settings.use_playit = false;
        note(&env.data_dir, &tuesday.address);
        assert_eq!(outdated(&env, Some(&tuesday)), None);
    }
}
