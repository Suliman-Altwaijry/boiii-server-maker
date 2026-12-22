//! What a window remembers of the server that it watches.

use super::*;

/// What a window saw of a server: an error is in its log, but not how long it
/// has been loading, or that it was there a moment ago.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pid: u32,
    /// Its first map came up.
    pub up: bool,
    /// Since when it has had no map.
    pub silent: Instant,
}

impl Seen {
    pub fn next(before: Option<Seen>, status: &Status, now: Instant) -> Option<Seen> {
        let up = status.state == State::Running;
        match status.pid {
            Some(pid) => match before.filter(|seen| seen.pid == pid) {
                Some(seen) if !up => Some(seen),
                _ => Some(Seen { pid, up, silent: now }),
            },
            // Gone. There is no log of a server that was stopped on purpose.
            None => before.filter(|_| status.log.is_some()),
        }
    }

    /// Why nobody can join, although no error says so: the map may never come
    /// up, or the server is gone.
    pub fn trouble(&self, status: &Status, now: Instant) -> Option<String> {
        let waited = now.saturating_duration_since(self.silent);
        // From one map to the next it is silent as well, and has players.
        let changing = self.up && waited < Duration::from_secs(60);
        status.closed(!self.up).or_else(|| status.trouble(waited).filter(|_| !changing))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_remembers_a_server_until_it_is_stopped_on_purpose() {
        let status = |state: State, pid: Option<u32>, log: Option<&str>| Status {
            state,
            pid,
            port: 27017,
            managed: true,
            info: Default::default(),
            log: log.map(Into::into),
            stopped_by: None,
            warnings: Vec::new(),
        };
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let log = Some("server-1.log");
        let (loading, up) = (status(State::Starting, Some(1), log), status(State::Running, Some(1), log));
        let (gone, stopped) = (status(State::Stopped, None, log), status(State::Stopped, None, None));
        assert_eq!(Seen::next(None, &gone, at(0)), None, "it was gone before this window was opened");

        let seen = Seen::next(None, &loading, at(0));
        let seen = Seen::next(seen, &loading, at(30));
        assert_eq!(seen, Some(Seen { pid: 1, up: false, silent: at(0) }));
        assert_eq!(Seen::next(seen, &gone, at(31)), seen);
        // From one map to the next.
        let seen = Seen::next(seen, &up, at(40));
        let seen = Seen::next(seen, &loading, at(70));
        assert_eq!(seen, Some(Seen { pid: 1, up: true, silent: at(40) }));
        // The next server starts from the beginning.
        let next = Seen::next(seen, &status(State::Starting, Some(2), log), at(80));
        assert_eq!(next, Some(Seen { pid: 2, up: false, silent: at(80) }));
        assert_eq!(Seen::next(next, &stopped, at(90)), None);

        // A change of the map is no trouble for a minute.
        let long = |seen: Option<Seen>, seconds| seen.unwrap().trouble(&loading, at(seconds));
        let (new, changing) = (Seen::next(None, &loading, at(0)), Seen::next(None, &up, at(0)));
        assert!(long(new, 100).is_none() && long(new, 200).is_some());
        let warned = Status { warnings: vec!["Map 'x' was not found".into()], ..loading.clone() };
        assert!(new.unwrap().trouble(&warned, at(5)).is_some());
        assert!(changing.unwrap().trouble(&warned, at(50)).is_none());
        assert!(changing.unwrap().trouble(&warned, at(70)).is_some());
        let closed = |seen: Option<Seen>| seen.unwrap().trouble(&gone, at(5)).unwrap();
        assert!(closed(new).contains("while it was loading") && !closed(changing).contains("loading"));
        assert!(new.unwrap().trouble(&stopped, at(5)).is_none());
    }
}
