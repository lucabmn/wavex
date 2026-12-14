//! A data folder is one owner's: a person's, or a team's.
//!
//! What a profile keeps of chats and agents sits under a root of its own
//! (`profiles/local`, `orgs/{org}/{owner}`), so a team's registry never
//! holds a person's rows. What is shared across those roots is the folder
//! itself: who is signed in, and the folders agents keep their files in,
//! which are named by the agent's id alone. So a computer becomes a team's
//! device only with a data folder that has nothing of a person's in it, and
//! when it stops being one, what the team's agents kept is put aside.
//!
//! Nothing here deletes anything.

use std::path::{Path, PathBuf};

use wavex_proto::{AGENT_MEMORY_DIR, AGENT_SKILLS_DIR, AGENT_WORKSPACES_DIR};

use super::MEMBERS_DIR;
use crate::EngineError;
use crate::profile::EngineProfile;

pub(crate) const SIGNED_IN: &str = "somebody is signed in to Wavex here";
pub(crate) const HOLDS_AN_ACCOUNT: &str = "it holds the chats of an account that was signed in here";
pub(crate) const HOLDS_LOCAL_WORK: &str = "it holds chats, projects, agents or groups made here without an account";
pub(crate) const HOLDS_AGENT_FOLDERS: &str = "it holds the folders somebody's agents keep their files in";

fn holds_anything(dir: &Path) -> std::io::Result<bool> {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => Ok(entries.next().transpose()?.is_some()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

/// The folders under `agents/` that are an agent's own. The same folder
/// holds the harnesses installed on this computer, which are nobody's.
fn agent_folders(data_dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(data_dir.join(AGENT_WORKSPACES_DIR)) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut folders = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if [AGENT_MEMORY_DIR, AGENT_SKILLS_DIR, MEMBERS_DIR].iter().any(|kept| path.join(kept).is_dir()) {
            folders.push(path);
        }
    }
    Ok(folders)
}

/// Whether the registry kept without an account has anything in it. A
/// computer Wavex was only ever started on has the store and no rows.
fn local_work(data_dir: &Path) -> Result<bool, EngineError> {
    let root = data_dir.join("profiles").join("local");
    if !root.join("docs.sqlite3").is_file() {
        return Ok(false);
    }
    let store = wavex_sync::DocsStore::open(&root)?;
    let Some(registry) = crate::workspace_host::load_registry(&store, "enrollment-check")? else {
        return Ok(false);
    };
    let rows = |error: wavex_doc::DocError| EngineError::Other(format!("the local workspace couldn't be read: {error}"));
    Ok(!registry.read_chats().map_err(rows)?.is_empty()
        || !registry.read_spaces().map_err(rows)?.is_empty()
        || !registry.read_agents().is_empty()
        || !registry.read_agent_groups().is_empty())
}

/// What of a person's (or of another team's) lies in `data_dir`, in words
/// that end "this data folder is somebody's: …". `the_teams_already` is a
/// computer that is this team's device now and is enrolled anew: the agent
/// folders on it are the team's.
fn somebody_elses(data_dir: &Path, org: &str, the_teams_already: bool) -> Result<Option<&'static str>, EngineError> {
    if data_dir.join("session.json").symlink_metadata().is_ok() {
        return Ok(Some(SIGNED_IN));
    }
    let own = EngineProfile::synced(data_dir, org, &wavex_proto::team::team_owner(org));
    let orgs = match std::fs::read_dir(data_dir.join("orgs")) {
        Ok(orgs) => Some(orgs),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.into()),
    };
    for org_dir in orgs.into_iter().flatten() {
        let org_dir = org_dir?.path();
        if !org_dir.is_dir() {
            continue;
        }
        for store in std::fs::read_dir(&org_dir)? {
            let store = store?.path();
            if store != own.store_root() && store.is_dir() && holds_anything(&store)? {
                return Ok(Some(HOLDS_AN_ACCOUNT));
            }
        }
    }
    if local_work(data_dir)? {
        return Ok(Some(HOLDS_LOCAL_WORK));
    }
    if !the_teams_already && !agent_folders(data_dir)?.is_empty() {
        return Ok(Some(HOLDS_AGENT_FOLDERS));
    }
    Ok(None)
}

