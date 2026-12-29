//! What a project remembers about its cloud room, in `<project>/cloud.json`:
//! whether it syncs at all, the last sequence number applied and the
//! version vector the server is known to hold (so pushes send only what is
//! new). Both are advisory: a stale file just means some re-sending.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use loro::{LoroDoc, VersionVector, ID};
use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "cloud.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct CloudState {
    /// The user turned cloud sync on for this project.
    pub enabled: bool,
    /// Our role in the project when the server last told us: `owner`,
    /// `editor` or `reader`; empty until it has.
    pub role: String,
    /// Last room sequence number applied locally.
    pub last_seq: u64,
    /// Encoded version vector of everything the server has from us or that
    /// we got from it; empty means "push a snapshot first".
    #[serde(with = "hex_bytes")]
    pub pushed_vv: Vec<u8>,
    /// The two above can be trusted. Wordy 0.1.1 could count an update as
    /// received and lose it, so its copies hear the whole room once more.
    pub replayed: bool,
}

impl CloudState {
    pub fn path(project_dir: &Path) -> PathBuf {
        project_dir.join(FILE_NAME)
    }

    pub fn load(project_dir: &Path) -> Self {
        let mut state: Self = match std::fs::read(Self::path(project_dir)) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => Self::default(),
        };
        if !state.replayed {
            state.forget_room();
        }
        state
    }

    /// Hear the whole room from its start, as if this copy had just joined.
    fn forget_room(&mut self) {
        self.last_seq = 0;
        self.pushed_vv.clear();
        self.replayed = false;
    }

    /// The project on disk is older than this file: edits were pushed but
    /// never saved, or it came back from a backup. The room has the rest.
    pub fn match_project(&mut self, project: &VersionVector) {
        if self.vv().iter().any(|(peer, end)| project.get(peer) < Some(end)) {
            self.forget_room();
        }
    }

    pub fn save(&self, project_dir: &Path) -> Result<()> {
        let path = Self::path(project_dir);
        let tmp = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(self)?;
        std::fs::write(&tmp, bytes).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, &path).with_context(|| format!("renaming to {}", path.display()))?;
        Ok(())
    }

    /// Shared with us to read only: nothing we change here would be accepted.
    pub fn read_only(&self) -> bool {
        self.enabled && self.role == "reader"
    }

    pub fn vv(&self) -> VersionVector {
        if self.pushed_vv.is_empty() {
            return VersionVector::new();
        }
        VersionVector::decode(&self.pushed_vv).unwrap_or_default()
    }

    pub fn set_vv(&mut self, vv: &VersionVector) {
        self.pushed_vv = if vv.is_empty() { Vec::new() } else { vv.encode() };
    }
}

mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::util::hex(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() % 2 != 0 {
            return Err(serde::de::Error::custom("odd hex length"));
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(serde::de::Error::custom))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_disk() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(CloudState::load(dir.path()), CloudState::default());
        let doc = LoroDoc::new();
        doc.get_text("t").insert(0, "hello").unwrap();
        doc.commit();
        let mut st = CloudState {
            enabled: true,
            role: "reader".into(),
            last_seq: 42,
            pushed_vv: Vec::new(),
            replayed: true,
        };
        st.set_vv(&doc.oplog_vv());
        st.save(dir.path()).unwrap();
        let back = CloudState::load(dir.path());
        assert_eq!(back, st);
        assert_eq!(back.vv(), doc.oplog_vv());
        assert!(back.enabled && back.last_seq == 42);
    }

    #[test]
    fn a_copy_from_an_older_wordy_hears_the_whole_room_once() {
        let dir = tempfile::tempdir().unwrap();
        let old = r#"{"enabled":true,"role":"owner","last_seq":42,"pushed_vv":"0102"}"#;
        std::fs::write(CloudState::path(dir.path()), old).unwrap();
        let mut state = CloudState::load(dir.path());
        assert!(state.enabled && state.role == "owner");
        assert_eq!((state.last_seq, state.vv()), (0, VersionVector::new()));

        state.last_seq = 50;
        state.replayed = true;
        state.save(dir.path()).unwrap();
        assert_eq!(CloudState::load(dir.path()).last_seq, 50);
    }

    #[test]
    fn a_project_older_than_its_state_hears_the_whole_room() {
        let doc = LoroDoc::new();
        doc.get_text("t").insert(0, "saved").unwrap();
        doc.commit();
        let on_disk = doc.oplog_vv();
        let mut state = CloudState {
            last_seq: 7,
            replayed: true,
            ..CloudState::default()
        };
        state.set_vv(&on_disk);
        state.match_project(&on_disk);
        assert_eq!(state.last_seq, 7);

        doc.get_text("t").insert(0, "pushed, then lost ").unwrap();
        doc.commit();
        state.set_vv(&doc.oplog_vv());
        state.match_project(&on_disk);
        assert_eq!((state.last_seq, state.vv()), (0, VersionVector::new()));
    }

    #[test]
    fn read_only_for_a_known_reader_while_sync_is_on() {
        let state = |json: &str| serde_json::from_str::<CloudState>(json).unwrap().read_only();
        assert!(!state(r#"{"enabled":true}"#), "written before roles were kept");
        assert!(state(r#"{"enabled":true,"role":"reader"}"#));
        assert!(!state(r#"{"enabled":true,"role":"editor"}"#));
        assert!(!state(r#"{"enabled":false,"role":"reader"}"#), "a copy of one's own");
    }
}

/// The room holds `update`, so `pushed` may count its ops, unless some of the
/// same peer before them are not known to be there.
pub fn note_in_room(pushed: &mut VersionVector, update: &[u8]) {
    let Ok(meta) = LoroDoc::decode_import_blob_meta(update, true) else {
        return;
    };
    for (peer, end) in meta.partial_end_vv.iter() {
        let start = meta.partial_start_vv.get(peer).copied().unwrap_or(0);
        let known = pushed.get(peer).copied().unwrap_or(0);
        if *end > known && (start <= known || meta.mode.is_snapshot()) {
            pushed.set_end(ID::new(*peer, *end));
        }
    }
}

/// Ops that `after` has beyond `before` arrived from the cloud, so `pushed`
/// may skip ahead over them: per peer, as long as nothing of that peer was
/// still waiting to go up (then it all goes up together, which is harmless).
pub fn absorb_remote(pushed: &mut VersionVector, before: &VersionVector, after: &VersionVector) {
    for (peer, end) in after.iter() {
        let had = before.get(peer).copied().unwrap_or(0);
        let sent = pushed.get(peer).copied().unwrap_or(0);
        if *end > had && sent >= had {
            pushed.set_end(ID::new(*peer, *end));
        }
    }
}

#[cfg(test)]
mod absorb_tests {
    use super::*;
    use loro::ExportMode;

    fn vv(pairs: &[(u64, i32)]) -> VersionVector {
        let mut v = VersionVector::new();
        for (peer, end) in pairs {
            v.set_end(ID::new(*peer, *end));
        }
        v
    }

    #[test]
    fn a_replay_tells_what_the_room_is_missing() {
        let doc = LoroDoc::new();
        doc.set_peer_id(1).unwrap();
        let mut log = Vec::new();
        for word in ["one", "two", "three"] {
            let before = doc.oplog_vv();
            doc.get_text("t").insert(0, word).unwrap();
            log.push(doc.export(ExportMode::updates(&before)).unwrap());
        }
        let mut room = VersionVector::new();
        note_in_room(&mut room, &log[0]);
        note_in_room(&mut room, b"garbled");
        note_in_room(&mut room, &log[2]);
        assert_eq!(room, vv(&[(1, 3)]), "the second never arrived");

        let trimmed = doc
            .export(ExportMode::shallow_snapshot(&doc.oplog_frontiers()))
            .unwrap();
        note_in_room(&mut room, &trimmed);
        assert_eq!(room, doc.oplog_vv());
    }

    #[test]
    fn absorb_skips_remote_ops_but_not_unsent_local_ones() {
        // Peer 1 is us (all pushed), peer 2 arrived from the cloud, peer 3
        // came from a copied folder earlier and was never pushed.
        let before = vv(&[(1, 10), (3, 5)]);
        let after = vv(&[(1, 10), (2, 7), (3, 9)]);
        let mut pushed = vv(&[(1, 10), (3, 2)]);
        absorb_remote(&mut pushed, &before, &after);
        assert_eq!(pushed.get(&1), Some(&10));
        assert_eq!(pushed.get(&2), Some(&7), "remote peer skipped ahead");
        assert_eq!(pushed.get(&3), Some(&2), "peer 3 still has unsent ops");
    }
}
