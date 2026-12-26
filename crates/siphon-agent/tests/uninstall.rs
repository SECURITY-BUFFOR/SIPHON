//! `siphon-agent uninstall` as somebody types it. What it removes needs root and a machine of its
//! own: scripts/install-test.sh tries that.

use std::path::Path;
use std::process::Command;

use rustix::process::geteuid;

fn uninstall(arguments: &[&str]) -> (bool, String) {
    let done = Command::new(env!("CARGO_BIN_EXE_siphon-agent"))
        .arg("uninstall")
        .args(arguments)
        .output()
        .unwrap();
    (
        done.status.success(),
        String::from_utf8(done.stderr).unwrap(),
    )
}

#[test]
fn another_folder_is_never_removed() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("agent.db"), "mine").unwrap();
    let (done, said) = uninstall(&["--folder", folder.path().to_str().unwrap()]);
    assert!(!done && said.contains("--folder"), "{said}");
    assert!(folder.path().join("agent.db").exists());
}

#[test]
fn it_says_that_it_needs_root() {
    // Root would lose the agent of this machine.
    if geteuid().is_root() {
        return;
    }
    let there = Path::new("/usr/local/bin/siphon-agent").exists();
    let (done, said) = uninstall(&[]);
    assert!(
        !done && said.contains("sudo siphon-agent uninstall"),
        "{said}"
    );
    assert_eq!(
        Path::new("/usr/local/bin/siphon-agent").exists(),
        there,
        "nothing was removed"
    );
}
