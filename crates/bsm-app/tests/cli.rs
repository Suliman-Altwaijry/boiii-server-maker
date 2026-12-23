//! `bsm.exe` as a terminal runs it.

use std::process::{Command, Stdio};

/// As in `bsm start | findstr /m RUNNING`: after the first match nobody reads
/// on. What the command does must not stop there.
#[test]
fn a_command_ends_its_work_when_nobody_reads_on() {
    let data = std::env::temp_dir().join(format!("bsm-nobody-reads-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let mut bsm = Command::new(env!("CARGO_BIN_EXE_bsm"))
        .arg("help")
        .env("BSM_DATA_DIR", &data)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop((bsm.stdout.take(), bsm.stderr.take()));
    let ended = bsm.wait().unwrap();
    let _ = std::fs::remove_dir_all(&data);
    assert!(ended.success(), "{ended}");
}
