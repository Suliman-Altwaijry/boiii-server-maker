//! `LICENSES.txt`, which goes with the programs: the license of this project
//! and those of everything that is built into them.

use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The packages that end up in the shipped programs.
const SHIPPED: [&str; 2] = ["bsm-app", "bsm-setup"];
const PLATFORM: &str = "x86_64-pc-windows-msvc";
const LINE: &str = "================================================================================";

/// For the few packages that name the MIT license, but come without its text.
const MIT: &str = "\
Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated \
documentation files (the \"Software\"), to deal in the Software without restriction, including without limitation \
the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and \
to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of \
the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO \
THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE \
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF \
CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS \
IN THE SOFTWARE.";

struct Library {
    name: String,
    version: String,
    license: String,
    authors: String,
    /// The texts that come with it.
    texts: Vec<String>,
}

impl Library {
    fn title(&self) -> String {
        format!("{} {}", self.name, self.version)
    }

    /// The MIT license is one of the ways to use it.
    fn is_mit(&self) -> bool {
        may_use(&self.license, "MIT")
    }
}

/// Whether the license is one that the user of the package may choose, so
/// that the others do not matter.
fn may_use(expression: &str, license: &str) -> bool {
    !expression.contains(" AND ")
        && expression.replace('/', " OR ").split(" OR ").any(|l| l.trim() == license)
}

pub fn text(root: &Path) -> Result<String, String> {
    let read = |path: PathBuf| fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()));
    let own = read(root.join("LICENSE"))?;
    let icons = read(root.join("assets").join("icons").join("LICENSE.txt"))?;
    let libraries = libraries(&metadata(root)?)?;
    Ok(write(&own, &icons, &libraries).replace("\r\n", "\n").replace('\n', "\r\n"))
}

fn metadata(root: &Path) -> Result<Value, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = Command::new(cargo)
        .current_dir(root)
        .args(["metadata", "--format-version", "1", "--locked", "--filter-platform", PLATFORM])
        .output()
        .map_err(|e| format!("could not run cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))
}

/// Everything that is linked into the shipped programs, by name. What only
/// helps to build or to test them is left out.
fn libraries(metadata: &Value) -> Result<Vec<Library>, String> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let word = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let packages: HashMap<String, Value> =
        list(&metadata["packages"]).into_iter().map(|p| (word(&p["id"]), p)).collect();
    let nodes: HashMap<String, Value> =
        list(&metadata["resolve"]["nodes"]).into_iter().map(|n| (word(&n["id"]), n)).collect();

    let is_shipped = |p: &Value| SHIPPED.contains(&word(&p["name"]).as_str());
    let mut next: Vec<String> =
        packages.iter().filter(|(_, p)| is_shipped(p)).map(|(id, _)| id.clone()).collect();
    if next.len() != SHIPPED.len() {
        return Err("cargo metadata does not know the shipped programs".into());
    }
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    while let Some(id) = next.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        for dependency in list(&nodes[&id]["deps"]) {
            if list(&dependency["dep_kinds"]).iter().any(|kind| kind["kind"].is_null()) {
                next.push(word(&dependency["pkg"]));
            }
        }
        let package = &packages[&id];
        // This project's own parts have no source elsewhere.
        if package["source"].is_null() {
            continue;
        }
        let license = word(&package["license"]);
        let manifest = PathBuf::from(word(&package["manifest_path"]));
        found.push(Library {
            texts: texts(manifest.parent().unwrap_or(&manifest), &license)?,
            name: word(&package["name"]),
            version: word(&package["version"]),
            authors: list(&package["authors"]).iter().map(word).collect::<Vec<_>>().join(", "),
            license,
        });
    }
    found.sort_by_key(|library| (library.name.to_lowercase(), library.version.clone()));
    Ok(found)
}

