//! The agent never works as root. Started with `sudo`, it goes on as its own user and keeps one
//! right: to open ports below 1024.

use std::fs;

use anyhow::{Context, Result, anyhow};
use rustix::process::{Resource, Rlimit, geteuid, getrlimit, setrlimit};
use rustix::thread::{
    CapabilitySet, CapabilitySets, Gid, Uid, set_capabilities, set_keep_capabilities,
    set_no_new_privs, set_thread_groups, set_thread_res_gid, set_thread_res_uid,
};

/// Made by `install.sh`, with a group of the same name.
pub const NAME: &str = "siphon-agent";
/// Each open connection is a file, and the agent takes 2,000 of them.
const FILES: u64 = 65_536;

/// Gives up root for good, in this thread and in those that it starts from now on.
pub fn give_up_root() -> Result<()> {
    if !geteuid().is_root() {
        return Ok(());
    }
    let (uid, gid) = own()?.ok_or_else(|| {
        anyhow!(
            "There is no user {NAME} on this machine. Install the agent with the command that \
             SIPHON shows for a new agent."
        )
    })?;
    let (uid, gid) = (Uid::from_raw(uid), Gid::from_raw(gid));
    let ports = CapabilitySet::NET_BIND_SERVICE;
    let rights = CapabilitySets {
        effective: ports,
        permitted: ports,
        inheritable: CapabilitySet::empty(),
    };
    set_keep_capabilities(true)
        .and_then(|()| set_thread_groups(&[gid]))
        .and_then(|()| set_thread_res_gid(gid, gid, gid))
        .and_then(|()| set_thread_res_uid(uid, uid, uid))
        .and_then(|()| set_capabilities(None, rights))
        .and_then(|()| set_no_new_privs(true))
        .with_context(|| format!("The agent cannot go on as the user {NAME}"))
}

/// The numbers of the agent's own user and group, if this machine has them.
pub fn own() -> Result<Option<(u32, u32)>> {
    let users = fs::read_to_string("/etc/passwd").context("/etc/passwd cannot be read")?;
    Ok(find(&users, NAME))
}

pub fn has_group() -> Result<bool> {
    let groups = fs::read_to_string("/etc/group").context("/etc/group cannot be read")?;
    Ok(groups.lines().any(|l| l.split(':').next() == Some(NAME)))
}

/// The number of a user and of their group. Root is nobody to go on as.
fn find(users: &str, name: &str) -> Option<(u32, u32)> {
    let line = users.lines().find(|l| l.split(':').next() == Some(name))?;
    let mut fields = line.split(':').skip(2);
    let uid = fields.next()?.parse().ok()?;
    let gid = fields.next()?.parse().ok()?;
    (uid != 0 && gid != 0).then_some((uid, gid))
}

/// Shells usually start programs with 1,024 open files at most, but let them ask for more.
pub fn allow_many_files() {
    let now = getrlimit(Resource::Nofile);
    let wanted = now.maximum.map_or(FILES, |most| most.min(FILES));
    if now.current.is_some_and(|current| current < wanted) {
        let more = Rlimit {
            current: Some(wanted),
            maximum: now.maximum,
        };
        if let Err(e) = setrlimit(Resource::Nofile, more) {
            tracing::warn!("the number of open files stays limited: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_own_user_is_found() {
        let users = "root:x:0:0:root:/root:/bin/bash\n\
                     siphon-agent2:x:7:7::/:/bin/sh\n\
                     siphon-agent:x:998:997::/var/lib/siphon-agent:/usr/sbin/nologin\n";
        assert_eq!(find(users, NAME), Some((998, 997)));
        assert_eq!(find(users, "root"), None);
        assert_eq!(find(users, "nobody"), None);
        assert_eq!(find("siphon-agent:x:broken", NAME), None);
    }
}
