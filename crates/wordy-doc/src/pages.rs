//! A chapter with nothing in it but one unnamed scene is a page: the author
//! sees one item, named after the chapter, whose text is the scene's.

use anyhow::Result;
use loro::TreeID;

use crate::node::NodeKind;
use crate::project::Project;

/// The title a chapter gets until its author names it.
const NEW_CHAPTER: &str = "New chapter";

fn blank(title: &str) -> bool {
    title.trim().is_empty()
}

impl Project {
    /// The scene holding this chapter's text, if the chapter is a page.
    pub fn page_scene(&self, chapter: TreeID) -> Option<TreeID> {
        if self.node(chapter).ok()?.kind() != NodeKind::Chapter {
            return None;
        }
        let [only] = self.children(chapter)[..] else {
            return None;
        };
        let scene = self.node(only).ok()?;
        (scene.kind() == NodeKind::Scene && blank(&scene.title()) && scene.include_in_compile()).then_some(only)
    }

    /// The page this scene is the text of.
    pub fn page_chapter(&self, scene: TreeID) -> Option<TreeID> {
        let parent = self.node(scene).ok()?.parent()?;
        (self.page_scene(parent) == Some(scene)).then_some(parent)
    }

    /// What the author sees for `id` in a list, and what renaming, moving or
    /// trashing it acts on: a page's chapter in place of its scene.
    pub fn item(&self, id: TreeID) -> TreeID {
        self.page_chapter(id).unwrap_or(id)
    }

    /// Every live item in tree order, each page once.
    pub fn items(&self) -> Vec<TreeID> {
        let mut items = self.all_nodes();
        items.retain(|id| self.page_chapter(*id).is_none());
        items
    }

    /// Where the text of `id` is, if it has any: a page's is in its scene.
    pub fn text_node(&self, id: TreeID) -> Option<TreeID> {
        self.page_scene(id)
            .or_else(|| self.node(id).is_ok_and(|n| n.kind().has_body()).then_some(id))
    }

    /// The title to show for `id`. Never stored: a scene without a title is
    /// numbered by its place in the chapter.
    pub fn display_title(&self, id: TreeID) -> String {
        let id = self.item(id);
        let Ok(node) = self.node(id) else {
            return String::new();
        };
        let title = node.title();
        if !blank(&title) {
            return title;
        }
        match node.kind() {
            NodeKind::Scene => match self.scene_number(id) {
                Some(n) => format!("Scene {n}"),
                None => "Untitled scene".into(),
            },
            NodeKind::Chapter => "Untitled chapter".into(),
            _ => "Untitled".into(),
        }
    }

    /// `display_title` for places that don't show the chapter, where "Scene 2"
    /// alone could be in any of them.
    pub fn full_title(&self, id: TreeID) -> String {
        let id = self.item(id);
        let title = self.display_title(id);
        let chapter = self
            .node(id)
            .ok()
            .filter(|n| blank(&n.title()))
            .and_then(|n| n.parent());
        match chapter.filter(|_| self.can_be_untitled(id)) {
            Some(chapter) => format!("{title} of {}", self.display_title(chapter)),
            None => title,
        }
    }

    fn scene_number(&self, scene: TreeID) -> Option<usize> {
        let parent = self.node(scene).ok()?.parent()?;
        if self.node(parent).ok()?.kind() != NodeKind::Chapter {
            return None;
        }
        let is_scene = |id: &TreeID| self.node(*id).is_ok_and(|n| n.kind() == NodeKind::Scene);
        let mut scenes = self.children(parent).into_iter().filter(is_scene);
        scenes.position(|id| id == scene).map(|i| i + 1)
    }

    /// Whether `id` may lose its title, because a number then stands in for it.
    pub fn can_be_untitled(&self, id: TreeID) -> bool {
        self.scene_number(id).is_some()
    }

    /// A new page, last in `parent`. Commit once, so both parts travel together.
    pub fn create_chapter(&self, parent: TreeID) -> Result<TreeID> {
        let chapter = self.create_node(parent, NodeKind::Chapter, NEW_CHAPTER)?;
        self.add_scene(chapter)?;
        Ok(chapter)
    }

