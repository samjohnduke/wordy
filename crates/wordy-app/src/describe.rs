//! What an item is and where it lives, in the words shown to the writer.

use std::collections::HashMap;

use wordy_doc::templates::{self, Template};
use wordy_doc::{Node, NodeKind, Project, Space, TreeID};
use wordy_index::Backlink;

pub fn template(node: &Node) -> Template {
    node.template().map_or(templates::DEFAULT, |t| templates::by_id(&t))
}

/// "Scene", "Character", "Place"…
pub fn type_label(node: &Node) -> &'static str {
    match node.kind() {
        NodeKind::Act => "Act",
        NodeKind::Chapter => "Chapter",
        NodeKind::Scene => "Scene",
        NodeKind::Folder => "Folder",
        NodeKind::Note => "Note",
        NodeKind::Entity => template(node).label,
        NodeKind::Root | NodeKind::Trash => node.space().label(),
    }
}

/// "Chapter 3 · Scene", "Character": what a search result is and where to find it.
pub fn place_and_type(project: &Project, id: TreeID) -> String {
    let id = project.item(id);
    let Ok(node) = project.node(id) else {
        return String::new();
    };
    let kind = type_label(&node);
    let place = match node.space() {
        Space::Manuscript => chapter(project, id),
        space if node.kind() == NodeKind::Folder => Some(space.label().to_string()),
        _ => None,
    };
    match place {
        Some(place) => format!("{place} · {kind}"),
        None => kind.to_string(),
    }
}

/// The title of the chapter a manuscript item sits in. Without a chapter, the
/// act or folder directly around it. A page is the chapter itself.
pub fn chapter(project: &Project, id: TreeID) -> Option<String> {
    let mut around = None;
    let mut at = project.node(project.item(id)).ok()?.parent();
    while let Some(node) = at.and_then(|id| project.node(id).ok()) {
        match node.kind() {
            NodeKind::Root => break,
            NodeKind::Chapter => return Some(project.display_title(node.id)),
            _ => around = around.or_else(|| Some(project.display_title(node.id))),
        }
        at = node.parent();
    }
    around
}

/// "Chapter 3, The Ferry, 3 times".
pub fn appearance(project: &Project, b: &Backlink) -> String {
    let place = match Space::parse(&b.space) {
        Some(Space::Manuscript) | None => chapter(project, b.node),
        Some(space) => Some(space.label().to_string()),
    };
    let times = match b.count {
        1 => "once".to_string(),
        2 => "twice".to_string(),
        n => format!("{n} times"),
    };
    place
        .into_iter()
        .chain([b.title.clone(), times])
        .collect::<Vec<_>>()
        .join(", ")
}

/// Sort appearances the way the story runs: `order` is every item, in order.
pub fn in_story_order(mut list: Vec<Backlink>, order: &[TreeID]) -> Vec<Backlink> {
    let position: HashMap<TreeID, usize> = order.iter().enumerate().map(|(ix, id)| (*id, ix)).collect();
    list.sort_by_key(|b| position.get(&b.node).copied().unwrap_or(usize::MAX));
    list
}

/// A count with its thousands set apart: 80,000.
pub fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::from(if n < 0 { "-" } else { "" });
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// "1 scene", "12 scenes".
pub fn count(n: usize, noun: &str) -> String {
    format!("{} {noun}{}", grouped(n as i64), if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordy_index::LinkKind;

    fn backlink(p: &Project, id: TreeID, count: i64) -> Backlink {
        let node = p.node(id).unwrap();
        Backlink {
            node: id,
            title: p.display_title(id),
            space: node.space().as_str().into(),
            kind: LinkKind::Auto,
            count,
        }
    }

    #[test]
    fn appearances_name_the_chapter_and_follow_the_story() {
        let p = Project::new_in_memory("t").unwrap();
        let act = p
            .create_node(p.root(Space::Manuscript), NodeKind::Act, "Act One")
            .unwrap();
        let chapter = p.create_node(act, NodeKind::Chapter, "Chapter 3").unwrap();
        let ferry = p.create_node(chapter, NodeKind::Scene, "The Ferry").unwrap();
        let arrival = p.create_node(chapter, NodeKind::Scene, "Arrival").unwrap();
        let loose = p.create_node(act, NodeKind::Scene, "Interlude").unwrap();
        let prologue = p
            .create_node(p.root(Space::Manuscript), NodeKind::Scene, "Prologue")
            .unwrap();
        let mill = p
            .create_node(p.root(Space::World), NodeKind::Entity, "The Mill")
            .unwrap();

        let found = [mill, prologue, loose, arrival, ferry].map(|id| backlink(&p, id, 1));
        let sorted = in_story_order(found.to_vec(), &p.all_nodes());
        assert_eq!(
            sorted.iter().map(|b| appearance(&p, b)).collect::<Vec<_>>(),
            [
                "Chapter 3, The Ferry, once",
                "Chapter 3, Arrival, once",
                "Act One, Interlude, once",
                "Prologue, once",
                "World, The Mill, once",
            ]
        );
        assert_eq!(appearance(&p, &backlink(&p, ferry, 2)), "Chapter 3, The Ferry, twice");
        assert_eq!(appearance(&p, &backlink(&p, ferry, 3)), "Chapter 3, The Ferry, 3 times");
    }

    #[test]
    fn a_page_is_named_once_and_its_scenes_are_numbered() {
        let p = Project::new_in_memory("t").unwrap();
        let act = p
            .create_node(p.root(Space::Manuscript), NodeKind::Act, "Act One")
            .unwrap();
        let dawn = p.create_chapter(act).unwrap();
        p.node(dawn).unwrap().set_title("Dawn").unwrap();
        let scene = p.page_scene(dawn).unwrap();
        assert_eq!(appearance(&p, &backlink(&p, scene, 1)), "Act One, Dawn, once");
        assert_eq!(place_and_type(&p, scene), "Act One · Chapter");
        assert_eq!(place_and_type(&p, dawn), "Act One · Chapter");

        let second = p.add_scene(dawn).unwrap();
        assert_eq!(appearance(&p, &backlink(&p, second, 1)), "Dawn, Scene 2, once");
        assert_eq!(place_and_type(&p, scene), "Dawn · Scene");
    }

    #[test]
    fn counts_agree_with_their_number() {
        assert_eq!(count(0, "scene"), "0 scenes");
        assert_eq!(count(1, "scene"), "1 scene");
        assert_eq!(count(1_200, "scene"), "1,200 scenes");
    }

    #[test]
    fn results_say_what_they_are_and_where() {
        let p = Project::new_in_memory("t").unwrap();
        let chapter = p
            .create_node(p.root(Space::Manuscript), NodeKind::Chapter, "Chapter 3")
            .unwrap();
        let ferry = p.create_node(chapter, NodeKind::Scene, "The Ferry").unwrap();
        let world = p.root(Space::World);
        let folder = p.create_node(world, NodeKind::Folder, "Family").unwrap();
        let anna = p.create_node(folder, NodeKind::Entity, "Anna").unwrap();
        let mill = p.create_node(world, NodeKind::Entity, "The Mill").unwrap();
        p.node(mill).unwrap().set_template("location").unwrap();

        assert_eq!(place_and_type(&p, ferry), "Chapter 3 · Scene");
        assert_eq!(place_and_type(&p, chapter), "Chapter");
        assert_eq!(place_and_type(&p, folder), "World · Folder");
        assert_eq!(place_and_type(&p, anna), "Character");
        assert_eq!(place_and_type(&p, mill), "Place");
    }
}
