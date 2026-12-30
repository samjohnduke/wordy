//! The projects this machine knows about: the recent list from prefs plus
//! every folder under the projects root. Switching, creating and opening
//! live on the workspace; this is the list and the folder rules.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use gpui_kit::App;
use wordy_doc::project::PruneReport;
use wordy_doc::{storage, Project};
use wordy_sync::cloud::CloudState;

use crate::lock::{self, ProjectLock};
use crate::prefs::Prefs;
use crate::unsaved;

/// A project folder on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownProject {
    pub dir: PathBuf,
    pub name: String,
}

/// A project ready for a window, with the lock that keeps other copies of
/// Wordy away from it.
pub struct Opened {
    pub project: Project,
    pub lock: Option<ProjectLock>,
    /// What to tell the writer about changes kept from the last quit.
    pub restored: Option<String>,
}

/// Open the project in `dir`, unless another copy of Wordy has it.
pub fn open(dir: &Path) -> Result<Opened> {
    // Opening can already write (a recovery, say), so the lock comes first.
    let lock = lock::take(dir)?;
    let project = Project::open(dir)?;
    let restored = unsaved::restore(&project);
    Ok(Opened {
        project,
        lock,
        restored,
    })
}

pub fn create(dir: &Path, name: &str) -> Result<Opened> {
    let project = Project::create(dir, name)?;
    let lock = lock::take(dir)?;
    Ok(Opened {
        project,
        lock,
        restored: None,
    })
}

/// Drop edit history nobody needs any more. Not for a project that has ever
/// synced: another copy may still have to merge with the old history.
pub fn trim_history(project: &Project) -> Result<Option<PruneReport>> {
    let Some(dir) = &project.dir else { return Ok(None) };
    if CloudState::path(dir).try_exists().unwrap_or(true) {
        return Ok(None);
    }
    project.prune_if_old()
}

/// What to tell the writer as a project opens: `notice`, and whether nothing
/// keeps another copy of Wordy from opening it too.
pub fn opening_notice(notice: Option<String>, locked: bool) -> Option<String> {
    let unlocked = (!locked).then(|| {
        "Wordy could not reserve this project. Do not open it in another copy of Wordy at the same time.".to_string()
    });
    match (notice, unlocked) {
        (Some(notice), Some(unlocked)) => Some(format!("{unlocked} {notice}")),
        (notice, unlocked) => notice.or(unlocked),
    }
}

/// The display name of the project in `dir` without opening it: the
/// mirror's name, else the folder name.
pub fn project_name(dir: &Path) -> String {
    storage::mirrored_name(dir).unwrap_or_else(|| {
        dir.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".to_string())
    })
}

/// Every project this machine can open: recent ones first (most recent
/// first), then the rest of the projects root by name. Folders that no
/// longer hold a project are left out.
pub fn known_projects(cx: &App) -> Vec<KnownProject> {
    let mut dirs: Vec<PathBuf> = Prefs::global(cx)
        .recent_projects
        .iter()
        .filter(|d| storage::holds_project(d))
        .cloned()
        .collect();
    for dir in storage::list_projects(&storage::projects_root()) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs.into_iter()
        .map(|dir| KnownProject {
            name: project_name(&dir),
            dir,
        })
        .collect()
}

/// Create a project called `name` in a fresh folder under the projects root.
pub fn create_project(name: &str) -> Result<Opened> {
    let name = name.trim();
    if name.is_empty() {
        bail!("give the project a name");
    }
    let root = storage::projects_root();
    std::fs::create_dir_all(&root)?;
    let dir = storage::free_project_dir(&root, name);
    tracing::info!("creating {}", dir.display());
    create(&dir, name)
}

/// Open the project in `dir`, or turn an empty folder into a new project
/// named after it, so "Open project" also works for keeping a project
/// outside the projects root.
pub fn open_or_create_in(dir: &Path) -> Result<Opened> {
    if storage::holds_project(dir) {
        return open(dir);
    }
    if !storage::is_vacant(dir)? {
        bail!(
            "{} is not a Wordy project. Choose a project folder, or an empty folder to start one in.",
            dir.display()
        );
    }
    let name = project_name(dir);
    create(dir, &name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordy_sync::loro::{ExportMode, LoroDoc};

    #[test]
    fn a_project_that_syncs_keeps_its_whole_history() {
        let tmp = tempfile::tempdir().unwrap();
        let doc = LoroDoc::new();
        doc.set_next_commit_timestamp(1_600_000_000);
        doc.get_text("scratch").insert(0, "long ago").unwrap();
        doc.commit();
        doc.get_map("project").insert("name", "Old").unwrap();
        storage::write_snapshot(tmp.path(), &doc.export(ExportMode::Snapshot).unwrap()).unwrap();
        let project = Project::open(tmp.path()).unwrap();

        CloudState::default().save(tmp.path()).unwrap();
        assert_eq!(trim_history(&project).unwrap(), None);
        std::fs::remove_file(CloudState::path(tmp.path())).unwrap();
        assert!(trim_history(&project).unwrap().is_some());
    }

    #[test]
    fn an_unlocked_project_opens_with_a_warning() {
        assert_eq!(opening_notice(None, true), None);
        assert_eq!(opening_notice(Some("Recovered.".into()), true).unwrap(), "Recovered.");
        assert!(opening_notice(None, false).unwrap().contains("another copy of Wordy"));
        assert!(opening_notice(Some("Recovered.".into()), false)
            .unwrap()
            .ends_with(" Recovered."));
    }
}
