//! Scene versions, the manuscript's length, and the spelling setting. All of it
//! lives in the project doc so it syncs with the manuscript.

use anyhow::{anyhow, Result};
use loro::{
    ContainerTrait as _, ExportMode, Frontiers, LoroDoc, LoroMap, LoroText, LoroValue, TreeID, ValueOrContainer,
};

use crate::project::{now_ms, Project};
use crate::schema;

// ---- helpers --------------------------------------------------------------

fn get_str(map: &LoroMap, key: &str) -> Option<String> {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::String(s))) => Some(s.to_string()),
        _ => None,
    }
}
fn get_i64(map: &LoroMap, key: &str) -> Option<i64> {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::I64(i))) => Some(i),
        Some(ValueOrContainer::Value(LoroValue::Double(d))) => Some(d as i64),
        _ => None,
    }
}
fn get_bool(map: &LoroMap, key: &str) -> Option<bool> {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::Bool(b))) => Some(b),
        _ => None,
    }
}
fn get_bytes(map: &LoroMap, key: &str) -> Option<Vec<u8>> {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::Binary(b))) => Some(b.to_vec()),
        _ => None,
    }
}
fn child_map(map: &LoroMap, key: &str) -> Option<LoroMap> {
    match map.get(key) {
        Some(ValueOrContainer::Container(c)) => c.into_map().ok(),
        _ => None,
    }
}
/// Every child map of `map`, keyed.
fn child_maps(map: &LoroMap) -> Vec<(String, LoroMap)> {
    let keys: Vec<String> = map.keys().map(|k| k.to_string()).collect();
    keys.into_iter()
        .filter_map(|k| child_map(map, &k).map(|m| (k, m)))
        .collect()
}

mod keys {
    pub const SPELLCHECK: &str = "spellcheck";

    pub const NODE: &str = "node";
    pub const CREATED: &str = "created";

    pub const LABEL: &str = "label";
    pub const FRONTIERS: &str = "frontiers";
}

/// A bookmarked state of one node's body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: String,
    pub node: TreeID,
    pub label: String,
    pub created: i64,
    frontiers: Vec<u8>,
}

impl Version {
    pub fn frontiers(&self) -> Result<Frontiers> {
        Frontiers::decode(&self.frontiers).map_err(|e| anyhow!("decode frontiers: {e}"))
    }
}

impl Project {
    // ---- settings ---------------------------------------------------------

    /// Whether spelling is checked in this project (default on).
    pub fn spellcheck(&self) -> bool {
        get_bool(&self.settings_map(), keys::SPELLCHECK).unwrap_or(true)
    }

    pub fn set_spellcheck(&self, on: bool) -> Result<()> {
        let s = self.settings_map();
        if on {
            s.delete(keys::SPELLCHECK)?;
        } else {
            s.insert(keys::SPELLCHECK, false)?;
        }
        self.commit_meta();
        Ok(())
    }

    /// Words in the manuscript that is in the book.
    pub fn manuscript_word_count(&self) -> i64 {
        self.manuscript_scenes()
            .into_iter()
            .filter_map(|id| self.node(id).ok())
            .filter(|n| n.include_in_compile())
            .map(|n| n.word_count() as i64)
            .sum()
    }

    // ---- versions ---------------------------------------------------------

    fn read_version(id: String, m: &LoroMap) -> Option<Version> {
        let node = TreeID::try_from(get_str(m, keys::NODE)?.as_str()).ok()?;
        Some(Version {
            id,
            node,
            label: get_str(m, keys::LABEL).unwrap_or_default(),
            created: get_i64(m, keys::CREATED).unwrap_or(0),
            frontiers: get_bytes(m, keys::FRONTIERS)?,
        })
    }

    /// Bookmark the current state of `node`'s body under `label`.
    pub fn save_version(&self, node: TreeID, label: &str) -> Result<Version> {
        // Make sure everything pending is part of the recorded frontier.
        self.commit_meta();
        let frontiers = self.doc.state_frontiers().encode();
        let id = ulid::Ulid::new().to_string();
        let m = self.versions_map().insert_container(&id, LoroMap::new())?;
        m.insert(keys::NODE, node.to_string())?;
        m.insert(keys::LABEL, label)?;
        m.insert(keys::CREATED, now_ms())?;
        m.insert(keys::FRONTIERS, LoroValue::from(frontiers))?;
        self.commit_meta();
        Self::read_version(id, &m).ok_or_else(|| anyhow!("version not readable"))
    }

