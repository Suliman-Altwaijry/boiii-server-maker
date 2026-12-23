//! Google's Material Icons (Apache License 2.0, `assets/icons/LICENSE.txt`),
//! as characters of the bundled icon font. Names and pictures:
//! <https://fonts.google.com/icons?icon.set=Material+Icons&icon.style=Rounded>

pub const HOST: char = '\u{e875}'; // dns
pub const CHEATS: char = '\u{ea28}'; // sports_esports
pub const FRIENDS: char = '\u{e7ef}'; // group
pub const AUTOMATION: char = '\u{ec20}'; // auto_mode
pub const SETUP: char = '\u{e869}'; // build
pub const SCORES: char = '\u{ea23}'; // emoji_events
pub const LOG: char = '\u{ef6e}'; // receipt_long
pub const PUBLIC: char = '\u{e80b}'; // public
pub const PUBLIC_OFF: char = '\u{f1ca}'; // public_off
pub const PLAY: char = '\u{e037}'; // play_arrow
pub const GAME: char = '\u{e338}'; // videogame_asset
pub const STOP: char = '\u{e047}'; // stop
pub const STAR: char = '\u{e838}'; // star
pub const COPY: char = '\u{f08a}'; // content_copy
pub const SEND: char = '\u{e163}'; // send
pub const KICK: char = '\u{ef66}'; // person_remove
pub const BAN: char = '\u{e14b}'; // block
pub const MAP: char = '\u{e55b}'; // map
pub const MOD: char = '\u{e87b}'; // extension
pub const TUNE: char = '\u{e429}'; // tune
pub const ROTATION: char = '\u{e040}'; // repeat
pub const SAVE: char = '\u{e161}'; // save
pub const PRESET: char = '\u{e866}'; // bookmark
pub const ADD: char = '\u{e145}'; // add
pub const UP: char = '\u{e316}'; // keyboard_arrow_up
pub const DOWN: char = '\u{e313}'; // keyboard_arrow_down
pub const CLOSE: char = '\u{e5cd}'; // close
pub const DELETE: char = '\u{e872}'; // delete
pub const SEARCH: char = '\u{e8b6}'; // search
pub const DONE: char = '\u{e86c}'; // check_circle
pub const ERROR: char = '\u{e000}'; // error
pub const WARNING: char = '\u{e002}'; // warning
pub const INFO: char = '\u{e88e}'; // info
pub const TODO: char = '\u{e836}'; // radio_button_unchecked
pub const DOWNLOAD: char = '\u{f090}'; // download
pub const FOLDER: char = '\u{e2c8}'; // folder_open
pub const REFRESH: char = '\u{e5d5}'; // refresh
pub const REPAIR: char = '\u{e3f3}'; // healing
pub const NETWORK: char = '\u{e1e2}'; // wifi_tethering
pub const TUNNEL: char = '\u{e62f}'; // vpn_lock
pub const CHAT: char = '\u{e0bf}'; // forum
pub const CLOCK: char = '\u{e8b5}'; // schedule
pub const ANNOUNCE: char = '\u{ef49}'; // campaign
pub const CONSOLE: char = '\u{eb8e}'; // terminal
pub const MEMORY: char = '\u{e322}'; // memory
pub const PERSON: char = '\u{e7fd}'; // person
pub const RESTART: char = '\u{f053}'; // restart_alt
pub const HISTORY: char = '\u{e889}'; // history
pub const PHONE: char = '\u{e32c}'; // smartphone
pub const CODE: char = '\u{ef6b}'; // qr_code
pub const UNDO: char = '\u{e166}'; // undo
pub const KILLS: char = '\u{e80e}'; // whatshot
pub const REPORT: char = '\u{e868}'; // bug_report
pub const OPEN: char = '\u{e89e}'; // open_in_new
pub const CONTINUE: char = '\u{e044}'; // skip_next
pub const SWAP: char = '\u{e8d4}'; // swap_horiz
pub const MAIL: char = '\u{e158}'; // mail
pub const KEY: char = '\u{e0da}'; // vpn_key
pub const SHIELD: char = '\u{e8e8}'; // verified_user
pub const SPEED: char = '\u{e9e4}'; // speed

#[cfg(test)]
mod tests {
    use eframe::egui::{epaint::text::Fonts, FontData, FontDefinitions, FontId};

    /// An icon that is not in the font would be an empty square.
    #[test]
    fn every_icon_is_in_the_font() {
        let family = crate::theme::icon_family();
        let mut fonts = FontDefinitions::empty();
        fonts.font_data.insert("icons".into(), FontData::from_static(crate::theme::ICON_FONT));
        fonts.families.insert(family.clone(), vec!["icons".into()]);
        let fonts = Fonts::new(1.0, 1024, fonts);
        let mut count = 0;
        for line in include_str!("icons.rs").lines().filter(|l| l.starts_with("pub const ")) {
            let code = line.split("\\u{").nth(1).and_then(|rest| rest.split('}').next()).unwrap();
            let icon = char::from_u32(u32::from_str_radix(code, 16).unwrap()).unwrap();
            assert!(fonts.has_glyph(&FontId::new(20.0, family.clone()), icon), "{line}");
            count += 1;
        }
        assert!(count > 40, "{count}");
    }
}
