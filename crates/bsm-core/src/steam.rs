//! Finds Steam, its library folders and installed apps without assuming any
//! drive letter or install location.

use crate::paths::norm;
use crate::vdf;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const APP_BO3: u32 = 311210;
pub const APP_BO3_SERVER: u32 = 545990;
pub const SERVER_SUBDIR: &str = "UnrankedServer";
pub const SERVER_EXE: &str = "BlackOps3_UnrankedDedicatedServer.exe";

/// Steam install folders recorded in the registry (per-user and machine-wide).
/// `BSM_STEAM_DIR` replaces them for trials.
pub fn steam_roots() -> Vec<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;
    if let Some(other) = std::env::var_os("BSM_STEAM_DIR") {
        return vec![other.into()];
    }
    let mut out = Vec::new();
    let mut add = |hive, key: &str, value: &str| {
        if let Ok(k) = RegKey::predef(hive).open_subkey(key) {
            if let Ok(v) = k.get_value::<String, _>(value) {
                if !v.trim().is_empty() {
                    out.push(PathBuf::from(v.replace('/', "\\")));
                }
            }
        }
    };
    add(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath");
    add(HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath");
    add(HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath");
    out
}

/// All library folders reachable from the given Steam roots: the roots
/// themselves plus everything named in their `libraryfolders.vdf`.
pub fn libraries_from_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |p: PathBuf, out: &mut Vec<PathBuf>| {
        if p.join("steamapps").is_dir() && seen.insert(norm(&p)) {
            out.push(p);
        }
    };
    for root in roots {
        push(root.clone(), &mut out);
        for file in [
            root.join("steamapps").join("libraryfolders.vdf"),
            root.join("config").join("libraryfolders.vdf"),
        ] {
            if let Ok(text) = fs::read_to_string(&file) {
                for lib in vdf::library_paths(&text) {
                    push(lib, &mut out);
                }
            }
        }
    }
    out
}

/// Steam libraries on this PC. If the registry knows nothing (Steam removed,
/// or a copied library), common folder names are probed on every drive.
pub fn libraries() -> Vec<PathBuf> {
    let mut roots = steam_roots();
    let found = libraries_from_roots(&roots);
    if !found.is_empty() {
        return found;
    }
    for letter in b'C'..=b'Z' {
        let drive = PathBuf::from(format!("{}:\\", letter as char));
        if !drive.is_dir() {
            continue;
        }
        for rel in [
            "SteamLibrary",
            "Steam",
            r"Program Files (x86)\Steam",
            r"Program Files\Steam",
            r"Games\Steam",
            r"Games\SteamLibrary",
        ] {
            roots.push(drive.join(rel));
        }
    }
    libraries_from_roots(&roots)
}

/// Install folder of a Steam app, read from its manifest.
pub fn find_app(libraries: &[PathBuf], app_id: u32) -> Option<PathBuf> {
    for lib in libraries {
        let apps = lib.join("steamapps");
        let Ok(text) = fs::read_to_string(apps.join(format!("appmanifest_{app_id}.acf"))) else {
            continue;
        };
        if let Some(dir) = vdf::acf_installdir(&text) {
            let path = apps.join("common").join(dir);
            if path.is_dir() {
                return Some(path);
            }
        }
    }
    None
}

/// Where Steam notes down an app of a library, and how far its install is.
pub fn manifest(library: &Path, app_id: u32) -> PathBuf {
    library.join("steamapps").join(format!("appmanifest_{app_id}.acf"))
}

/// Folder of an app that Steam has begun to install and not finished.
pub fn unfinished_app(libraries: &[PathBuf], app_id: u32) -> Option<PathBuf> {
    const UNINSTALLED: u32 = 1;
    const FULLY_INSTALLED: u32 = 4;
    libraries.iter().find_map(|lib| {
        let apps = lib.join("steamapps");
        let text = fs::read_to_string(manifest(lib, app_id)).ok()?;
        let state: u32 = vdf::acf_value(&text, "StateFlags")?.parse().ok()?;
        let unfinished = state > UNINSTALLED && state & FULLY_INSTALLED == 0;
        unfinished.then(|| apps.join("common").join(vdf::acf_installdir(&text).unwrap_or_default()))
    })
}

/// How far Steam is with something.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    #[default]
    NotThere,
    Installing,
    Installed,
}

impl Install {
    /// The dedicated server tool.
    pub fn of_the_server(libraries: &[PathBuf]) -> Install {
        let found = find_steam_server(libraries);
        // The files of an unfinished install can be there already. Another
        // library can have a complete one.
        let in_there = |dir: &PathBuf| found.as_ref().is_none_or(|found| norm(found).starts_with(&norm(dir)));
        if unfinished_app(libraries, APP_BO3_SERVER).as_ref().is_some_and(in_there) {
            Install::Installing
        } else if found.is_some() {
            Install::Installed
        } else {
            Install::NotThere
        }
    }

    pub fn of_the_game(libraries: &[PathBuf]) -> Install {
        if unfinished_app(libraries, APP_BO3).is_some() {
            Install::Installing
        } else if find_game(libraries).is_some() {
            Install::Installed
        } else {
            Install::NotThere
        }
    }
}

/// The libraries that Steam's own notes name. Looks at no other drives.
pub fn noted_libraries() -> Vec<PathBuf> {
    libraries_from_roots(&steam_roots())
}

/// The Steam client is on this PC, and can be asked to install something.
pub fn has_client() -> bool {
    steam_roots().iter().any(|root| root.join("steam.exe").is_file())
}

pub fn is_game_dir(p: &Path) -> bool {
    p.join("zone").is_dir()
}

pub fn is_server_dir(p: &Path) -> bool {
    p.join(SERVER_EXE).is_file()
}

