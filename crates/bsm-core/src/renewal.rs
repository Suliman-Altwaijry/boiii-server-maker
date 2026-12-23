//! When the router is asked again to keep the port of a public server open. It
//! forgets the port when it restarts, and sends it to the wrong address when
//! this PC gets another one.

use crate::public::Opening;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

/// While all is well.
const INTERVAL: Duration = Duration::from_secs(10 * 60);
/// After the first try that failed: a router takes a minute or two to start.
/// Then twice as long each time, up to the usual interval.
const RETRY: Duration = Duration::from_secs(60);
/// Between two tries when the network comes and goes.
const SETTLING: Duration = Duration::from_secs(15);

#[derive(Debug, Default)]
pub(crate) struct Renewal {
    asked: Option<Asked>,
    /// Tries since the router last answered.
    failed: u32,
    /// This PC had no way to the internet at the last look.
    offline: bool,
}

#[derive(Debug, Clone, Copy)]
struct Asked {
    when: Instant,
    /// The server's port.
    port: u16,
    /// This PC's address in the home network.
    from: Option<Ipv4Addr>,
}

impl Renewal {
    /// `port`: where the server is now. `here`: this PC's address, None
    /// without a network.
    pub fn is_due(&mut self, open: &Opening, port: u16, here: Option<Ipv4Addr>, now: Instant) -> bool {
        let Some(asked) = self.asked else {
            self.asked = Some(Asked { when: now, port: open.port, from: here });
            // Not when it was opened a moment ago. But nobody may have looked
            // after it since yesterday, or the PC started before its network.
            let old = open.mapping.as_ref().is_some_and(|m| !m.is_from_the_last(INTERVAL));
            return old || port != open.port;
        };
        self.offline |= here.is_none();
        let waited = now.saturating_duration_since(asked.when);
        let elsewhere = here.is_some() && (self.offline || here != asked.from);
        // Restarted on another port: ask at once, but not over and over.
        let moved = port != open.port && port != asked.port;
        moved || (elsewhere && waited >= SETTLING) || waited >= self.pause(open)
    }

    fn pause(&self, open: &Opening) -> Duration {
        if let Some(before) = self.failed.checked_sub(1) {
            return INTERVAL.min(RETRY * 2u32.pow(before.min(4)));
        }
        let lasts = open.mapping.as_ref().and_then(|m| m.renew_within()).map(Duration::from_secs);
        lasts.map_or(INTERVAL, |lasts| lasts.min(INTERVAL))
    }

    /// The router was asked. Gives what is worth telling: the first failure
    /// of several, and the end of them.
    pub fn asked(
        &mut self,
        port: u16,
        from: Option<Ipv4Addr>,
        now: Instant,
        answer: Result<(), String>,
    ) -> Option<String> {
        self.asked = Some(Asked { when: now, port, from });
        self.offline = from.is_none();
        let before = self.failed;
        match answer {
            Ok(()) => {
                self.failed = 0;
                (before > 0).then(|| "The router answers again and keeps the port open.".into())
            }
            Err(why) => {
                self.failed = before.saturating_add(1);
                (before == 0).then(|| {
                    format!(
                        "The router could not be asked to keep the port open ({why}). It is asked again in a \
                         minute, and after that less often."
                    )
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public::Mapping;
    use std::time::{SystemTime, UNIX_EPOCH};

    const HOME: Option<Ipv4Addr> = Some(Ipv4Addr::new(192, 168, 1, 20));
    const OTHER: Option<Ipv4Addr> = Some(Ipv4Addr::new(192, 168, 1, 77));

    fn open(lease: u32) -> Opening {
        let opened_at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let mapping = Mapping { external: 27017, opened_at, lease, way: Default::default(), to: None };
        Opening { address: "51.235.8.110:27017".into(), port: 27017, mapping: Some(mapping), vpn: false }
    }

    #[test]
    fn the_router_is_asked_again_in_time() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let (week, short) = (open(604_800), open(600));
        let mut renewal = Renewal::default();
        assert!(!renewal.is_due(&week, 27017, HOME, at(0)), "it was opened a moment ago");
        assert!(!renewal.is_due(&week, 27017, HOME, at(599)));
        assert!(renewal.is_due(&week, 27017, HOME, at(600)));
        assert!(renewal.is_due(&short, 27017, HOME, at(300)), "in the middle of its time");
        // Another port of the server: at once, and only once.
        assert!(renewal.is_due(&week, 27018, HOME, at(20)));
        assert_eq!(renewal.asked(27018, HOME, at(20), Ok(())), None);
        assert!(!renewal.is_due(&week, 27018, HOME, at(22)));
        assert!(Renewal::default().is_due(&week, 27018, HOME, at(0)));
        // Opened yesterday, and this window has just begun to look after it.
        let mut yesterday = week.clone();
        yesterday.mapping.as_mut().unwrap().opened_at -= 24 * 3600;
        assert!(Renewal::default().is_due(&yesterday, 27017, HOME, at(0)));
        let by_hand = Opening { mapping: None, ..yesterday };
        assert!(!Renewal::default().is_due(&by_hand, 27017, HOME, at(0)), "there is no router to ask");
    }

    #[test]
    fn a_new_address_or_a_lost_network_does_not_wait_ten_minutes() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let open = open(0);
        let mut renewal = Renewal::default();
        assert!(!renewal.is_due(&open, 27017, HOME, at(0)));
        assert!(!renewal.is_due(&open, 27017, OTHER, at(4)), "it may still change");
        assert!(renewal.is_due(&open, 27017, OTHER, at(16)));
        renewal.asked(27017, OTHER, at(16), Ok(()));
        assert!(!renewal.is_due(&open, 27017, OTHER, at(60)));

        // The router restarts: no network, then the same address as before.
        assert!(!renewal.is_due(&open, 27017, None, at(100)));
        assert!(renewal.is_due(&open, 27017, OTHER, at(140)));
        let said = renewal.asked(27017, OTHER, at(140), Err("it does not answer".into()));
        assert!(said.unwrap().contains("it does not answer"));
        assert!(!renewal.is_due(&open, 27017, OTHER, at(199)));
        assert!(renewal.is_due(&open, 27017, OTHER, at(200)));
        assert_eq!(renewal.asked(27017, OTHER, at(200), Err("still not".into())), None, "said once");
        assert!(
            !renewal.is_due(&open, 27017, OTHER, at(300)) && renewal.is_due(&open, 27017, OTHER, at(320))
        );
        assert!(renewal.asked(27017, OTHER, at(320), Ok(())).unwrap().contains("again"));
        assert!(
            !renewal.is_due(&open, 27017, OTHER, at(900)) && renewal.is_due(&open, 27017, OTHER, at(920))
        );

        for tries in 0..40 {
            renewal.asked(27017, OTHER, at(1000 + tries), Err("gone".into()));
        }
        assert_eq!(renewal.pause(&open), INTERVAL);
    }
}
