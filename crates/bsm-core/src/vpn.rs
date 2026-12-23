//! Notices a VPN that is switched on while the server is public. From then on
//! friends on the internet cannot get in, and nothing else would say so.

use crate::net;
use crate::public::Opening;
use std::net::Ipv4Addr;

#[derive(Debug, Default)]
pub(crate) struct Watch {
    /// This PC's address on its way to the internet at the last look.
    from: Option<Ipv4Addr>,
    /// The VPN that was told about.
    told: Option<String>,
}

impl Watch {
    /// `here`: this PC's address, None without a network. `vpn` finds the one
    /// that is in the way. Gives what is worth telling.
    pub fn look(
        &mut self,
        open: Option<&Opening>,
        here: Option<Ipv4Addr>,
        vpn: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        if !open.is_some_and(|open| open.is_direct() && !open.vpn) {
            *self = Watch::default();
            return None;
        }
        if here.is_none() || here == self.from {
            return None;
        }
        self.from = here;
        let before = std::mem::replace(&mut self.told, vpn());
        match (before, &self.told) {
            (None, Some(name)) => Some(format!("ERROR: {}.", net::why_vpn_is_in_the_way(name))),
            (Some(name), None) => Some(format!(
                "The VPN (\"{name}\") is out of the way, so friends can reach the server over the internet again."
            )),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_once_that_a_vpn_came_and_that_it_is_gone() {
        const HOME: Option<Ipv4Addr> = Some(Ipv4Addr::new(192, 168, 1, 20));
        const AWAY: Option<Ipv4Addr> = Some(Ipv4Addr::new(10, 5, 0, 2));
        let open =
            |address: &str| Opening { address: address.into(), port: 27017, mapping: None, vpn: false };
        let direct = open("51.235.8.110:27017");
        let nord = || Some("NordLynx".to_string());
        let not_asked = || panic!("nothing has changed");
        let mut watch = Watch::default();
        assert_eq!(watch.look(Some(&direct), HOME, || None), None);
        assert_eq!(watch.look(Some(&direct), HOME, not_asked), None);
        let said = watch.look(Some(&direct), AWAY, nord).unwrap();
        assert!(said.starts_with("ERROR: ") && said.contains("\"NordLynx\""), "{said}");
        assert_eq!(watch.look(Some(&direct), AWAY, not_asked), None);
        assert_eq!(watch.look(Some(&direct), None, not_asked), None, "it connects again");
        let said = watch.look(Some(&direct), HOME, || None).unwrap();
        assert!(said.contains("again") && !said.contains("ERROR"), "{said}");

        // It was there when the server went public, or does not matter.
        let with_it = Opening { vpn: true, ..direct.clone() };
        assert_eq!(watch.look(Some(&with_it), AWAY, not_asked), None);
        assert_eq!(watch.look(Some(&open("x.joinmc.link:1")), AWAY, not_asked), None);
        assert_eq!(watch.look(None, AWAY, not_asked), None);
        // Whoever takes over the care of the server says it, too.
        assert!(Watch::default().look(Some(&direct), AWAY, nord).is_some());
    }
}