    pub(crate) fn versions(&self) -> impl Iterator<Item = Version> {
        child_maps(&self.versions_map())
            .into_iter()
            .filter_map(|(k, m)| Self::read_version(k, &m))
    }

    /// Versions of `node`, newest first.
    pub fn versions_for(&self, node: TreeID) -> Vec<Version> {
        let mut out: Vec<Version> = self.versions().filter(|v| v.node == node).collect();
        out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
        out
    }

    pub fn version(&self, id: &str) -> Option<Version> {
        child_map(&self.versions_map(), id).and_then(|m| Self::read_version(id.to_string(), &m))
    }

    pub fn remove_version(&self, id: &str) -> Result<()> {
        self.versions_map().delete(id)?;
        self.commit_meta();
        Ok(())
    }

    /// A detached copy of the doc as it was when `v` was saved, with the
    /// node's body text in it. Read-only in practice: edits never come back.
    /// Fails if an older Wordy has trimmed the history that `v` points into.
    pub fn version_doc(&self, v: &Version) -> Result<(LoroDoc, LoroText)> {
        let frontiers = v.frontiers()?;
        // Not `fork_at`: it refuses every version once the history is trimmed.
        let state = self
            .doc
            .export(ExportMode::state_only(Some(&frontiers)))
            .map_err(|e| anyhow!("export version: {e}"))?;
        let fork = LoroDoc::new();
        schema::configure_text_styles(&fork);
        fork.import(&state).map_err(|e| anyhow!("import version: {e}"))?;
        let body = self.node(v.node)?.body()?;
        let text = fork.get_text(body.id());
        Ok((fork, text))
    }

    /// Plain text of the body as it was in version `v`.
    pub fn version_text(&self, v: &Version) -> Result<String> {
        let (_, text) = self.version_doc(v)?;
        Ok(text.to_string())
    }

    /// Word-level diff of version `v` against the live body: what changed
    /// between then and now.
    pub fn version_diff(&self, v: &Version) -> Result<Vec<crate::diff::DiffSpan>> {
        let old = self.version_text(v)?;
        let live = self.node(v.node)?.body()?.to_string();
        Ok(crate::diff::word_diff(&old, &live))
    }

