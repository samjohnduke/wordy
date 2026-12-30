//! Changes that could not be saved when a project had to be left anyway. macOS
//! gives no way to call off a quit from the Dock or a shutdown, so a copy
//! goes to the config folder and is merged back when the project next opens.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use wordy_doc::{storage, Project};
use wordy_sync::util::sha256_hex;

use crate::lock;

fn copy_path(config: &Path, project: &Project) -> Option<PathBuf> {
    // The folder may be on a drive that has gone, so it is not looked up.
    let dir = std::path::absolute(project.dir.as_deref()?).ok()?;
    // Hashed because the id comes from the document, which others can write.
    let id = sha256_hex(project.id().as_bytes());
    let key = [id.as_bytes(), b"/", dir.as_os_str().as_encoded_bytes()].concat();
    let name = format!("{}.loro", sha256_hex(&key));
    Some(config.join("unsaved").join(name))
}

pub fn keep(project: &Project) {
    match keep_in(&lock::config_dir(), project) {
        Ok(Some(path)) => tracing::warn!("kept unsaved changes in {}", path.display()),
        Ok(None) => {}
        Err(e) => tracing::error!("keep unsaved changes: {e:#}"),
    }
}

fn keep_in(config: &Path, project: &Project) -> Result<Option<PathBuf>> {
    if project.is_saved() {
        return Ok(None);
    }
    let Some(path) = copy_path(config, project) else {
        return Ok(None);
    };
    std::fs::create_dir_all(config.join("unsaved"))?;
    storage::write_atomic(&path, &project.export_snapshot()?)?;
    Ok(Some(path))
}

/// Merge back what [`keep`] left for this project. Returns what to tell the
/// writer about it.
pub fn restore(project: &Project) -> Option<String> {
    restore_in(&lock::config_dir(), project)
}

fn restore_in(config: &Path, project: &Project) -> Option<String> {
    let path = copy_path(config, project).filter(|p| p.exists())?;
    if let Err(e) = merge(&path, project) {
        tracing::error!("restore {}: {e:#}", path.display());
        let aside = storage::aside(&path);
        let kept = if std::fs::rename(&path, &aside).is_ok() {
            aside
        } else {
            path
        };
        return Some(format!(
            "Wordy could not read the changes it kept when it last quit. They are still in {}",
            kept.display()
        ));
    }
    match project.save() {
        Ok(()) => {
            if let Err(e) = std::fs::remove_file(&path) {
                tracing::warn!("remove {}: {e}", path.display());
            }
        }
        Err(e) => tracing::error!("save restored changes: {e:#}"),
    }
    Some("Restored the changes that could not be saved when Wordy last quit.".into())
}

fn merge(path: &Path, project: &Project) -> Result<()> {
    if !project.import_many(&[std::fs::read(path)?])?.is_empty() {
        bail!("the copy does not fit this project");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_that_could_not_be_saved_come_back_at_the_next_opening() {
        let tmp = tempfile::tempdir().unwrap();
        let (config, dir) = (tmp.path().join("config"), tmp.path().join("Draft"));
        let project = Project::create(&dir, "Draft").unwrap();
        assert_eq!(keep_in(&config, &project).unwrap(), None, "nothing unsaved");

        let away = tmp.path().join("unplugged");
        std::fs::rename(&dir, &away).unwrap();
        std::fs::write(&dir, "").unwrap();
        project.set_name("Written as the drive went").unwrap();
        project.save().unwrap_err();
        let copy = keep_in(&config, &project).unwrap().unwrap();
        std::fs::remove_file(&dir).unwrap();
        std::fs::rename(&away, &dir).unwrap();

        let project = Project::open(&dir).unwrap();
        assert_eq!(project.name(), "Draft");
        assert!(restore_in(&config, &project).unwrap().starts_with("Restored"));
        assert!(!copy.exists());
        assert_eq!(restore_in(&config, &project), None);
        assert_eq!(Project::open(&dir).unwrap().name(), "Written as the drive went");
    }

    #[test]
    fn a_kept_copy_that_cannot_be_read_is_not_thrown_away() {
        let tmp = tempfile::tempdir().unwrap();
        let project = Project::create(&tmp.path().join("Draft"), "Draft").unwrap();
        let path = copy_path(tmp.path(), &project).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        storage::write_atomic(&path, b"cut short").unwrap();
        assert!(restore_in(tmp.path(), &project).unwrap().contains("could not read"));
        let left: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(std::fs::read(left[0].as_ref().unwrap().path()).unwrap(), b"cut short");
    }

    #[test]
    fn the_projects_id_cannot_choose_where_the_copy_goes() {
        let tmp = tempfile::tempdir().unwrap();
        let (config, dir) = (tmp.path().join("config"), tmp.path().join("Draft"));
        let project = Project::create(&dir, "Draft").unwrap();
        project.project_map().insert("id", "../../a/b").unwrap();
        project.save().unwrap();
        project.set_name("Edited").unwrap();

        let copy = keep_in(&config, &project).unwrap().unwrap();
        assert_eq!(copy.parent(), Some(config.join("unsaved").as_path()));
        assert_eq!(std::fs::read_dir(config.join("unsaved")).unwrap().count(), 1);
        let project = Project::open(&dir).unwrap();
        assert_eq!(project.name(), "Draft");
        assert!(restore_in(&config, &project).unwrap().starts_with("Restored"));
        assert_eq!(project.name(), "Edited");
        assert!(!copy.exists());
    }
}