/// Black Ops III install folder.
pub fn find_game(libraries: &[PathBuf]) -> Option<PathBuf> {
    if let Some(p) = find_app(libraries, APP_BO3) {
        if is_game_dir(&p) {
            return Some(p);
        }
    }
    // Manifest missing (e.g. library copied by hand): look for the usual folder name.
    libraries
        .iter()
        .map(|l| l.join("steamapps").join("common").join("Call of Duty Black Ops III"))
        .find(|p| is_game_dir(p))
}

/// `UnrankedServer` folder of a dedicated server installed through Steam.
pub fn find_steam_server(libraries: &[PathBuf]) -> Option<PathBuf> {
    if let Some(p) = find_app(libraries, APP_BO3_SERVER) {
        let s = p.join(SERVER_SUBDIR);
        if is_server_dir(&s) {
            return Some(s);
        }
    }
    for lib in libraries {
        let Ok(rd) = fs::read_dir(lib.join("steamapps").join("common")) else {
            continue;
        };
        for entry in rd.flatten() {
            let s = entry.path().join(SERVER_SUBDIR);
            if is_server_dir(&s) {
                return Some(s);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_lib(root: &Path) {
        fs::create_dir_all(root.join("steamapps").join("common")).unwrap();
    }

    fn vdf_escape(p: &Path) -> String {
        p.to_string_lossy().replace('\\', "\\\\")
    }

    #[test]
    fn discovers_libraries_and_apps_anywhere() {
        let tmp = tempfile::tempdir().unwrap();
        let steam = tmp.path().join("Some Place").join("Steam");
        let lib2 = tmp.path().join("other drive").join("Lib");
        mk_lib(&steam);
        mk_lib(&lib2);
        fs::write(
            steam.join("steamapps").join("libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n\"0\"\n{{\n\"path\" \"{}\"\n}}\n\"1\"\n{{\n\"path\" \"{}\"\n}}\n\"2\"\n{{\n\"path\" \"Q:\\\\gone\"\n}}\n}}",
                vdf_escape(&steam),
                vdf_escape(&lib2)
            ),
        )
        .unwrap();

        let libs = libraries_from_roots(&[steam.clone(), steam.clone()]);
        assert_eq!(libs, vec![steam.clone(), lib2.clone()], "deduplicated, missing library dropped");

        // Game in the second library, found through its manifest.
        let game = lib2.join("steamapps").join("common").join("BO3 Custom Name");
        fs::create_dir_all(game.join("zone")).unwrap();
        fs::write(
            lib2.join("steamapps").join("appmanifest_311210.acf"),
            "\"AppState\"\n{\n\"appid\" \"311210\"\n\"installdir\" \"BO3 Custom Name\"\n}",
        )
        .unwrap();
        assert_eq!(find_game(&libs), Some(game));

        // Server without a manifest, found by scanning.
        assert_eq!(find_steam_server(&libs), None);
        let server = steam.join("steamapps").join("common").join("Whatever 545990").join(SERVER_SUBDIR);
        fs::create_dir_all(&server).unwrap();
        fs::write(server.join(SERVER_EXE), b"x").unwrap();
        assert_eq!(find_steam_server(&libs), Some(server));
    }

    #[test]
    fn nothing_found_is_not_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let libs = libraries_from_roots(&[tmp.path().join("nope")]);
        assert!(libs.is_empty());
        assert_eq!(find_game(&libs), None);
        assert_eq!(find_steam_server(&libs), None);
    }

    #[test]
    fn the_server_tool_comes_from_steam() {
        use Install::*;
        let tmp = tempfile::tempdir().unwrap();
        mk_lib(tmp.path());
        let libs = [tmp.path().to_path_buf()];
        let apps = tmp.path().join("steamapps");
        let note = |flags: u32| {
            let text = format!("\"AppState\"\n{{\n\"StateFlags\" \"{flags}\"\n\"installdir\" \"Tool\"\n}}");
            fs::write(apps.join("appmanifest_545990.acf"), text).unwrap();
        };
        assert_eq!(Install::of_the_server(&libs), NotThere);
        note(1026);
        assert_eq!(Install::of_the_server(&libs), Installing);
        // Steam moves the files into place before it is done with them.
        let folder = apps.join("common").join("Tool").join(SERVER_SUBDIR);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(SERVER_EXE), b"x").unwrap();
        assert_eq!(Install::of_the_server(&libs), Installing);
        note(4);
        assert_eq!(Install::of_the_server(&libs), Installed);

        assert_eq!(Install::of_the_game(&libs), NotThere, "that is another one");
    }

    #[test]
    fn an_install_that_steam_has_not_finished() {
        let tmp = tempfile::tempdir().unwrap();
        mk_lib(tmp.path());
        let libs = [tmp.path().to_path_buf()];
        let state = |flags: &str| {
            let text = format!("\"AppState\"\n{{\n{flags}\"installdir\" \"Server\"\n}}");
            fs::write(tmp.path().join("steamapps").join("appmanifest_545990.acf"), text).unwrap();
            unfinished_app(&libs, APP_BO3_SERVER)
        };
        assert_eq!(unfinished_app(&libs, APP_BO3_SERVER), None);
        let folder = tmp.path().join("steamapps").join("common").join("Server");
        assert_eq!(state("\"StateFlags\" \"1026\"\n"), Some(folder), "downloading");
        assert_eq!(state("\"StateFlags\" \"4\"\n"), None, "installed");
        assert_eq!(state("\"StateFlags\" \"6\"\n"), None, "installed, and an update is waiting");
        assert_eq!(state("\"StateFlags\" \"1\"\n"), None, "uninstalled");
        assert_eq!(state(""), None, "not said");
    }
}
