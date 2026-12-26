//! Takes the agent off its machine: what `install.sh` put there and what the agent stored.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;
use std::thread;

use anyhow::{Context, Result, anyhow, bail};
use rustix::process::geteuid;

use crate::store::{self, RunLock, Store};
use crate::user;

/// Where `install.sh` puts them.
pub const FOLDER: &str = "/var/lib/siphon-agent";
const PROGRAM: &str = "/usr/local/bin/siphon-agent";

/// Removes the agent with its data, its user and its program. The program goes last, so after an
/// error the same command can go on.
pub fn uninstall(folder: &Path, discard: bool) -> Result<()> {
    if folder != Path::new(FOLDER) {
        bail!(
            "This removes the agent that the command from SIPHON installed, in {FOLDER}. \
             It takes no other --folder"
        );
    }
    if !geteuid().is_root() {
        bail!("Only root can remove the agent: sudo siphon-agent uninstall");
    }
    let there = |path: &Path| fs::symlink_metadata(path).is_ok();
    let has_account = user::own()?.is_some() || user::has_group()?;
    if !there(folder) && !has_account && !there(Path::new(PROGRAM)) {
        println!("There is no agent on this machine.");
        return Ok(());
    }
    let mut kept = false;
    if there(folder) {
        // Nobody starts the agent until it is gone.
        let _lock = look(folder, discard)?;
        kept = !store::remove(folder)?;
    }
    remove_account()?;
    remove_file(PROGRAM)?;
    println!("The agent is gone from this machine: its program, its data and its user.");
    if kept {
        println!("{FOLDER} is still there, because it holds something that is not the agent's.");
    }
    println!("If SIPHON still lists it: Agents, the agent, Remove agent.");
    Ok(())
}

/// Looks into the folder as the agent's own user: root should not open what somebody else can
/// write. Only the thread gives up root.
fn look(folder: &Path, discard: bool) -> Result<Option<RunLock>> {
    if user::own()?.is_none() {
        if discard {
            return Ok(None);
        }
        bail!(
            "{} is there, but not the user {}, so it is not clear whether results wait in it. {}",
            folder.display(),
            user::NAME,
            ANYWAY
        );
    }
    let folder = folder.to_path_buf();
    let looks = thread::spawn(move || {
        user::give_up_root()?;
        removable(&folder, discard)
    });
    let lock = looks
        .join()
        .map_err(|_| anyhow!("The agent's data cannot be read"))?;
    lock.map(Some)
}

const ANYWAY: &str = "To remove the agent anyway, and lose results that SIPHON does not have: \
                      sudo siphon-agent uninstall --discard-results";

/// Fails while the agent runs, and while it holds results that nobody else has.
fn removable(folder: &Path, discard: bool) -> Result<RunLock> {
    let lock = store::lock(folder)?;
    if discard {
        return Ok(lock);
    }
    let read = || {
        let store = Store::open(folder)?;
        Ok::<_, anyhow::Error>((store.held()?, store.identity()?))
    };
    let (held, identity) = read()
        .map_err(|e| anyhow!("It is not clear whether results wait here: {e:#}. {ANYWAY}"))?;
    if held > 0 {
        let results = if held == 1 { "result" } else { "results" };
        let server = identity.map_or_else(|| "SIPHON".into(), |i| i.server);
        bail!(
            "This machine holds {held} {results} that {server} does not have yet. Let the agent \
             deliver them first: sudo siphon-agent run\n{ANYWAY}"
        );
    }
    Ok(lock)
}

fn remove_account() -> Result<()> {
    if user::own()?.is_some() {
        run_one_of(&["userdel", "deluser"])?;
    }
    // Usually it went with the user.
    if user::has_group()? {
        run_one_of(&["groupdel", "delgroup"])?;
    }
    Ok(())
}

/// Which of them there is depends on the system.
fn run_one_of(programs: &[&str]) -> Result<()> {
    for program in programs {
        let done = match Command::new(program).arg(user::NAME).output() {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            done => done.with_context(|| format!("{program} cannot be started"))?,
        };
        if !done.status.success() {
            let said = String::from_utf8_lossy(&done.stderr);
            bail!("{program} {}: {}", user::NAME, said.trim());
        }
        return Ok(());
    }
    bail!("This system has no {}", programs.join(" and no "))
}

fn remove_file(path: &str) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(e).with_context(|| format!("{path} cannot be removed"))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use chrono::Utc;
    use siphon_protocol::identity::SigningKey;
    use siphon_protocol::message::EventKind;
    use uuid::Uuid;

    use super::*;
    use crate::store::{Identity, NewEvent, Store};

    fn agent_with(results: usize) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store
            .set_identity(&Identity {
                agent: Uuid::new_v4(),
                server: "https://siphon.example.com".into(),
                server_key: SigningKey::generate().public(),
                key: SigningKey::generate(),
                pin: None,
            })
            .unwrap();
        for _ in 0..results {
            let event = NewEvent {
                id: Uuid::new_v4(),
                engagement: Uuid::new_v4(),
                campaign: Uuid::new_v4(),
                person: Uuid::new_v4(),
                test: false,
                kind: EventKind::Submitted,
                stage: Uuid::new_v4(),
                at: Utc::now(),
                sealed: vec![3; 60],
                reaches: None,
            };
            store.add_events(&[event]).unwrap();
        }
        folder
    }

    fn refusal(folder: &tempfile::TempDir, discard: bool) -> String {
        format!("{:#}", removable(folder.path(), discard).err().unwrap())
    }

    #[test]
    fn results_that_only_the_agent_has_are_not_lost_by_accident() {
        removable(agent_with(0).path(), false).unwrap();
        let said = refusal(&agent_with(1), false);
        for part in [
            "1 result that https://siphon.example.com does not have",
            "sudo siphon-agent run",
            "--discard-results",
        ] {
            assert!(said.contains(part), "{said}");
        }
        assert!(refusal(&agent_with(3), false).contains("3 results that"));
        removable(agent_with(3).path(), true).unwrap();
    }

    #[test]
    fn a_running_agent_is_ended_first() {
        let folder = agent_with(0);
        let _runs = store::lock(folder.path()).unwrap();
        for discard in [false, true] {
            let said = refusal(&folder, discard);
            assert!(said.contains("is running"), "{said}");
        }
    }

    #[test]
    fn a_database_that_cannot_be_read_may_hold_results() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("agent.db"), "no database".repeat(100)).unwrap();
        let said = refusal(&folder, false);
        assert!(said.contains("--discard-results"), "{said}");
        removable(folder.path(), true).unwrap();
    }

    #[test]
    fn only_what_the_agent_stored_goes() {
        let folder = agent_with(1);
        let path = folder.path();
        let lock = removable(path, true).unwrap();
        fs::write(path.join("notes.txt"), "mine").unwrap();
        assert!(!store::remove(path).unwrap(), "the folder has to stay");
        let left: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["notes.txt"]);
        drop(lock);

        fs::remove_file(path.join("notes.txt")).unwrap();
        assert!(store::remove(path).unwrap());
        assert!(!path.exists());
        assert!(store::remove(path).unwrap(), "again does no harm");
    }
}
