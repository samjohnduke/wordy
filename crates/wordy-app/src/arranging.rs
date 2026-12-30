//! Undo for changes to the book other than its text: what was added, moved,
//! named, left out or thrown away in this window, and where each change falls
//! among the edits to text.

use anyhow::Result;
use wordy_doc::{Place, Project, TreeID};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Back,
    Forward,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Trashed,
    Restored,
    Moved {
        from: Place,
        to: Place,
    },
    Included(bool),
    Renamed {
        from: String,
        to: String,
        /// The old name was among the other names already.
        known: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Step {
    pub id: TreeID,
    pub change: Change,
    /// What to open once this brings `id` back from the trash.
    pub open: Option<TreeID>,
    name: String,
}

impl Step {
    /// Call before `id` goes in the trash, where a numbered scene has no number.
    pub fn new(project: &Project, id: TreeID, change: Change) -> Self {
        Self {
            id,
            change,
            open: None,
            name: project.full_title(id),
        }
    }

    /// Whether it is easy enough to do by accident to offer Undo there and then.
    pub fn offers_undo(&self) -> bool {
        matches!(self.change, Change::Moved { .. } | Change::Trashed)
    }

    /// False, changing nothing, if `id` is no longer as this left it.
    fn go(&mut self, p: &Project, way: Way) -> Result<bool> {
        let (id, back) = (self.id, way == Way::Back);
        match &self.change {
            Change::Added => {
                if back {
                    let title = p.node(id)?.title();
                    self.name = match title.trim() {
                        "" => "Untitled scene".into(),
                        title => title.into(),
                    };
                }
                set_trashed(p, id, back)
            }
            Change::Trashed => set_trashed(p, id, !back),
            Change::Restored => set_trashed(p, id, back),
            Change::Moved { from, to } => {
                let (here, there) = if back { (to, from) } else { (from, to) };
                Ok(p.node(id)?.parent() == Some(here.parent) && p.move_to(id, there)?)
            }
            Change::Included(included) => {
                let node = p.node(id)?;
                let to = *included != back;
                if node.include_in_compile() == to {
                    return Ok(false);
                }
                node.set_include_in_compile(to)?;
                Ok(true)
            }
            Change::Renamed { from, to, known } => {
                let node = p.node(id)?;
                let (here, there) = if back { (to, from) } else { (from, to) };
                if node.title() != *here {
                    return Ok(false);
                }
                node.set_title(there)?;
                // Keeping the old name after a rename adds it to the others.
                if back && !known {
                    node.remove_alias(from)?;
                }
                Ok(true)
            }
        }
    }

    pub fn said(&self, way: Way) -> String {
        let back = way == Way::Back;
        let name = format!("“{}”", self.name);
        match &self.change {
            Change::Moved { .. } if back => format!("{name} is back where it was."),
            Change::Moved { .. } => format!("Moved {name}."),
            Change::Renamed { .. } if back => "The old name is back.".into(),
            Change::Renamed { .. } => "The new name is back.".into(),
            Change::Included(included) if *included != back => format!("{name} is in the book."),
            Change::Included(_) => format!("{name} is left out of the book."),
            Change::Added | Change::Restored if back => format!("{name} is in the trash."),
            Change::Trashed if !back => format!("{name} is in the trash."),
            Change::Added | Change::Restored | Change::Trashed => format!("{name} is back."),
        }
    }
}

fn set_trashed(p: &Project, id: TreeID, trashed: bool) -> Result<bool> {
    if trashed && p.is_live(id) {
        p.trash_node(id)?;
    } else if !trashed && p.is_trashed(id) {
        p.restore_node(id)?;
    } else {
        return Ok(false);
    }
    Ok(true)
}

struct Entry {
    step: Step,
    /// Edits to text between this step and the one before it, in the direction of travel.
    edits: usize,
}

/// An undo or redo that was tried.
pub struct Travelled {
    /// The step taken, unless the book has changed too much since.
    pub step: Option<Step>,
    pub said: String,
}

#[derive(Default)]
pub struct Arranging {
    past: Vec<Entry>,
    future: Vec<Entry>,
    edits_since: usize,
    edits_ahead: usize,
}

impl Arranging {
    pub fn add(&mut self, step: Step) {
        let edits = std::mem::take(&mut self.edits_since);
        self.past.push(Entry { step, edits });
        self.forget_future();
    }

    /// Text was edited, by as much as one undo there takes back.
    pub fn edited(&mut self) {
        self.edits_since += 1;
        self.forget_future();
    }

    fn forget_future(&mut self) {
        self.future.clear();
        self.edits_ahead = 0;
    }

    /// The caller commits. `None` when there is nothing to undo or redo.
    pub fn travel(&mut self, project: &Project, way: Way) -> Option<Travelled> {
        let (behind, ahead, edits_behind, edits_ahead) = match way {
            Way::Back => (
                &mut self.past,
                &mut self.future,
                &mut self.edits_since,
                &mut self.edits_ahead,
            ),
            Way::Forward => (
                &mut self.future,
                &mut self.past,
                &mut self.edits_ahead,
                &mut self.edits_since,
            ),
        };
        let Entry { mut step, edits } = behind.pop()?;
        *edits_behind += edits;
        let went = step.go(project, way).unwrap_or_else(|e| {
            tracing::warn!("{way:?} over {:?}: {e:#}", step.change);
            false
        });
        if !went {
            let verb = if way == Way::Back { "undone" } else { "redone" };
            return Some(Travelled {
                step: None,
                said: format!("That can’t be {verb}, because it has changed since."),
            });
        }
        ahead.push(Entry {
            step: step.clone(),
            edits: std::mem::take(edits_ahead),
        });
        Some(Travelled {
            said: step.said(way),
            step: Some(step),
        })
    }

    /// With the cursor in the text, whether a step comes before any more edits to it.
    pub fn comes_next(&self, way: Way) -> bool {
        match way {
            Way::Back => self.edits_since == 0 && !self.past.is_empty(),
            Way::Forward => self.edits_ahead == 0 && !self.future.is_empty(),
        }
    }

    /// An edit to text was undone or redone.
    pub fn text_travelled(&mut self, way: Way) {
        let (behind, ahead) = match way {
            Way::Back => (&mut self.edits_since, &mut self.edits_ahead),
            Way::Forward => (&mut self.edits_ahead, &mut self.edits_since),
        };
        *behind = behind.saturating_sub(1);
        *ahead += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::Way::{Back, Forward};
    use super::*;
    use wordy_doc::{NodeKind, Space};

    struct Book {
        p: Project,
        done: Arranging,
        root: TreeID,
        ids: [TreeID; 3],
    }

    fn book() -> Book {
        let p = Project::new_in_memory("t").unwrap();
        let root = p.root(Space::Manuscript);
        let ids = ["One", "Two", "Three"].map(|t| p.create_node(root, NodeKind::Chapter, t).unwrap());
        Book {
            p,
            done: Arranging::default(),
            root,
            ids,
        }
    }

    impl Book {
        fn go(&mut self, way: Way) -> Option<String> {
            self.done.travel(&self.p, way).map(|t| t.said)
        }
        fn did(&mut self, id: TreeID, change: Change) {
            self.done.add(Step::new(&self.p, id, change));
        }
        fn move_after(&mut self, id: TreeID, sibling: TreeID) {
            let from = self.p.place_of(id).unwrap();
            self.p.move_after(id, sibling).unwrap();
            let to = self.p.place_of(id).unwrap();
            self.did(id, Change::Moved { from, to });
        }
        fn trash(&mut self, id: TreeID) {
            self.did(id, Change::Trashed);
            self.p.trash_node(id).unwrap();
        }
        fn rename(&mut self, id: TreeID, to: &str) {
            let node = self.p.node(id).unwrap();
            let (from, known) = (node.title(), node.aliases().contains(&node.title()));
            node.set_title(to).unwrap();
            let to = to.into();
            self.did(id, Change::Renamed { from, to, known });
        }
        fn order(&self) -> Vec<TreeID> {
            self.p.children(self.root)
        }
    }

    const STALE: &str = "That can’t be undone, because it has changed since.";

    #[test]
    fn steps_go_back_and_forward_in_order() {
        let mut b = book();
        let [one, two, three] = b.ids;
        b.move_after(one, three);
        b.trash(two);
        assert_eq!(b.order(), [three, one]);

        assert_eq!(b.go(Back).unwrap(), "“Two” is back.");
        assert_eq!(b.order(), [two, three, one]);
        assert_eq!(b.go(Back).unwrap(), "“One” is back where it was.");
        assert_eq!(b.order(), [one, two, three]);
        assert_eq!(b.go(Back), None);

        assert_eq!(b.go(Forward).unwrap(), "Moved “One”.");
        assert_eq!(b.go(Forward).unwrap(), "“Two” is in the trash.");
        assert_eq!(b.order(), [three, one]);
        assert_eq!(b.go(Forward), None);
    }

    #[test]
    fn undoing_something_added_keeps_what_was_written_in_it() {
        let mut b = book();
        let chapter = b.p.create_chapter(b.root).unwrap();
        b.did(chapter, Change::Added);
        let scene = b.p.page_scene(chapter).unwrap();
        b.p.node(scene).unwrap().body().unwrap().insert(0, "Dawn").unwrap();
        b.p.node(chapter).unwrap().set_title("The boat").unwrap();

        assert_eq!(b.go(Back).unwrap(), "“The boat” is in the trash.");
        assert_eq!(b.order(), b.ids);
        assert_eq!(b.go(Forward).unwrap(), "“The boat” is back.");
        assert_eq!(b.p.node(scene).unwrap().plain_text(), "Dawn");

        let loose = b.p.add_scene_after(scene).unwrap();
        b.did(loose, Change::Added);
        assert_eq!(b.go(Back).unwrap(), "“Untitled scene” is in the trash.");
    }

    #[test]
    fn restoring_and_leaving_out_go_both_ways() {
        let mut b = book();
        let [one, two, _] = b.ids;
        b.p.trash_node(one).unwrap();
        b.did(one, Change::Restored);
        b.p.restore_node(one).unwrap();
        b.p.node(two).unwrap().set_include_in_compile(false).unwrap();
        b.did(two, Change::Included(false));

        assert_eq!(b.go(Back).unwrap(), "“Two” is in the book.");
        assert!(b.p.node(two).unwrap().include_in_compile());
        assert_eq!(b.go(Forward).unwrap(), "“Two” is left out of the book.");
        assert!(!b.p.node(two).unwrap().include_in_compile());
        b.go(Back);
        assert_eq!(b.go(Back).unwrap(), "“One” is in the trash.");
        assert!(b.p.is_trashed(one));
    }

    #[test]
    fn undoing_a_rename_drops_the_old_name_only_if_the_rename_kept_it() {
        for known in [false, true] {
            let mut b = book();
            let mara =
                b.p.create_node(b.p.root(Space::World), NodeKind::Entity, "Mara")
                    .unwrap();
            let node = b.p.node(mara).unwrap();
            if known {
                node.add_alias("Mara").unwrap();
            }
            b.rename(mara, "Marta");
            node.add_alias("Mara").unwrap();

            assert_eq!(b.go(Back).unwrap(), "The old name is back.");
            assert_eq!(node.title(), "Mara");
            assert_eq!(node.aliases().is_empty(), !known);
            assert_eq!(b.go(Forward).unwrap(), "The new name is back.");
            assert_eq!(node.title(), "Marta");
        }
    }

    #[test]
    fn what_has_changed_since_is_left_alone() {
        let mut b = book();
        let [one, two, three] = b.ids;
        b.rename(one, "Uno");
        b.move_after(one, two);
        b.trash(three);

        b.p.delete_node(three).unwrap();
        b.p.move_into(one, two).unwrap();
        b.p.node(one).unwrap().set_title("First").unwrap();

        assert_eq!(b.go(Back).unwrap(), STALE);
        assert_eq!(b.go(Back).unwrap(), STALE);
        assert_eq!(b.p.children(two), [one]);
        assert_eq!(b.go(Back).unwrap(), STALE);
        assert_eq!(b.p.node(one).unwrap().title(), "First");
        assert_eq!(b.go(Back), None);
        assert_eq!(b.go(Forward), None);
    }

    #[test]
    fn a_new_change_forgets_what_was_undone() {
        let mut b = book();
        let [one, two, three] = b.ids;
        b.move_after(one, three);
        b.go(Back);
        b.trash(two);
        assert_eq!(b.go(Forward), None);

        b.go(Back);
        b.done.edited();
        assert_eq!(b.go(Forward), None);
    }

    #[test]
    fn in_the_text_whichever_came_last_goes_first() {
        let mut b = book();
        let [one, _, three] = b.ids;
        b.done.edited();
        b.move_after(one, three);
        b.done.edited();

        assert!(!b.done.comes_next(Back));
        b.done.text_travelled(Back);
        assert!(b.done.comes_next(Back));
        b.go(Back);
        assert!(!b.done.comes_next(Back));
        b.done.text_travelled(Back);

        assert!(!b.done.comes_next(Forward));
        b.done.text_travelled(Forward);
        assert!(b.done.comes_next(Forward));
        b.go(Forward);
        assert!(!b.done.comes_next(Forward));
        b.done.text_travelled(Forward);
        assert!(!b.done.comes_next(Back));
    }

    #[test]
    fn only_easy_mistakes_offer_undo() {
        let b = book();
        let offers = |change| Step::new(&b.p, b.ids[0], change).offers_undo();
        let place = b.p.place_of(b.ids[0]).unwrap();
        assert!(offers(Change::Trashed));
        assert!(offers(Change::Moved { from: place, to: place }));
        assert!(!offers(Change::Added));
        assert!(!offers(Change::Included(false)));
    }
}
