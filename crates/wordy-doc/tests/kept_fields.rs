//! Goals, tags, status, daily counts and the extra text styles are no longer
//! offered, but what a book already holds has to come through untouched.
use wordy_doc::{
    loro::{ExportMode, LoroMap, LoroValue},
    storage::snapshot_path,
    NodeKind, Project, Space, TreeID,
};

fn old_book() -> (Project, TreeID, TreeID) {
    let p = Project::new_in_memory("Old").unwrap();
    let chapter = p
        .create_node(p.root(Space::Manuscript), NodeKind::Chapter, "One")
        .unwrap();
    let scene = p.create_node(chapter, NodeKind::Scene, "Harbour").unwrap();
    let meta = p.tree().get_meta(scene).unwrap();
    meta.insert("status", "revised").unwrap();
    meta.insert("word_goal", 1200).unwrap();
    let tags = meta.ensure_mergeable_list("tags").unwrap();
    tags.push("pov").unwrap();
    tags.push("night").unwrap();
    let body = p.node(scene).unwrap().body().unwrap();
    body.insert(0, "One two three four").unwrap();
    body.mark(0..3, "strike", true).unwrap();
    body.mark(4..7, "smallcaps", true).unwrap();
    body.mark(8..13, "highlight", "green").unwrap();

    let settings = p.settings_map();
    settings.insert("daily_goal", 500).unwrap();
    settings.insert("manuscript_goal", 80_000).unwrap();
    settings.insert("deadline", "2027-03-01").unwrap();
    let day = p
        .doc
        .get_map("sessions")
        .insert_container("2026-12-01", LoroMap::new())
        .unwrap();
    day.insert("words_start", 10).unwrap();
    day.insert("words_end", 42).unwrap();
    p.commit_meta();
    (p, chapter, scene)
}

fn kept_on_a_scene(p: &Project, scene: TreeID) {
    let meta = p.tree().get_meta(scene).unwrap();
    let get = |key: &str| meta.get(key).unwrap().get_deep_value();
    assert_eq!(get("status"), LoroValue::from("revised"));
    assert_eq!(get("word_goal"), LoroValue::I64(1200));
    let tags: Vec<LoroValue> = vec!["pov".into(), "night".into()];
    assert_eq!(get("tags"), LoroValue::from(tags));
    let delta = format!("{:?}", p.node(scene).unwrap().body().unwrap().to_delta());
    for style in ["strike", "smallcaps", "highlight", "green"] {
        assert!(delta.contains(style), "{style} in {delta}");
    }
}

fn kept_on_the_book(p: &Project) {
    let settings = p.settings_map();
    let get = |key: &str| settings.get(key).unwrap().get_deep_value();
    assert_eq!(get("daily_goal"), LoroValue::I64(500));
    assert_eq!(get("manuscript_goal"), LoroValue::I64(80_000));
    assert_eq!(get("deadline"), LoroValue::from("2027-03-01"));
    let days = p.doc.get_map("sessions").get_deep_value();
    let days = days.as_map().unwrap();
    assert_eq!(days.len(), 1, "no new days are recorded");
    let day = days["2026-12-01"].as_map().unwrap();
    assert_eq!(
        (day["words_start"].clone(), day["words_end"].clone()),
        (10.into(), 42.into())
    );
}

#[test]
fn editing_keeps_what_is_no_longer_shown() {
    let (p, chapter, scene) = old_book();
    p.node(scene).unwrap().body().unwrap().insert(18, " five").unwrap();
    p.node(scene).unwrap().set_title("Quay").unwrap();
    p.node(scene).unwrap().set_include_in_compile(false).unwrap();
    p.set_spellcheck(false).unwrap();
    p.create_node(chapter, NodeKind::Scene, "Next").unwrap();
    p.commit_meta();
    kept_on_a_scene(&p, scene);
    kept_on_the_book(&p);
}

#[test]
fn duplicating_a_scene_or_its_chapter_copies_it_all() {
    let (p, chapter, scene) = old_book();
    kept_on_a_scene(&p, p.duplicate_node(scene).unwrap());
    let copy = p.duplicate_node(chapter).unwrap();
    kept_on_a_scene(&p, p.children(copy)[0]);
    kept_on_a_scene(&p, scene);
}

#[test]
fn trashing_and_restoring_keeps_it() {
    let (p, chapter, scene) = old_book();
    for id in [scene, chapter] {
        p.trash_node(id).unwrap();
        p.restore_node(id).unwrap();
        kept_on_a_scene(&p, scene);
        kept_on_the_book(&p);
    }
}

#[test]
fn syncing_and_reopening_keep_it() {
    let (ours, _, scene) = old_book();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(snapshot_path(dir.path()), ours.export_snapshot().unwrap()).unwrap();
    let theirs = Project::open(dir.path()).unwrap();
    theirs.node(scene).unwrap().set_title("Theirs").unwrap();
    ours.node(scene).unwrap().body().unwrap().insert(18, " five").unwrap();
    ours.commit_meta();
    theirs.commit_meta();
    let change = |p: &Project| p.doc.export(ExportMode::all_updates()).unwrap();
    ours.import_bytes(&change(&theirs)).unwrap();
    theirs.import_bytes(&change(&ours)).unwrap();
    theirs.save().unwrap();
    for p in [&ours, &theirs, &Project::open(dir.path()).unwrap()] {
        kept_on_a_scene(p, scene);
        kept_on_the_book(p);
        assert_eq!(p.node(scene).unwrap().title(), "Theirs");
    }
}