/// The license files of a package, and those of fonts in it.
fn texts(folder: &Path, license: &str) -> Result<Vec<String>, String> {
    let names = |folder: &Path, wanted: fn(&str) -> bool| -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .filter(|path| wanted(&path.file_name().unwrap_or_default().to_string_lossy().to_uppercase()))
            .collect();
        files.sort();
        files
    };
    let mut files = names(folder, |name| {
        ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT"]
            .iter()
            .any(|n| name.starts_with(n))
    });
    // With a choice of licenses, the shortest one is enough.
    let mit = |path: &PathBuf| path.to_string_lossy().to_uppercase().contains("LICENSE-MIT");
    if may_use(license, "MIT") && files.iter().any(mit) {
        files.retain(mit);
    }
    files.extend(names(&folder.join("fonts"), |name| name.ends_with(".TXT")));
    let read = |path: &PathBuf| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    files.iter().map(|path| Ok(String::from_utf8_lossy(&read(path)?).trim().to_string())).collect()
}

fn write(own: &str, icons: &str, libraries: &[Library]) -> String {
    let mut out = format!(
        "BOIII SERVER MAKER\n\n{}\n\n{LINE}\nMATERIAL ICONS, by Google\n\n{}\n\n{LINE}\nLIBRARIES\n\nThe programs \
         contain these libraries, unmodified. The source code of each one is at \
         https://crates.io/crates/NAME/VERSION. Where there is a choice of licenses, the MIT license is used.\n\n",
        own.trim(),
        icons.trim()
    );
    for library in libraries {
        out.push_str(&format!("  {} ({})\n", library.title(), library.license));
    }

    // The same text once, with everything that it is for.
    let mut by_text: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for library in libraries {
        let mut texts = library.texts.clone();
        if texts.is_empty() && library.is_mit() {
            let authors = if library.authors.is_empty() { "its authors" } else { &library.authors };
            texts.push(format!("Copyright (c) {authors}\n\n{MIT}"));
        }
        for text in texts {
            let same = text.split_whitespace().collect::<Vec<_>>().join(" ");
            by_text.entry(same).or_insert_with(|| (text, Vec::new())).1.push(library.title());
        }
    }
    let mut texts: Vec<_> = by_text.into_values().collect();
    texts.sort_by_key(|(_, users)| users[0].to_lowercase());
    for (text, users) in texts {
        out.push_str(&format!("\n{LINE}\n{}\n\n{text}\n", users.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_of_licenses_is_understood() {
        for yes in ["MIT", "MIT OR Apache-2.0", "Apache-2.0/MIT", "Zlib OR Apache-2.0 OR MIT"] {
            assert!(may_use(yes, "MIT"), "{yes}");
        }
        for no in ["Apache-2.0", "MPL-2.0", "Apache-2.0 AND MIT", "(MIT OR Apache-2.0) AND Unicode-3.0", ""] {
            assert!(!may_use(no, "MIT"), "{no}");
        }
    }

    #[test]
    fn every_library_is_named_and_no_license_is_missing() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let libraries = libraries(&metadata(root).unwrap()).unwrap();
        let named = |name: &str| libraries.iter().any(|library| library.name == name);
        assert!(named("eframe") && named("igd-next") && named("attohttpc"));
        assert!(!named("bsm-core") && !named("tempfile"), "neither our own nor for tests only");
        // Those without a text are under the MIT license, whose text is added,
        // or under one that another library brings along.
        let all: String = libraries.iter().flat_map(|l| l.texts.iter()).map(|t| t.to_lowercase()).collect();
        for library in libraries.iter().filter(|l| l.texts.is_empty() && !l.is_mit()) {
            let sign = match library.license.as_str() {
                "Apache-2.0" => "apache license",
                "BSL-1.0" => "boost software license",
                "CC0-1.0" => continue, // asks for nothing
                other => panic!("{} has no license text: {other}", library.title()),
            };
            assert!(all.contains(sign), "{}: {sign}", library.title());
        }
        let text = text(root).unwrap();
        assert!(text.contains("Copyright (c) 2026") && text.contains("Mozilla Public License"));
        assert!(!text.replace("\r\n", "").contains('\n'), "for Notepad");
    }
}
