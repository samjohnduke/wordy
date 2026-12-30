//! The web app (`web/`) writes the same documents through Loro's JavaScript
//! build. Each side keeps a file the other must read. To rewrite them:
//! `UPDATE_FIXTURES=1 cargo test -p wordy-doc --test web_interop` and
//! `UPDATE_FIXTURES=1 pnpm test interop` in `web/`.
use std::path::PathBuf;

use wordy_doc::{
    loro::{LoroMap, LoroValue},
    storage::snapshot_path,
    NodeKind, Project, Space, TreeID,
};

const BODY: &str = "Title\nHi 🎉 Mara’s naïve walk.\n\nEnd\n";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/test/fixtures")
        .join(name)
}

/// Goals, status and daily counts are no longer shown, but both apps keep them.
const DAY: &str = "2026-12-01";

fn number(map: &LoroMap, key: &str) -> i64 {
    match map.get(key).unwrap().get_deep_value() {
        LoroValue::I64(n) => n,
        LoroValue::Double(n) => n as i64,
        other => panic!("{key} is {other:?}"),
    }
}

fn meta(p: &Project, id: TreeID) -> LoroMap {
    p.tree().get_meta(id).unwrap()
}

#[test]
fn write_the_file_the_web_app_reads() {
    if std::env::var_os("UPDATE_FIXTURES").is_none() {
        return;
    }
    let p = Project::new_in_memory("Desktop novel").unwrap();
    let chapter = p
        .create_node(p.root(Space::Manuscript), NodeKind::Chapter, "One")
        .unwrap();
    let scene = p.create_node(chapter, NodeKind::Scene, "Harbour").unwrap();
    let mara = p.create_node(p.root(Space::World), NodeKind::Entity, "Mara").unwrap();
    let entity = p.node(mara).unwrap();
    entity.add_alias("Captain").unwrap();
    entity.set_field("role", "Lead").unwrap();
    entity.add_relation(scene, "seen in", "once").unwrap();

    let node = p.node(scene).unwrap();
    meta(&p, scene).insert("status", "revised").unwrap();
    meta(&p, scene).insert("word_goal", 500).unwrap();
    let body = node.body().unwrap();
    body.delete(0, body.len_unicode()).unwrap();
    body.insert(0, BODY).unwrap();
    body.mark(5..6, "block", "h1").unwrap();
    body.mark(11..15, "bold", true).unwrap();
    body.mark(11..15, "link", mara.to_string()).unwrap();
    p.commit_meta();
    p.save_version(scene, "First").unwrap();
    body.insert(0, "New ").unwrap();
    p.commit_meta();
    p.settings_map().insert("daily_goal", 300).unwrap();
    let session = p.doc.get_map("sessions").insert_container(DAY, LoroMap::new()).unwrap();
    for (key, value) in [("words_start", 10), ("words_end", 42), ("seconds", 90)] {
        session.insert(key, value).unwrap();
    }
    p.commit_meta();
    let chapters = ["Two", "Three", "Four"].map(|title| {
        p.create_node(p.root(Space::Manuscript), NodeKind::Chapter, title)
            .unwrap()
    });
    p.trash_node(chapters[1]).unwrap();
    std::fs::write(fixture("desktop.loro"), p.export_snapshot().unwrap()).unwrap();
}

#[test]
fn reads_what_the_web_app_wrote() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(fixture("web.loro"), snapshot_path(dir.path())).unwrap();
    let p = Project::open(dir.path()).unwrap();

    let chapter = p.children(p.root(Space::Manuscript))[0];
    let scene = p.children(chapter)[0];
    let node = p.node(scene).unwrap();
    assert_eq!(node.title(), "Harbour");
    let status = meta(&p, scene).get("status").unwrap().get_deep_value();
    assert_eq!(status, LoroValue::from("revised"));
    assert_eq!(number(&meta(&p, scene), "word_goal"), 500);
    assert_eq!(node.body().unwrap().to_string(), format!("New {BODY}"));
    assert_eq!(node.word_count(), 7);

    let paragraphs = wordy_doc::Paragraphs::from_text(&node.body().unwrap());
    let blocks: Vec<_> = paragraphs.iter().map(|q| q.block.as_str()).collect();
    assert_eq!(blocks, ["h1", "p", "p", "p"]);

    let mara = p.children(p.root(Space::World))[0];
    let entity = p.node(mara).unwrap();
    assert_eq!(entity.aliases(), ["Captain"]);
    assert_eq!(entity.field("role"), "Lead");
    assert_eq!(entity.relations()[0].to, scene);

    let versions = p.versions_for(scene);
    assert_eq!(versions.len(), 1);
    assert_eq!(p.version_text(&versions[0]).unwrap(), BODY);

    assert_eq!(number(&p.settings_map(), "daily_goal"), 300);
    let sessions = p.doc.get_map("sessions");
    let session = sessions.get(DAY).unwrap().into_container().unwrap().into_map().unwrap();
    let kept = ["words_start", "words_end", "seconds"].map(|key| number(&session, key));
    assert_eq!(kept, [10, 42, 90]);
}

#[test]
fn restores_what_the_web_app_trashed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(fixture("web.loro"), snapshot_path(dir.path())).unwrap();
    let p = Project::open(dir.path()).unwrap();
    let titles = || {
        let chapters = p.children(p.root(Space::Manuscript));
        chapters
            .iter()
            .map(|id| p.node(*id).unwrap().title())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(), ["One", "Two", "Four"]);
    p.restore_node(p.children(p.trash(Space::Manuscript))[0]).unwrap();
    assert_eq!(titles(), ["One", "Two", "Three", "Four"]);
}