/// Refuses to make a team's device of a data folder that is somebody's.
/// Nothing is changed either way: what lies there is its owner's to move.
pub(crate) fn refuse_somebody_elses(data_dir: &Path, org: &str, the_teams_already: bool) -> Result<(), EngineError> {
    let found = somebody_elses(data_dir, org, the_teams_already).map_err(|error| {
        EngineError::Other(format!(
            "couldn't check that the data folder {} holds nothing of a person's ({error}), so this computer wasn't \
             made a team's device. Nothing was changed",
            data_dir.display()
        ))
    })?;
    match found {
        None => Ok(()),
        Some(found) => Err(EngineError::Other(format!(
            "the data folder {} is somebody's already: {found}. A team's device needs a data folder with nothing \
             of a person's in it, so that nothing of theirs reaches the team. Nothing was changed or removed. Give \
             the team's device a folder of its own: set WAVEX_DATA_DIR to an empty folder, for this command and \
             for `wavex headless` after it",
            data_dir.display()
        ))),
    }
}

/// Where the folders of the team's agents wait while this computer is no
/// device of the team `org`.
fn aside_dir(data_dir: &Path, org: &str) -> PathBuf {
    let org: String =
        org.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }).collect();
    data_dir.join(format!("{AGENT_WORKSPACES_DIR}-of-team-{org}"))
}

/// Puts the folders of the team's agents aside, members' folders and all,
/// when this computer stops being the team's device: whoever uses it next
/// may name an agent as the team did, and must not find the team's files
/// in its folder. Returns where they went, when there were any.
pub(crate) fn put_team_folders_aside(data_dir: &Path, org: &str) -> Result<Option<PathBuf>, EngineError> {
    let folders = agent_folders(data_dir)?;
    if folders.is_empty() {
        return Ok(None);
    }
    let aside = aside_dir(data_dir, org);
    std::fs::create_dir_all(&aside)?;
    for folder in folders {
        let Some(name) = folder.file_name() else { continue };
        let mut to = aside.join(name);
        // One put aside before stays as it is: this one goes beside it.
        let mut again = 1;
        while to.symlink_metadata().is_ok() {
            again += 1;
            to = aside.join(format!("{}.{again}", name.to_string_lossy()));
        }
        std::fs::rename(&folder, &to)?;
    }
    Ok(Some(aside))
}

/// Outside what [`bring_team_folders_back`] restores on re-enrollment.
/// A former home may hold older files even if the agent later returns.
fn retired_dir(data_dir: &Path, org: &str, reason: &str) -> PathBuf {
    let aside = aside_dir(data_dir, org);
    let name = aside.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    data_dir.join(name.replacen("-of-team-", &format!("-{reason}-from-team-"), 1))
}

/// The ids of the agents whose own folders are here.
pub(crate) fn agent_folder_ids(data_dir: &Path) -> Vec<String> {
    agent_folders(data_dir)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|folder| Some(folder.file_name()?.to_string_lossy().into_owned()))
        .collect()
}

/// Puts the folder of an agent the team deleted aside, members' folders
/// and all: nothing of it is deleted, and nothing runs in it again. Returns
/// where it went, when it was there.
pub(crate) fn put_deleted_agent_aside(data_dir: &Path, org: &str, agent_id: &str) -> Result<Option<PathBuf>, EngineError> {
    put_agent_aside(data_dir, agent_id, retired_dir(data_dir, org, "deleted"))
}

pub(crate) fn put_moved_agent_aside(data_dir: &Path, org: &str, agent_id: &str) -> Result<Option<PathBuf>, EngineError> {
    put_agent_aside(data_dir, agent_id, retired_dir(data_dir, org, "moved"))
}

fn put_agent_aside(data_dir: &Path, agent_id: &str, aside: PathBuf) -> Result<Option<PathBuf>, EngineError> {
    let Some(folder) = crate::agents::workspace_dir(data_dir, agent_id) else {
        return Ok(None);
    };
    if !folder.is_dir() {
        return Ok(None);
    }
    std::fs::create_dir_all(&aside)?;
    let mut to = aside.join(agent_id);
    let mut again = 1;
    while to.symlink_metadata().is_ok() {
        again += 1;
        to = aside.join(format!("{agent_id}.{again}"));
    }
    std::fs::rename(&folder, &to)?;
    Ok(Some(to))
}

