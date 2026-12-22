//! What a release needs besides the files: one version number everywhere, and
//! notes that come from the changelog.

use std::fs;
use std::path::Path;

const UNRELEASED: &str = "## Unreleased";

/// How to get it, above the list of changes.
const DOWNLOAD: &str = "\
**`BoiiiServerMakerSetup.exe`** installs the program for your Windows account and needs no administrator rights. \
Run it over an older version to update that: your settings stay.

**`BoiiiServerMaker-portable.zip`** runs from any folder: unpack it and start `BoiiiServerMaker.exe`.

The programs are not code-signed, so Windows may say \"Windows protected your PC\": **More info > Run anyway**. \
`SHA256SUMS.txt` has the checksums. You need Black Ops III on Steam; no game files are included.
";

fn read(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text.replace("\r\n", "\n"))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// `0.52.0`: what the program can compare (see `bsm_core::update`).
fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    let number = |p: &&str| p.parse::<u32>().is_ok_and(|n| n.to_string() == **p);
    parts.len() == 3 && parts.iter().all(number)
}

/// The part of the changelog below this heading.
fn section<'a>(changelog: &'a str, heading: &str) -> Option<&'a str> {
    let start = changelog.lines().scan(0, |at, line| {
        let here = *at;
        *at += line.len() + 1;
        Some((here, line))
    });
    let (start, _) = start.into_iter().find(|(_, line)| line.trim_end() == heading)?;
    let rest = &changelog[(start + heading.len()).min(changelog.len())..];
    Some(rest.split("\n## ").next().unwrap_or(rest).trim())
}

/// The text of the release on GitHub, for the version in `Cargo.toml`.
pub fn notes(root: &Path) -> Result<String, String> {
    notes_for(env!("CARGO_PKG_VERSION"), &read(&root.join("CHANGELOG.md"))?)
}

fn notes_for(version: &str, changelog: &str) -> Result<String, String> {
    if section(changelog, UNRELEASED).is_some_and(|changes| !changes.is_empty()) {
        return Err(format!(
            "CHANGELOG.md has changes under \"Unreleased\", which are not in {version}. Give them a version \
             first: cargo xtask version NUMBER"
        ));
    }
    let changes = section(changelog, &format!("## {version}")).filter(|changes| !changes.is_empty());
    let changes = changes.ok_or_else(|| format!("CHANGELOG.md says nothing about version {version}."))?;
    Ok(format!("{DOWNLOAD}\n{changes}\n"))
}

/// Gives the next release its number: in `Cargo.toml`, `Cargo.lock`, the
/// README and the changelog.
pub fn set_version(root: &Path, new: &str) -> Result<(), String> {
    let old = env!("CARGO_PKG_VERSION");
    let files = ["Cargo.toml", "Cargo.lock", "README.md", "CHANGELOG.md"].map(|name| root.join(name));
    let [toml, lock, readme, changelog] = &files;
    let texts = [
        renumbered_toml(&read(toml)?, old, new)?,
        renumbered_lock(&read(lock)?, old, new)?,
        replaced_once(&read(readme)?, &format!("**Version:** {old} "), &format!("**Version:** {new} "))?,
        released(&read(changelog)?, new)?,
    ];
    for (file, text) in files.iter().zip(texts) {
        write(file, &text)?;
    }
    Ok(())
}

fn replaced_once(text: &str, old: &str, new: &str) -> Result<String, String> {
    match text.matches(old).count() {
        1 => Ok(text.replace(old, new)),
        n => Err(format!("\"{old}\" is there {n} times instead of once")),
    }
}

fn renumbered_toml(text: &str, old: &str, new: &str) -> Result<String, String> {
    if !is_version(new) || !bsm_core::update::is_newer(new, old) {
        return Err(format!("{new} is not a version after {old}. It takes three numbers, such as 0.52.0"));
    }
    replaced_once(text, &format!("\nversion = \"{old}\"\n"), &format!("\nversion = \"{new}\"\n"))
}

/// Only this project's own packages, which have no source.
fn renumbered_lock(text: &str, old: &str, new: &str) -> Result<String, String> {
    let mut changed = 0;
    let packages = text.split("[[package]]").map(|package| {
        let version = format!("\nversion = \"{old}\"\n");
        if package.contains("\nsource = ") || !package.contains(&version) {
            return package.to_string();
        }
        changed += 1;
        package.replace(&version, &format!("\nversion = \"{new}\"\n"))
    });
    let text = packages.collect::<Vec<_>>().join("[[package]]");
    if changed == 4 {
        Ok(text)
    } else {
        Err(format!("Cargo.lock has {changed} packages of this project instead of 4"))
    }
}

fn released(changelog: &str, new: &str) -> Result<String, String> {
    if section(changelog, UNRELEASED).is_none_or(str::is_empty) {
        return Err("CHANGELOG.md has no changes under \"Unreleased\".".into());
    }
    replaced_once(changelog, &format!("{UNRELEASED}\n"), &format!("## {new}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGELOG: &str =
        "# Changelog\n\n## Unreleased\n\n**New**\n\n- Zombies.\n\n## 0.51.0\n\n- First.\n";

    #[test]
    fn the_notes_are_the_changes_of_this_version() {
        let error = notes_for("0.51.0", CHANGELOG).unwrap_err();
        assert!(error.contains("Unreleased"), "{error}");
        let changelog = released(CHANGELOG, "0.52.0").unwrap();
        let notes = notes_for("0.52.0", &changelog).unwrap();
        assert!(notes.starts_with("**`BoiiiServerMakerSetup.exe`**") && notes.ends_with("- Zombies.\n"));
        assert!(!notes.contains("First") && !notes.contains("## "));
        assert!(notes_for("0.51.0", &changelog).unwrap().ends_with("- First.\n"));
        assert!(notes_for("0.53.0", &changelog).is_err());
        assert!(released(&changelog, "0.53.0").is_err(), "nothing new");
    }

    #[test]
    fn the_version_changes_everywhere_or_nowhere() {
        let toml = "[workspace.package]\nversion = \"0.51.0\"\nedition = \"2021\"\n";
        assert!(renumbered_toml(toml, "0.51.0", "0.52.0").unwrap().contains("version = \"0.52.0\""));
        for wrong in ["0.51.0", "0.50.9", "0.52", "v0.52.0", "0.52.0-beta", "0.052.0", ""] {
            assert!(renumbered_toml(toml, "0.51.0", wrong).is_err(), "{wrong}");
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let (now, next) = (env!("CARGO_PKG_VERSION"), "999.0.0");
        let lock = renumbered_lock(&read(&root.join("Cargo.lock")).unwrap(), now, next).unwrap();
        assert_eq!(lock.matches("version = \"999.0.0\"").count(), 4);
        let version = format!("**Version:** {now} ");
        assert!(replaced_once(&read(&root.join("README.md")).unwrap(), &version, "").is_ok());
        assert!(renumbered_toml(&read(&root.join("Cargo.toml")).unwrap(), now, next).is_ok());
    }
}
