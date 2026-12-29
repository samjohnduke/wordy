//! A range of text that can be found again after edits made elsewhere.

use std::ops::Range;

use wordy_doc::loro::cursor::{Cursor, Side};
use wordy_doc::loro::{LoroDoc, LoroText};

pub(crate) struct RangeAnchor {
    start: Option<Cursor>,
    /// On the last character, so text added right after stays outside.
    last: Option<Cursor>,
    was: String,
}

impl RangeAnchor {
    pub fn new(text: &LoroText, r: &Range<usize>) -> Self {
        RangeAnchor {
            start: text.get_cursor(r.start, Side::Left),
            last: (!r.is_empty())
                .then(|| text.get_cursor(r.end - 1, Side::Left))
                .flatten(),
            was: text.slice(r.start, r.end).unwrap_or_default(),
        }
    }

    /// Where the range is now, or `None` if its text was changed or removed.
    pub fn find(&self, doc: &LoroDoc, text: &LoroText) -> Option<Range<usize>> {
        let start = doc.get_cursor_pos(self.start.as_ref()?).ok()?;
        if self.was.is_empty() {
            return Some(start.current.pos..start.current.pos);
        }
        let last = doc.get_cursor_pos(self.last.as_ref()?).ok()?;
        // Loro sends a new cursor when the character it was on is gone.
        if start.update.is_some() || last.update.is_some() {
            return None;
        }
        let r = start.current.pos..last.current.pos + 1;
        (text.slice(r.start, r.end).ok()? == self.was).then_some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Anchor `r` of `before`, apply `edit` on another machine, find it again.
    fn after(before: &str, r: Range<usize>, edit: impl Fn(&LoroText)) -> Option<(Range<usize>, String)> {
        let doc = LoroDoc::new();
        let text = doc.get_text("body");
        text.insert(0, before).unwrap();
        let anchor = RangeAnchor::new(&text, &r);
        doc.commit();
        let there = doc.fork();
        edit(&there.get_text("body"));
        there.commit();
        doc.import(&there.export(wordy_doc::loro::ExportMode::all_updates()).unwrap())
            .unwrap();
        let r = anchor.find(&doc, &text)?;
        Some((r.clone(), text.slice(r.start, r.end).unwrap()))
    }

    #[test]
    fn follows_its_text_past_edits_around_it() {
        let found = |edit: fn(&LoroText)| after("one 二つ three\n", 4..6, edit);
        let at = |r: Range<usize>| Some((r, "二つ".to_string()));
        assert_eq!(found(|t| t.insert(0, "Héllo ").unwrap()), at(10..12));
        assert_eq!(found(|t| t.insert(4, "x").unwrap()), at(5..7));
        assert_eq!(found(|t| t.insert(6, "x").unwrap()), at(4..6));
        assert_eq!(found(|t| t.delete(0, 4).unwrap()), at(0..2));
    }

    #[test]
    fn is_lost_when_its_text_changes() {
        let found = |edit: fn(&LoroText)| after("the the kk\n", 0..4, edit);
        assert_eq!(found(|t| t.delete(0, 4).unwrap()), None, "not the next one like it");
        assert_eq!(found(|t| t.insert(2, "x").unwrap()), None);
        assert_eq!(found(|t| t.delete(3, 1).unwrap()), None);
        assert_eq!(after("the the kk\n", 8..9, |t| t.delete(8, 1).unwrap()), None);
    }

    #[test]
    fn an_insertion_point_moves_like_a_caret() {
        let found = |edit: fn(&LoroText)| after("one two\n", 4..4, edit).map(|(r, _)| r);
        assert_eq!(found(|t| t.insert(0, "Hi ").unwrap()), Some(7..7));
        assert_eq!(found(|t| t.delete(0, 7).unwrap()), Some(0..0));
    }
}
