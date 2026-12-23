//! `cargo xtask audit`: whether something that goes into the programs has a
//! known security hole. Asks <https://osv.dev>, which collects the notes of
//! RustSec and GitHub. It is told names and versions of packages, no more.

use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const BATCH: &str = "https://api.osv.dev/v1/querybatch";
const ONE: &str = "https://api.osv.dev/v1/vulns/";
const TARGET: &str = "x86_64-pc-windows-msvc";

type Package = (String, String);

/// `Err` only for what somebody has to see to: without an answer from the
/// website, a release goes on.
pub fn run(root: &Path) -> Result<(), String> {
    let packages = shipped(root)?;
    let ask = |address: &str, question: Option<&Value>| match curl(address, question) {
        Ok(answer) => Some(answer),
        Err(why) => {
            println!("Not checked: osv.dev gave no answer ({why}).");
            None
        }
    };
    let Some(answer) = ask(BATCH, Some(&question(&packages))) else { return Ok(()) };
    let mut holes = Vec::new();
    for ((name, version), id) in found(&packages, &answer)? {
        let Some(note) = ask(&format!("{ONE}{id}"), None) else { return Ok(()) };
        if is_a_hole(&note) {
            let what = note["summary"].as_str().unwrap_or("").trim();
            holes.push(format!("  {name} {version}: {what} (https://osv.dev/{id})"));
        }
    }
    if holes.is_empty() {
        println!("No known security hole in the {} packages of the programs.", packages.len());
        return Ok(());
    }
    Err(format!("known security holes. Try \"cargo update\" for these packages:\n{}", holes.join("\n")))
}

/// The packages from crates.io that are built into the programs for Windows.
fn shipped(root: &Path) -> Result<Vec<Package>, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let tree = Command::new(cargo)
        .current_dir(root)
        .args(["tree", "--locked", "-p", "bsm-app", "-p", "bsm-setup", "--target", TARGET])
        .args(["-e", "normal,build", "--prefix", "none", "--format", "{p}"])
        .output()
        .map_err(|e| format!("could not run cargo: {e}"))?;
    if !tree.status.success() {
        return Err(String::from_utf8_lossy(&tree.stderr).trim().to_string());
    }
    Ok(packages_in(&String::from_utf8_lossy(&tree.stdout)))
}

/// `zip v9.10.1`; behind one of this project's own is its folder.
fn packages_in(tree: &str) -> Vec<Package> {
    let one = |line: &str| {
        let (name, rest) = line.split_once(" v")?;
        let own = rest.contains('(') && !rest.contains("(proc-macro)") && !rest.ends_with("(*)");
        let version = rest.split(' ').next()?;
        (!own).then(|| (name.to_string(), version.to_string()))
    };
    let mut all: Vec<Package> =
        tree.lines().filter_map(one).filter(|(name, _)| !name.starts_with("bsm-")).collect();
    all.sort();
    all.dedup();
    all
}

fn question(packages: &[Package]) -> Value {
    let one = |(name, version): &Package| json!({"package": {"name": name, "ecosystem": "crates.io"}, "version": version});
    json!({"queries": packages.iter().map(one).collect::<Vec<_>>()})
}

/// The numbers of the notes about each package, in the order of the question.
fn found(packages: &[Package], answer: &Value) -> Result<Vec<(Package, String)>, String> {
    let results = answer["results"].as_array().filter(|results| results.len() == packages.len());
    let results = results.ok_or("osv.dev answered something else than expected")?;
    let ids = |result: &Value| -> Vec<String> {
        let notes = result["vulns"].as_array().into_iter().flatten();
        notes.filter_map(|note| note["id"].as_str().map(str::to_string)).collect()
    };
    let all = packages.iter().zip(results);
    Ok(all.flat_map(|(package, result)| ids(result).into_iter().map(|id| (package.clone(), id))).collect())
}

/// Some notes only say that nobody works on a package any more.
fn is_a_hole(note: &Value) -> bool {
    let affected = note["affected"].as_array();
    !affected.is_some_and(|all| {
        !all.is_empty() && all.iter().all(|one| one["database_specific"]["informational"].is_string())
    })
}

fn curl(address: &str, question: Option<&Value>) -> Result<Value, String> {
    let mut curl = Command::new("curl");
    curl.args([
        "--fail",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--max-time",
        "30",
        "--retry",
        "2",
    ]);
    if question.is_some() {
        curl.args(["--header", "Content-Type: application/json", "--data-binary", "@-"]);
    }
    let curl = curl.arg(address).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut curl = curl.map_err(|e| e.to_string())?;
    if let Some(mut input) = curl.stdin.take() {
        // One that has given up already says why below.
        let _ = input.write_all(question.map(Value::to_string).unwrap_or_default().as_bytes());
    }
    let out = curl.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_packages_of_others_are_asked_about() {
        let tree = "bsm-app v0.51.0 (C:\\x\\crates\\bsm-app)\nzip v9.10.1\npaste v1.0.15 (proc-macro)\n\
                    bsm-core v0.51.0 (C:\\x\\crates\\bsm-core)\nserde v1.0.2 (*)\nzip v9.10.1 (*)\n";
        let all = packages_in(tree);
        let names: Vec<&str> = all.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["paste", "serde", "zip"]);
        assert_eq!(all[2].1, "9.10.1");
        assert_eq!(question(&all)["queries"][2]["package"]["name"], "zip");
    }

    #[test]
    fn a_note_is_found_for_its_package() {
        let packages = [("a".to_string(), "1.0.0".to_string()), ("b".to_string(), "2.0.0".to_string())];
        let answer = json!({"results": [{}, {"vulns": [{"id": "RUSTSEC-1"}, {"id": "GHSA-2"}]}]});
        let found = found(&packages, &answer).unwrap();
        assert!(found.len() == 2 && found.iter().all(|((name, _), _)| name == "b"));
        assert_eq!(found[1].1, "GHSA-2");
        assert!(super::found(&packages, &json!({"results": [{}]})).is_err(), "one answer is missing");
    }

    #[test]
    fn a_package_without_an_owner_is_no_hole() {
        let note = |kind: Value| json!({"affected": [{"database_specific": {"informational": kind}}]});
        assert!(!is_a_hole(&note(json!("unmaintained"))));
        assert!(is_a_hole(&note(Value::Null)) && is_a_hole(&json!({})));
    }
}
