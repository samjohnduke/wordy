//! Carrying a renamed entry's new name into the text.

use std::ops::Range;

use anyhow::Result;
use loro::{CommitOptions, TreeID};

use crate::marks;
use crate::mentions::Matcher;
use crate::paragraphs::Paragraphs;
use crate::project::Project;

/// One entry's change of name, able to find the old name in a body.
#[derive(Debug, Clone)]
pub struct Rename {
    pub entity: TreeID,
    pub from: String,
    pub to: String,
    everyone: Matcher,
}

impl Rename {
    /// The new text for every use of the old name in the body of `node`, in order.
    /// Uses that could mean another entry are left out.
    pub fn edits(&self, paras: &Paragraphs, node: Option<TreeID>) -> Vec<(Range<usize>, String)> {
        if node == Some(self.entity) {
            return Vec::new();
        }
        let id = self.entity.to_string();
        let links = paras.link_spans();
        let mut out = Vec::new();
        for p in paras.iter() {
            for m in self.everyone.scan(&p.text) {
                let found = &p.text[m.range.clone()];
                if found.to_lowercase() != self.from.to_lowercase() {
                    continue;
                }
                let start = p.start_cp + p.byte_to_cp(m.range.start);
                let end = p.start_cp + p.byte_to_cp(m.range.end);
                let mut linked = links.iter().filter(|(l, _)| l.start < end && start < l.end).peekable();
                let ours = match linked.peek() {
                    Some(_) => linked.all(|(_, to)| *to == id),
                    None => m.candidates == [self.entity],
                };
                if ours {
                    out.push((start, found.to_string()));
                }
            }
        }
        out.sort_by_key(|(start, _)| *start);
        out.into_iter()
            .filter_map(|(start, found)| {
                let to = cased_like(&found, &self.from, &self.to);
                (to != found).then(|| (start..start + found.chars().count(), to))
            })
            .collect()
    }
}

fn has_article(name: &str) -> bool {
    let first = name.split_whitespace().next().unwrap_or_default().to_lowercase();
    matches!(first.as_str(), "the" | "a" | "an") && name.split_whitespace().nth(1).is_some()
}

/// `to`, written the way the text had `from`: MARA becomes MARTA, and "the
/// Ferryman" does not gain a capital in the middle of a sentence.
fn cased_like(found: &str, from: &str, to: &str) -> String {
    let shouted = |s: &str| s.chars().any(char::is_uppercase) && !s.chars().any(char::is_lowercase);
    if shouted(found) && !shouted(from) {
        return to.to_uppercase();
    }
    let capital = |s: &str| s.chars().next().is_some_and(char::is_uppercase);
    let mut rest = to.chars();
    let Some(first) = rest.next() else {
        return String::new();
    };
    if capital(found) && !capital(from) {
        return first.to_uppercase().chain(rest).collect();
    }
    if !capital(found) && capital(from) && has_article(to) {
        return first.to_lowercase().chain(rest).collect();
    }
    to.to_string()
}

impl Project {
    pub fn rename(&self, entity: TreeID, from: &str, to: &str) -> Rename {
        let from = from.trim().to_string();
        let mut names = self.entity_names();
        for e in names.iter_mut().filter(|e| e.id == entity) {
            e.names.push(from.clone());
        }
        Rename {
            entity,
            to: to.trim().to_string(),
            from,
            everyone: Matcher::new(&names),
        }
    }

    /// Every live page that uses the old name, and how many times.
    pub fn uses_of_old_name(&self, rename: &Rename) -> Vec<(TreeID, usize)> {
        self.all_nodes()
            .into_iter()
            .filter_map(|id| {
                let body = self.node(id).ok()?.body_if_exists()?;
                let uses = rename.edits(&Paragraphs::from_text(&body), Some(id)).len();
                (uses > 0).then_some((id, uses))
            })
            .collect()
    }

    /// Go on recognising the old name, if the text still uses it.
    pub fn keep_old_name(&self, rename: &Rename) -> Result<()> {
        if !self.uses_of_old_name(rename).is_empty() {
            self.node(rename.entity)?.add_alias(&rename.from)?;
            self.commit_meta();
        }
        Ok(())
    }

