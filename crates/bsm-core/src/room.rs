//! Room on the drives that the server writes to. When one is full, the game
//! cannot save its round, and nothing in the game says so.

use crate::fsutil::{free_space, size_text};
use crate::server::Env;
use std::path::Path;
use std::time::{Duration, Instant};

const MB: u64 = 1024 * 1024;
/// Below each of these somebody is told, once.
const LITTLE: [u64; 2] = [1024 * MB, 200 * MB];
/// Room is known to be back only from here on, so that nobody is told again
/// each time a file comes or goes.
const ENOUGH: u64 = 2048 * MB;
/// Drives do not fill up from one look to the next.
const EVERY: Duration = Duration::from_secs(60);

/// What to tell somebody whose drive is nearly full. None: there is room.
pub fn little(env: &Env) -> Option<String> {
    let (drive, free) = fullest(env, free_space)?;
    (free < LITTLE[0]).then(|| describe(&drive, free))
}

fn describe(drive: &str, free: u64) -> String {
    format!(
        "Only {} are free on {drive}. When it is full, the game can no longer save its round, and the \
         server may stop. Make room there.",
        size_text(free)
    )
}

/// The drive with the least room of those that the server and this program
/// write to, such as `drive C:`, and the bytes that are free there.
fn fullest(env: &Env, free: impl Fn(&Path) -> Option<u64>) -> Option<(String, u64)> {
    let of = |folder: &Path| free(folder).map(|free| (name(folder), free));
    [&env.server_dir, &env.data_dir].into_iter().filter_map(|f| of(f)).min_by_key(|(_, free)| *free)
}

fn name(folder: &Path) -> String {
    let text = folder.display().to_string();
    match text.strip_prefix(r"\\?\").unwrap_or(&text).split_once(':') {
        Some((letter, _)) if letter.len() == 1 => format!("drive {}:", letter.to_uppercase()),
        _ => format!("the drive of {text}"),
    }
}

/// Tells it while the server runs.
#[derive(Debug, Default)]
pub struct Watch {
    looked: Option<Instant>,
    /// How many of the marks in `LITTLE` were told.
    told: usize,
}

impl Watch {
    pub fn look(&mut self, env: &Env, now: Instant) -> Option<String> {
        self.look_with(env, now, free_space)
    }

    fn look_with(&mut self, env: &Env, now: Instant, free: impl Fn(&Path) -> Option<u64>) -> Option<String> {
        if self.looked.is_some_and(|at| now.duration_since(at) < EVERY) {
            return None;
        }
        self.looked = Some(now);
        let (drive, free) = fullest(env, free)?;
        let below = LITTLE.iter().filter(|mark| free < **mark).count();
        if free >= ENOUGH {
            self.told = 0;
        }
        if below <= self.told {
            return None;
        }
        self.told = below;
        Some(describe(&drive, free))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn a_drive_that_fills_up_is_told_twice() {
        let settings = Settings { server_dir: Some(r"e:\games\server".into()), ..Settings::default() };
        let env = Env::new(settings, r"C:\Users\x\data".into(), Vec::new());
        let (mut watch, mut now) = (Watch::default(), Instant::now());
        // The free megabytes on E: and on C:.
        let mut look = |e: u64, c: u64| {
            now += EVERY;
            let free = move |folder: &Path| Some(if folder.starts_with(r"e:\") { e * MB } else { c * MB });
            watch.look_with(&env, now, free)
        };
        assert_eq!(look(90_000, 5000), None);
        let first = look(900, 5000).unwrap();
        assert!(first.starts_with("Only 900 MB are free on drive E:. When it is full"), "{first}");
        assert_eq!(look(1100, 5000), None);
        assert_eq!(look(800, 5000), None, "known already");
        assert!(look(800, 150).unwrap().starts_with("Only 150 MB are free on drive C:."));
        assert_eq!(look(800, 0), None);
        // There was room again.
        assert_eq!(look(3000, 3000), None);
        assert!(look(3000, 1000).is_some());
    }

    #[test]
    fn looks_once_a_minute_and_never_guesses() {
        let env = Env::new(Settings::default(), r"\\nas\share\data".into(), Vec::new());
        let (mut watch, now) = (Watch::default(), Instant::now());
        assert_eq!(watch.look_with(&env, now, |_| None), None, "the drive does not say");
        let soon = now + Duration::from_secs(2);
        assert_eq!(watch.look_with(&env, soon, |_| Some(0)), None);
        assert!(watch.look_with(&env, now + EVERY, |_| Some(0)).unwrap().contains(r"the drive of \\nas\"));
        assert_eq!(name(Path::new(r"\\?\d:\x")), "drive D:");
    }
}