    /// Replace the node's current body with the version's content, as one
    /// edit committed under `origin` (so the editor can undo it).
    pub fn restore_version(&self, v: &Version, origin: &str) -> Result<()> {
        let (_fork, old) = self.version_doc(v)?;
        let delta = old.to_delta();
        let body = self.node(v.node)?.body()?;
        let len = body.len_unicode();
        if len > 0 {
            body.delete(0, len)?;
        }
        body.apply_delta(&delta)?;
        self.doc.commit_with(loro::CommitOptions::default().origin(origin));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::{NodeKind, Space};

    #[test]
    fn versions_view_and_restore() {
        let p = Project::new_in_memory("T").unwrap();
        let sc = p.create_node(p.root(Space::Manuscript), NodeKind::Scene, "S").unwrap();
        let body = p.node(sc).unwrap().body().unwrap();
        body.delete(0, body.len_unicode()).unwrap();
        body.insert(0, "First draft.\n").unwrap();
        body.mark(0..5, "bold", true).unwrap();
        p.doc.commit();
        let v1 = p.save_version(sc, "draft 1").unwrap();
        body.delete(0, body.len_unicode()).unwrap();
        body.insert(0, "Second draft, longer.\n").unwrap();
        p.doc.commit();
        assert_eq!(p.node(sc).unwrap().plain_text(), "Second draft, longer.");
        assert_eq!(p.version_text(&v1).unwrap(), "First draft.\n");
        let vs = p.versions_for(sc);
        assert_eq!(vs.len(), 1);
        assert_eq!(vs[0].label, "draft 1");
        p.restore_version(&v1, "body:test").unwrap();
        assert_eq!(p.node(sc).unwrap().plain_text(), "First draft.");
        // Formatting came back too.
        let delta = p.node(sc).unwrap().body().unwrap().to_delta();
        let bold = delta.iter().any(|d| match d {
            loro::TextDelta::Insert {
                attributes: Some(a), ..
            } => a.contains_key("bold"),
            _ => false,
        });
        assert!(bold);
        // Still the live doc.
        assert!(!p.doc.is_detached());
        p.remove_version(&v1.id).unwrap();
        assert!(p.versions_for(sc).is_empty());
    }

    #[test]
    fn versions_survive_save_and_reopen() {
        let dir = std::env::temp_dir().join(format!("wordy-ver-{}", ulid::Ulid::new()));
        let p = Project::create(&dir, "T").unwrap();
        let sc = p.create_node(p.root(Space::Manuscript), NodeKind::Scene, "S").unwrap();
        let body = p.node(sc).unwrap().body().unwrap();
        body.delete(0, body.len_unicode()).unwrap();
        body.insert(0, "one\n").unwrap();
        p.doc.commit();
        let v = p.save_version(sc, "v").unwrap();
        p.node(sc).unwrap().body().unwrap().insert(0, "zero ").unwrap();
        p.save().unwrap();
        let q = Project::open(&dir).unwrap();
        assert_eq!(q.node(sc).unwrap().plain_text(), "zero one");
        let v2 = q.version(&v.id).unwrap();
        assert_eq!(q.version_text(&v2).unwrap(), "one\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn versions_survive_trimming_the_history() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Novel");
        let theirs_dir = tmp.path().join("Theirs");
        let p = Project::create(&dir, "Novel").unwrap();
        let sc = p.create_node(p.root(Space::Manuscript), NodeKind::Scene, "S").unwrap();
        let body = p.node(sc).unwrap().body().unwrap();
        for i in 0..200 {
            body.insert(0, &format!("old words {i} ")).unwrap();
            p.doc.commit();
        }
        body.delete(0, body.len_unicode()).unwrap();
        p.save().unwrap();
        std::fs::create_dir(&theirs_dir).unwrap();
        std::fs::copy(dir.join("project.loro"), theirs_dir.join("project.loro")).unwrap();

        // Two versions made apart, neither of which knows of the other.
        let theirs = Project::open(&theirs_dir).unwrap();
        let their_body = theirs.node(sc).unwrap().body().unwrap();
        their_body.insert(0, "Theirs. ").unwrap();
        let their_version = theirs.save_version(sc, "theirs").unwrap();
        body.insert(0, "First draft. ").unwrap();
        body.mark(0..5, "bold", true).unwrap();
        let ours = p.save_version(sc, "ours").unwrap();
        let first = body.to_delta();
        p.import_bytes(&theirs.doc.export(ExportMode::Snapshot).unwrap())
            .unwrap();
        body.delete(0, body.len_unicode()).unwrap();
        body.insert(0, "Second draft").unwrap();
        p.save().unwrap();

        let full = p.history_stats();
        p.compact_history().unwrap();
        for trimmed_again in [false, true] {
            let q = Project::open(&dir).unwrap();
            assert!(q.doc.is_shallow());
            assert!(q.history_stats().ops < full.ops - 1000, "old history still goes");
            assert_eq!(q.version_doc(&ours).unwrap().1.to_delta(), first);
            assert_eq!(q.version_text(&their_version).unwrap().trim_end(), "Theirs.");
            assert_eq!(q.node(sc).unwrap().plain_text(), p.node(sc).unwrap().plain_text());
            if !trimmed_again {
                q.compact_history().unwrap();
            }
        }

        // With the versions gone, nothing holds the history back.
        let q = Project::open(&dir).unwrap();
        q.remove_version(&ours.id).unwrap();
        q.remove_version(&their_version.id).unwrap();
        q.compact_history().unwrap();
        let q = Project::open(&dir).unwrap();
        assert!(q.version_text(&ours).is_err(), "an error, not a crash");
    }
}