    /// Rewrite the old name in one body, as one commit under `origin`.
    pub fn apply_rename(&self, node: TreeID, rename: &Rename, origin: &str) -> Result<usize> {
        let Some(body) = self.node(node)?.body_if_exists() else {
            return Ok(0);
        };
        let paras = Paragraphs::from_text(&body);
        let edits = rename.edits(&paras, Some(node));
        if !edits.is_empty() {
            marks::replace(&body, &paras, &edits);
            self.doc.commit_with(CommitOptions::default().origin(origin));
        }
        Ok(edits.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::{NodeKind, Space};
    use crate::project::BULK_ORIGIN;

    struct Book {
        p: Project,
        mara: TreeID,
        scene: TreeID,
    }

    fn book(text: &str) -> Book {
        let p = Project::new_in_memory("t").unwrap();
        let mara = p.create_node(p.root(Space::World), NodeKind::Entity, "Mara").unwrap();
        let scene = p
            .create_node(p.root(Space::Manuscript), NodeKind::Scene, "Dawn")
            .unwrap();
        p.node(scene).unwrap().body().unwrap().insert(0, text).unwrap();
        Book { p, mara, scene }
    }

    impl Book {
        fn entry(&self, name: &str) -> TreeID {
            self.p
                .create_node(self.p.root(Space::World), NodeKind::Entity, name)
                .unwrap()
        }

        fn renamed(&self, from: &str, to: &str) -> String {
            self.p.node(self.mara).unwrap().set_title(to).unwrap();
            let rename = self.p.rename(self.mara, from, to);
            self.p.apply_rename(self.scene, &rename, BULK_ORIGIN).unwrap();
            self.p.node(self.scene).unwrap().plain_text()
        }
    }

    #[test]
    fn every_recognised_use_changes_and_nothing_else() {
        let b = book("Mara ran. Mara’s hat, Mara's coat. MARA! A mara, Marathon, Tamara.");
        assert_eq!(
            b.renamed("Mara", "Marta"),
            "Marta ran. Marta’s hat, Marta's coat. MARTA! A mara, Marathon, Tamara."
        );
    }

    #[test]
    fn a_use_that_could_mean_another_entry_is_left_alone() {
        let b = book("Mara met Mara Vance.");
        b.entry("Mara Vance");
        assert_eq!(b.renamed("Mara", "Marta"), "Marta met Mara Vance.");

        let b = book("Mara met Mara.");
        b.entry("Mara");
        let body = b.p.node(b.scene).unwrap().body().unwrap();
        body.mark(9..13, "link", b.mara.to_string()).unwrap();
        assert_eq!(b.renamed("Mara", "Marta"), "Mara met Marta.", "a link settles it");

        let b = book("Mara met Mara.");
        let other = b.entry("Someone");
        let body = b.p.node(b.scene).unwrap().body().unwrap();
        body.mark(9..13, "link", other.to_string()).unwrap();
        assert_eq!(b.renamed("Mara", "Marta"), "Marta met Mara.");
    }

    #[test]
    fn a_longer_name_of_the_same_entry_stays() {
        let b = book("Mara, or Mara Vance.");
        assert_eq!(b.renamed("Mara", "Mara Vance"), "Mara Vance, or Mara Vance.");

        let b = book("Mara Vance.");
        let body = b.p.node(b.scene).unwrap().body().unwrap();
        body.mark(0..10, "link", b.mara.to_string()).unwrap();
        assert_eq!(b.renamed("Mara", "Mara Vance"), "Mara Vance.", "linked or not");
    }

    #[test]
    fn keeping_the_old_name_changes_no_text_and_still_finds_it() {
        let b = book("Mara ran.");
        b.p.node(b.mara).unwrap().set_title("Marta").unwrap();
        for old in ["Mara", "Bram"] {
            b.p.keep_old_name(&b.p.rename(b.mara, old, "Marta")).unwrap();
        }
        assert_eq!(b.p.node(b.mara).unwrap().aliases(), ["Mara"]);
        assert_eq!(b.p.node(b.scene).unwrap().plain_text(), "Mara ran.");
        assert_eq!(Matcher::new(&b.p.entity_names()).scan("Mara ran.").len(), 1);
    }

    #[test]
    fn a_change_of_capitals_only_asks_where_the_text_differs() {
        let b = book("Mara ran.");
        let same = b.p.rename(b.mara, "mara", "Mara");
        assert!(b.p.uses_of_old_name(&same).is_empty());
    }

    #[test]
    fn capitals_follow_the_sentence() {
        for (found, from, to, want) in [
            ("the Ferryman", "The Ferryman", "The Boatman", "the Boatman"),
            ("the Ferryman", "The Ferryman", "Mr Ash", "Mr Ash"),
            ("The captain", "the captain", "the skipper", "The skipper"),
            ("USS", "USS", "Nancy", "Nancy"),
        ] {
            assert_eq!(cased_like(found, from, to), want);
        }
    }

    #[test]
    fn links_styles_and_comments_stay() {
        let b = book("Then Mara’s hat.");
        let body = b.p.node(b.scene).unwrap().body().unwrap();
        body.mark(5..11, "link", b.mara.to_string()).unwrap();
        body.mark(5..9, "italic", true).unwrap();
        body.mark(5..9, "comment", "c1").unwrap();
        assert_eq!(b.renamed("Mara", "Jo"), "Then Jo’s hat.");
        let paras = Paragraphs::from_text(&body);
        assert_eq!(paras.link_spans(), [(5..9, b.mara.to_string())]);
        let jo = &paras.iter().next().unwrap().runs[1];
        assert!(jo.text == "Jo" && jo.marks.italic && jo.marks.comment.as_deref() == Some("c1"));
    }

    #[test]
    fn counts_live_pages_and_skips_the_entry_and_the_trash() {
        let b = book("Mara. Mara.");
        let entry = b.p.node(b.mara).unwrap().body().unwrap();
        entry.insert(0, "Mara is tall. Mara.").unwrap();
        entry.mark(0..4, "link", b.mara.to_string()).unwrap();
        let gone = b.p.duplicate_node(b.scene).unwrap();
        b.p.trash_node(gone).unwrap();
        b.p.node(b.mara).unwrap().set_title("Marta").unwrap();
        let rename = b.p.rename(b.mara, "Mara", "Marta");
        assert_eq!(b.p.uses_of_old_name(&rename), [(b.scene, 2)]);
        let absent = b.p.rename(b.mara, "Bram", "Marta");
        assert!(b.p.uses_of_old_name(&absent).is_empty());
    }
}