    /// A new page right after `sibling`.
    pub fn create_chapter_after(&self, sibling: TreeID) -> Result<TreeID> {
        let chapter = self.create_node_after(sibling, NodeKind::Chapter, NEW_CHAPTER)?;
        self.add_scene(chapter)?;
        Ok(chapter)
    }

    /// An unnamed scene at the end of `chapter`.
    pub fn add_scene(&self, chapter: TreeID) -> Result<TreeID> {
        self.create_node(chapter, NodeKind::Scene, "")
    }

    /// An unnamed scene right after `scene`.
    pub fn add_scene_after(&self, scene: TreeID) -> Result<TreeID> {
        self.create_node_after(scene, NodeKind::Scene, "")
    }

    /// Whether `id` and everything around it is in the finished book.
    pub fn is_in_book(&self, id: TreeID) -> bool {
        let mut cur = Some(id);
        while let Some(node) = cur.and_then(|id| self.node(id).ok()) {
            if !node.include_in_compile() {
                return false;
            }
            cur = node.parent();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::Space;

    fn page(p: &Project, title: &str) -> (TreeID, TreeID) {
        let chapter = p.create_chapter(p.root(Space::Manuscript)).unwrap();
        p.node(chapter).unwrap().set_title(title).unwrap();
        (chapter, p.page_scene(chapter).unwrap())
    }

    fn write(p: &Project, id: TreeID, text: &str) {
        p.node(id).unwrap().body().unwrap().insert(0, text).unwrap();
    }

    fn copy_of(p: &Project) -> Project {
        let copy = Project::new_in_memory("Book").unwrap();
        copy.import_bytes(&p.export_snapshot().unwrap()).unwrap();
        copy
    }

    #[test]
    fn a_page_is_a_chapter_with_one_unnamed_scene_in_the_book() {
        let p = Project::new_in_memory("Book").unwrap();
        let (chapter, scene) = page(&p, "Dawn");
        assert_eq!(p.page_chapter(scene), Some(chapter));
        assert_eq!((p.item(scene), p.item(chapter)), (chapter, chapter));
        assert_eq!(p.items(), [chapter]);
        assert_eq!((p.text_node(chapter), p.text_node(scene)), (Some(scene), Some(scene)));
        assert_eq!(p.display_title(scene), "Dawn");
        assert_eq!(p.node(scene).unwrap().title(), "");

        let node = p.node(scene).unwrap();
        node.set_include_in_compile(false).unwrap();
        assert_eq!(p.page_scene(chapter), None);
        assert_eq!(p.display_title(scene), "Scene 1");
        node.set_include_in_compile(true).unwrap();

        node.set_title("The boat").unwrap();
        assert_eq!(p.page_scene(chapter), None, "a book made before pages shows both");
        assert_eq!(p.display_title(scene), "The boat");
        node.set_title("  ").unwrap();
        assert_eq!(p.page_scene(chapter), Some(scene));
    }

    #[test]
    fn other_shapes_are_not_pages() {
        let p = Project::new_in_memory("Book").unwrap();
        let root = p.root(Space::Manuscript);
        let empty = p.create_node(root, NodeKind::Chapter, "Empty").unwrap();
        let act = p.create_node(root, NodeKind::Act, "Act").unwrap();
        let loose = p.create_node(act, NodeKind::Scene, "").unwrap();
        assert_eq!((p.page_scene(empty), p.page_scene(act)), (None, None));
        assert_eq!((p.page_chapter(loose), p.text_node(empty)), (None, None));
        assert_eq!(p.display_title(loose), "Untitled scene");
    }

    #[test]
    fn unnamed_scenes_are_numbered_by_place_and_the_last_one_left_is_a_page() {
        let p = Project::new_in_memory("Book").unwrap();
        let (chapter, first) = page(&p, "Dawn");
        write(&p, first, "One.");
        let last = p.add_scene(chapter).unwrap();
        let middle = p.add_scene_after(first).unwrap();
        let titles = || [first, middle, last].map(|id| p.display_title(id));
        assert_eq!(titles(), ["Scene 1", "Scene 2", "Scene 3"]);

        p.node(middle).unwrap().set_title("The boat").unwrap();
        p.move_after(first, last).unwrap();
        assert_eq!(titles(), ["Scene 3", "The boat", "Scene 2"]);
        assert_eq!(p.node(first).unwrap().title(), "", "the number is never saved");
        let full = [first, middle, chapter].map(|id| p.full_title(id));
        assert_eq!(full, ["Scene 3 of Dawn", "The boat", "Dawn"]);

        p.trash_node(middle).unwrap();
        p.trash_node(last).unwrap();
        assert_eq!(p.page_scene(chapter), Some(first));
        assert_eq!(
            (p.display_title(first), p.full_title(first)),
            ("Dawn".into(), "Dawn".into())
        );
        assert_eq!(p.full_title(last), "Untitled scene");

        p.restore_node(last).unwrap();
        assert_eq!(p.page_scene(chapter), None);
        assert_eq!(p.display_title(last), "Scene 1");
        assert_eq!(p.node(first).unwrap().plain_text(), "One.");
    }

    #[test]
    fn a_scene_moved_out_is_untitled_and_keeps_its_words() {
        let p = Project::new_in_memory("Book").unwrap();
        let (chapter, first) = page(&p, "Dawn");
        let second = p.add_scene(chapter).unwrap();
        write(&p, second, "Two.");
        p.move_into(second, p.root(Space::Manuscript)).unwrap();
        assert_eq!(p.display_title(second), "Untitled scene");
        assert_eq!(p.node(second).unwrap().plain_text(), "Two.");
        assert_eq!(p.page_scene(chapter), Some(first));
    }

    #[test]
    fn a_page_is_copied_trashed_and_restored_whole() {
        let p = Project::new_in_memory("Book").unwrap();
        let (chapter, scene) = page(&p, "Dawn");
        write(&p, scene, "One.");
        let copy = p.duplicate_node(chapter).unwrap();
        let copied = p.page_scene(copy).expect("the copy is a page too");
        assert_eq!(p.display_title(copied), "Dawn copy");
        assert_eq!(p.node(copied).unwrap().plain_text(), "One.");

        p.trash_node(chapter).unwrap();
        assert_eq!(p.display_title(scene), "Dawn");
        p.restore_node(chapter).unwrap();
        assert_eq!(p.children(p.root(Space::Manuscript)), [chapter, copy]);
        assert_eq!(p.page_scene(chapter), Some(scene));

        let twin = p.duplicate_node(scene).unwrap();
        assert_eq!(p.node(twin).unwrap().title(), "", "an unnamed scene's copy is unnamed");
        assert_eq!(p.display_title(twin), "Scene 2");
    }

    #[test]
    fn two_computers_adding_a_scene_to_one_page_keep_all_three() {
        let a = Project::new_in_memory("Book").unwrap();
        let (chapter, scene) = page(&a, "Dawn");
        a.commit_meta();
        let b = copy_of(&a);
        for (p, text) in [(&a, "From a."), (&b, "From b.")] {
            write(p, p.add_scene(chapter).unwrap(), text);
            p.commit_meta();
        }
        a.import_bytes(&b.export_snapshot().unwrap()).unwrap();
        b.import_bytes(&a.export_snapshot().unwrap()).unwrap();
        assert_eq!(a.children(chapter), b.children(chapter));
        assert_eq!(a.children(chapter).len(), 3);
        assert_eq!(a.display_title(scene), "Scene 1");
        assert_eq!(a.page_scene(chapter), None);
    }

    #[test]
    fn a_new_chapter_is_one_change() {
        let p = Project::new_in_memory("Book").unwrap();
        p.commit_meta();
        let before = p.doc.state_vv();
        p.create_chapter(p.root(Space::Manuscript)).unwrap();
        p.commit_meta();
        let changes = p.doc.export_json_updates(&before, &p.doc.state_vv()).changes;
        assert_eq!(changes.len(), 1);
    }

    #[test]
    fn a_page_left_out_is_still_a_page_and_its_words_do_not_count() {
        let p = Project::new_in_memory("Book").unwrap();
        let (chapter, scene) = page(&p, "Dawn");
        write(&p, scene, "Two words");
        assert_eq!(p.manuscript_word_count(), 2);
        p.node(chapter).unwrap().set_include_in_compile(false).unwrap();
        assert_eq!(p.page_scene(chapter), Some(scene));
        assert!(!p.is_in_book(scene));
        assert_eq!(p.manuscript_word_count(), 0);
    }
}
