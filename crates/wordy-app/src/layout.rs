//! Per-project window layout, saved next to the project as `layout.json`.
//! Derived state: safe to delete, and never synced.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::{Deserialize, Serialize};
use wordy_doc::{Project, TreeID};

pub const LAYOUT_FILE: &str = "layout.json";

/// Where the writer was in one scene.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ScenePosition {
    /// Code points into the text.
    pub caret: usize,
    /// Pixels from the top of the page.
    pub scroll: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Layout {
    /// "manuscript" | "world" | "notes"
    pub space: String,
    /// Open editor tabs in bar order, as `TreeID` strings.
    pub tabs: Vec<String>,
    /// The tab that was showing: a node id, or `None` for Home / nothing.
    pub active: Option<String>,
    pub home_open: bool,
    pub settings_open: bool,
    /// Which Settings page was showing.
    pub settings_section: Option<String>,
    /// `true` when Settings, not Home, was the displayed fixed tab.
    pub settings_front: bool,
    pub reference_open: bool,
    pub reference_pinned: Option<String>,
    pub sidebar_open: bool,
    pub sidebar_width: Option<f32>,
    pub reference_width: Option<f32>,
    pub typewriter: bool,
    pub focus_mode: bool,
    /// Collapsed containers in the sidebar trees.
    pub collapsed: Vec<String>,
    /// By `TreeID` string, for open and closed scenes alike.
    pub positions: BTreeMap<String, ScenePosition>,
}

impl Layout {
    pub fn load(dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(dir.join(LAYOUT_FILE)).ok()?;
        match serde_json::from_str(&text) {
            Ok(l) => Some(l),
            Err(e) => {
                tracing::warn!("ignoring unreadable {LAYOUT_FILE}: {e}");
                None
            }
        }
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        wordy_doc::storage::write_atomic(&dir.join(LAYOUT_FILE), text.as_bytes())
    }

    /// `positions` as stored, without scenes that are gone or in Trash.
    pub fn store_positions(
        positions: &HashMap<TreeID, ScenePosition>,
        project: &Project,
    ) -> BTreeMap<String, ScenePosition> {
        positions
            .iter()
            .filter(|(id, _)| project.is_live(**id))
            .map(|(id, pos)| (id.to_string(), *pos))
            .collect()
    }

    pub fn load_positions(&self) -> HashMap<TreeID, ScenePosition> {
        self.positions
            .iter()
            .filter_map(|(id, pos)| Some((TreeID::try_from(id.as_str()).ok()?, *pos)))
            .collect()
    }

    pub fn ids(list: &[String]) -> Vec<TreeID> {
        list.iter().filter_map(|s| TreeID::try_from(s.as_str()).ok()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordy_doc::{NodeKind, Space};

    #[test]
    fn round_trip_and_tolerates_missing_fields() {
        let dir = tempfile_dir();
        let l = Layout {
            space: "world".into(),
            tabs: vec!["1@2".into()],
            active: Some("1@2".into()),
            typewriter: true,
            ..Default::default()
        };
        l.save(&dir).unwrap();
        assert_eq!(Layout::load(&dir), Some(l));
        std::fs::write(dir.join(LAYOUT_FILE), "{\"space\": \"notes\"}").unwrap();
        let partial = Layout::load(&dir).unwrap();
        assert_eq!(partial.space, "notes");
        assert!(partial.tabs.is_empty());
        assert!(partial.positions.is_empty());
        std::fs::write(dir.join(LAYOUT_FILE), "not json").unwrap();
        assert_eq!(Layout::load(&dir), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn scene_positions_survive_a_relaunch_until_the_scene_goes() {
        let p = Project::new_in_memory("t").unwrap();
        let root = p.root(Space::Manuscript);
        let kept = p.create_node(root, NodeKind::Scene, "Dawn").unwrap();
        let trashed = p.create_node(root, NodeKind::Scene, "Dusk").unwrap();
        p.trash_node(trashed).unwrap();
        let pos = ScenePosition {
            caret: 120,
            scroll: 843.5,
        };
        let layout = Layout {
            positions: Layout::store_positions(&HashMap::from([(kept, pos), (trashed, pos)]), &p),
            ..Default::default()
        };
        let text = serde_json::to_string(&layout).unwrap();
        let back: Layout = serde_json::from_str(&text).unwrap();
        assert_eq!(back.load_positions(), HashMap::from([(kept, pos)]));
    }

    /// Written while the right dock still had a Reference and a Sheet tab.
    #[test]
    fn an_older_layout_keeps_its_reference_pane() {
        let old = r#"{"space":"world","tabs":["3@7"],"active":"3@7","reference_open":true,
            "reference_pinned":"5@7","reference_width":340.0,"right_tab":"Sheet","sheet_open":true}"#;
        let layout: Layout = serde_json::from_str(old).unwrap();
        assert!(layout.reference_open);
        assert_eq!(layout.reference_pinned.as_deref(), Some("5@7"));
        assert_eq!(layout.reference_width, Some(340.));
        assert_eq!(layout.active.as_deref(), Some("3@7"));
    }

    fn tempfile_dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("wordy-layout-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