/// Brings back what [`put_team_folders_aside`] put away, when this computer
/// is the same team's device again. A folder that is there by now stays,
/// and so does the one put aside for it.
pub(crate) fn bring_team_folders_back(data_dir: &Path, org: &str) {
    let aside = aside_dir(data_dir, org);
    let Ok(entries) = std::fs::read_dir(&aside) else {
        return;
    };
    let agents = data_dir.join(AGENT_WORKSPACES_DIR);
    for entry in entries.flatten() {
        let to = agents.join(entry.file_name());
        if to.symlink_metadata().is_ok() {
            continue;
        }
        if let Err(error) = std::fs::create_dir_all(&agents).and_then(|()| std::fs::rename(entry.path(), &to)) {
            tracing::warn!(%error, folder = %entry.path().display(), "team device: an agent's folder wasn't brought back");
        }
    }
    // Gone only when nothing is left in it.
    let _ = std::fs::remove_dir(&aside);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(data: &Path) -> Option<String> {
        refuse_somebody_elses(data, "org_1", false).err().map(|error| error.to_string())
    }

    /// Every file under `dir`, with its size: what a check must leave as
    /// it found it.
    fn listing(dir: &Path) -> Vec<(PathBuf, u64)> {
        let mut found = Vec::new();
        let mut open = vec![dir.to_path_buf()];
        while let Some(at) = open.pop() {
            for entry in std::fs::read_dir(&at).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    open.push(path);
                } else {
                    found.push((path.strip_prefix(dir).unwrap().to_path_buf(), entry.metadata().unwrap().len()));
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_data_folder_with_nothing_of_a_persons_becomes_a_teams() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(refusal(data.path()), None);
        // What a computer has before anybody used Wavex on it: its own id,
        // the harnesses installed on it, the team's own store from before.
        std::fs::write(data.path().join("device-id"), "desk-before").unwrap();
        std::fs::create_dir_all(data.path().join("agents").join("some-acp-agent").join("bin")).unwrap();
        std::fs::create_dir_all(data.path().join("agents").join(".npm-cache")).unwrap();
        let own = EngineProfile::synced(data.path(), "org_1", "team-org_1");
        std::fs::create_dir_all(own.store_root()).unwrap();
        std::fs::write(own.store_root().join("docs.sqlite3"), b"the team's").unwrap();
        std::fs::create_dir_all(data.path().join("orgs").join("org_2")).unwrap();
        assert_eq!(refusal(data.path()), None);
    }

    #[test]
    fn a_data_folder_that_is_a_persons_is_refused_and_left_as_it_was() {
        let signed_in = tempfile::tempdir().unwrap();
        std::fs::write(signed_in.path().join("session.json"), "{}").unwrap();

        let account = tempfile::tempdir().unwrap();
        let theirs = EngineProfile::synced(account.path(), "org_1", "user_1");
        std::fs::create_dir_all(theirs.store_root()).unwrap();
        std::fs::write(theirs.store_root().join("docs.sqlite3"), b"a person's").unwrap();

        // Another team's device before: that team's store is not this one's.
        let other_team = tempfile::tempdir().unwrap();
        let other = EngineProfile::synced(other_team.path(), "org_2", "team-org_2");
        std::fs::create_dir_all(other.store_root().join("journals")).unwrap();

        let agents = tempfile::tempdir().unwrap();
        let folder = agents.path().join("agents").join("research");
        std::fs::create_dir_all(folder.join("memory")).unwrap();
        std::fs::write(folder.join("memory").join("MEMORY.md"), "My own notes.").unwrap();

        for (data, found) in [
            (&signed_in, SIGNED_IN),
            (&account, HOLDS_AN_ACCOUNT),
            (&other_team, HOLDS_AN_ACCOUNT),
            (&agents, HOLDS_AGENT_FOLDERS),
        ] {
            let before = listing(data.path());
            let refused = refusal(data.path()).expect(found);
            assert!(refused.contains(found), "{refused}");
            assert!(refused.contains("Nothing was changed or removed"), "{refused}");
            assert!(refused.contains("WAVEX_DATA_DIR"), "{refused}");
            assert_eq!(listing(data.path()), before, "{found}");
        }
        // The team's device enrolled anew keeps the folders of its agents.
        assert!(refuse_somebody_elses(agents.path(), "org_1", true).is_ok());
        assert!(refuse_somebody_elses(account.path(), "org_1", true).is_err());
    }

    #[test]
    fn the_teams_agent_folders_are_put_aside_and_brought_back_whole() {
        let data = tempfile::tempdir().unwrap();
        let agents = data.path().join("agents");
        let notes = agents.join("research").join("memory").join("MEMORY.md");
        let members = agents.join("research").join(MEMBERS_DIR).join("m-1").join("draft.txt");
        for (file, text) in [(&notes, "The team's notes."), (&members, "A member's draft.")] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        // A harness installed here is the computer's and stays.
        std::fs::create_dir_all(agents.join("some-acp-agent").join("bin")).unwrap();

        let aside = put_team_folders_aside(data.path(), "org_1").unwrap().expect("something to put aside");
        assert!(!agents.join("research").exists() && agents.join("some-acp-agent").is_dir());
        assert_eq!(std::fs::read_to_string(aside.join("research").join("memory").join("MEMORY.md")).unwrap(), "The team's notes.");
        // Nothing of an agent's is left for whoever comes next, so the
        // folder is one a team's device could start from, too.
        assert_eq!(refusal(data.path()), None);
        assert_eq!(put_team_folders_aside(data.path(), "org_1").unwrap(), None);

        // Another team's are not this team's to bring back.
        bring_team_folders_back(data.path(), "org_2");
        assert!(!agents.join("research").exists());
        bring_team_folders_back(data.path(), "org_1");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "The team's notes.");
        assert_eq!(std::fs::read_to_string(&members).unwrap(), "A member's draft.");
        assert!(!aside.exists());

        // A folder that is there by now is nobody's to overwrite.
        put_team_folders_aside(data.path(), "org_1").unwrap();
        std::fs::create_dir_all(agents.join("research").join("memory")).unwrap();
        std::fs::write(&notes, "Somebody else's notes.").unwrap();
        bring_team_folders_back(data.path(), "org_1");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "Somebody else's notes.");
        assert_eq!(std::fs::read_to_string(aside.join("research").join("memory").join("MEMORY.md")).unwrap(), "The team's notes.");
        // And putting aside again keeps both.
        put_team_folders_aside(data.path(), "org_1").unwrap();
        assert_eq!(std::fs::read_to_string(aside.join("research.2").join("memory").join("MEMORY.md")).unwrap(), "Somebody else's notes.");
    }

    #[test]
    fn a_deleted_agents_folder_is_put_aside_and_never_brought_back() {
        let data = tempfile::tempdir().unwrap();
        let agents = data.path().join("agents");
        let notes = agents.join("research").join("memory").join("MEMORY.md");
        std::fs::create_dir_all(notes.parent().unwrap()).unwrap();
        std::fs::write(&notes, "The team's notes.").unwrap();
        std::fs::create_dir_all(agents.join("finance").join(MEMBERS_DIR)).unwrap();
        std::fs::create_dir_all(agents.join("some-acp-agent").join("bin")).unwrap();
        let mut ids = agent_folder_ids(data.path());
        ids.sort();
        assert_eq!(ids, ["finance", "research"]);

        let to = put_deleted_agent_aside(data.path(), "org_1", "research").unwrap().expect("its folder");
        assert!(!agents.join("research").exists() && agents.join("finance").is_dir());
        assert_eq!(std::fs::read_to_string(to.join("memory").join("MEMORY.md")).unwrap(), "The team's notes.");
        assert!(to.starts_with(data.path().join("agents-deleted-from-team-org_1")), "{}", to.display());
        // Nothing there, nothing to do; an id that is no folder's name is none.
        assert_eq!(put_deleted_agent_aside(data.path(), "org_1", "research").unwrap(), None);
        assert_eq!(put_deleted_agent_aside(data.path(), "org_1", "../finance").unwrap(), None);
        // Enrolled anew, the team's folders come back, and the deleted one doesn't.
        put_team_folders_aside(data.path(), "org_1").unwrap();
        bring_team_folders_back(data.path(), "org_1");
        assert!(agents.join("finance").is_dir() && !agents.join("research").exists());
    }
}
