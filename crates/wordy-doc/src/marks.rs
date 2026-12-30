//! Writing inline marks to a body, and swapping text without losing them.

use std::ops::Range;

use loro::LoroText;

use crate::{Highlight, Marks, Paragraphs};

pub fn set_mark(text: &LoroText, r: Range<usize>, key: &str, on: bool) {
    if r.is_empty() {
        return;
    }
    let res = if on {
        text.mark(r, key, true)
    } else {
        text.unmark(r, key)
    };
    if let Err(e) = res {
        tracing::warn!("mark {key} failed: {e}");
    }
}

pub fn set_highlight(text: &LoroText, r: Range<usize>, h: Option<Highlight>) {
    if r.is_empty() {
        return;
    }
    let res = match h {
        Some(h) => text.mark(r, "highlight", h.as_str()),
        None => text.unmark(r, "highlight"),
    };
    if let Err(e) = res {
        tracing::warn!("highlight mark failed: {e}");
    }
}

pub fn is_highlighted(paras: &Paragraphs, r: &Range<usize>) -> bool {
    let parts = segments(paras, r);
    !parts.is_empty() && parts.iter().all(|(_, m)| m.highlight.is_some())
}

/// Clear a highlight of any colour, or highlight in yellow whatever has none.
pub fn toggle_highlight(text: &LoroText, paras: &Paragraphs, r: Range<usize>) {
    if is_highlighted(paras, &r) {
        return set_highlight(text, r, None);
    }
    for (part, have) in segments(paras, &r) {
        if have.highlight.is_none() {
            set_highlight(text, part, Some(Highlight::Yellow));
        }
    }
}

/// The parts of `r` that share one set of marks, in order.
fn segments<'a>(paras: &'a Paragraphs, r: &Range<usize>) -> Vec<(Range<usize>, &'a Marks)> {
    let mut out = Vec::new();
    let first = paras.locate(r.start).para;
    for p in paras.iter().skip(first).take_while(|p| p.start_cp < r.end) {
        let mut cp = p.start_cp;
        for run in &p.runs {
            let n = run.text.chars().count();
            let seg = cp.max(r.start)..(cp + n).min(r.end);
            cp += n;
            if !seg.is_empty() {
                out.push((seg, &run.marks));
            }
        }
    }
    out
}

/// Make the inline marks over `r` exactly `want` (links included, comments
/// left alone), by diffing against `paras`, what the text currently carries.
pub fn apply(text: &LoroText, paras: &Paragraphs, r: Range<usize>, want: &Marks) {
    for (seg, have) in segments(paras, &r) {
        let bools: [(&str, bool, bool); 5] = [
            ("bold", want.bold, have.bold),
            ("italic", want.italic, have.italic),
            ("underline", want.underline, have.underline),
            ("strike", want.strike, have.strike),
            ("smallcaps", want.smallcaps, have.smallcaps),
        ];
        for (key, w, h) in bools {
            if w != h {
                set_mark(text, seg.clone(), key, w);
            }
        }
        if want.highlight != have.highlight {
            set_highlight(text, seg.clone(), want.highlight);
        }
        if want.link != have.link {
            let res = match &want.link {
                Some(target) => text.mark(seg.clone(), "link", target.as_str()),
                None => text.unmark(seg.clone(), "link"),
            };
            if let Err(e) = res {
                tracing::warn!("link mark failed: {e}");
            }
        }
    }
}

/// Swap each range of `paras` (in document order) for its new text, which takes
/// the marks of the first character it replaces and every comment on the rest.
pub fn replace(text: &LoroText, paras: &Paragraphs, edits: &[(Range<usize>, String)]) {
    for (r, with) in edits.iter().rev() {
        if let Err(e) = text.delete(r.start, r.len()) {
            tracing::warn!("delete failed: {e}");
        }
        if let Err(e) = text.insert(r.start, with) {
            tracing::warn!("insert failed: {e}");
        }
    }
    let now = Paragraphs::from_text(text);
    let (mut added, mut removed) = (0, 0);
    for (r, with) in edits {
        let start = r.start + added - removed;
        let n = with.chars().count();
        added += n;
        removed += r.len();
        let old = segments(paras, r);
        if let Some((_, first)) = old.first() {
            apply(text, &now, start..start + n, first);
        }
        let mut comments: Vec<&String> = old.iter().filter_map(|(_, m)| m.comment.as_ref()).collect();
        comments.dedup();
        // A character holds one comment, so several share the new text out.
        for (i, id) in comments.iter().enumerate().take(n) {
            let end = if i + 1 == comments.len() { n } else { i + 1 };
            if let Err(e) = text.mark(start + i..start + end, "comment", id.as_str()) {
                tracing::warn!("comment mark failed: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::configure_text_styles;
    use loro::LoroDoc;

    fn body(s: &str) -> LoroText {
        let doc = LoroDoc::new();
        configure_text_styles(&doc);
        let text = doc.get_text("body");
        text.insert(0, s).unwrap();
        text
    }

    fn swap(text: &LoroText, edits: &[(Range<usize>, &str)]) {
        let edits: Vec<_> = edits.iter().map(|(r, s)| (r.clone(), s.to_string())).collect();
        replace(text, &Paragraphs::from_text(text), &edits);
    }

    /// Each run as its text and marks: `b`old, `h`ighlight, link and comment ids.
    fn runs(text: &LoroText) -> Vec<(String, String)> {
        Paragraphs::from_text(text)
            .iter()
            .flat_map(|p| p.runs.clone())
            .map(|r| {
                let m = r.marks;
                let flags = [m.bold.then_some("b"), m.highlight.map(|_| "h")];
                let ids = [m.link.as_deref(), m.comment.as_deref()];
                let all: Vec<&str> = flags.into_iter().chain(ids).flatten().collect();
                (r.text, all.join(" "))
            })
            .collect()
    }

    fn is(text: &LoroText, want: &[(&str, &str)]) {
        let want: Vec<_> = want.iter().map(|(t, m)| (t.to_string(), m.to_string())).collect();
        assert_eq!(runs(text), want);
    }

    #[test]
    fn new_text_takes_the_formatting_link_and_comment_of_the_old() {
        let t = body("the boat sank, a boat\n");
        t.mark(4..8, "bold", true).unwrap();
        t.mark(4..8, "highlight", "green").unwrap();
        t.mark(4..8, "link", "l1").unwrap();
        t.mark(4..8, "comment", "c1").unwrap();
        swap(&t, &[(4..8, "schooner"), (17..21, "ship")]);
        is(&t, &[("the ", ""), ("schooner", "b h l1 c1"), (" sank, a ship", "")]);
    }

    #[test]
    fn mixed_formatting_follows_the_first_character() {
        let t = body("a boat b\n");
        t.mark(2..3, "bold", true).unwrap();
        t.mark(3..6, "link", "l1").unwrap();
        swap(&t, &[(2..6, "ship")]);
        is(&t, &[("a ", ""), ("ship", "b"), (" b", "")]);

        let t = body("bold then plain\n");
        t.mark(0..5, "bold", true).unwrap();
        swap(&t, &[(5..9, "than")]);
        is(&t, &[("bold ", "b"), ("than plain", "")]);
    }

    #[test]
    fn a_comment_on_part_of_the_old_text_stays() {
        let t = body("a boat sank\n");
        t.mark(4..11, "comment", "c1").unwrap();
        swap(&t, &[(2..6, "ship")]);
        is(&t, &[("a ", ""), ("ship sank", "c1")]);

        let t = body("a boat b\n");
        t.mark(2..4, "comment", "c1").unwrap();
        t.mark(4..6, "comment", "c2").unwrap();
        swap(&t, &[(2..6, "ship")]);
        is(&t, &[("a ", ""), ("s", "c1"), ("hip", "c2"), (" b", "")]);
    }

    #[test]
    fn replacements_of_other_lengths_and_scripts_land_in_place() {
        let t = body("aé bé\ncé\n");
        t.mark(4..5, "bold", true).unwrap();
        t.mark(7..8, "comment", "c1").unwrap();
        swap(&t, &[(1..2, ""), (4..5, "日本語"), (7..8, "👩‍👧")]);
        is(&t, &[("a b", ""), ("日本語", "b"), ("c", ""), ("👩‍👧", "c1")]);
    }

    #[test]
    fn highlighting_leaves_other_colours_and_clears_any() {
        let text = body("one two\nthree");
        text.mark(0..3, "highlight", "green").unwrap();
        let colours = |text: &LoroText| -> Vec<Option<&'static str>> {
            let paras = Paragraphs::from_text(text);
            let runs = paras.iter().flat_map(|p| p.runs.iter());
            runs.map(|r| r.marks.highlight.map(Highlight::as_str)).collect()
        };
        let toggle = |r| toggle_highlight(&text, &Paragraphs::from_text(&text), r);
        toggle(0..13);
        assert_eq!(colours(&text), [Some("green"), Some("yellow"), Some("yellow")]);
        toggle(0..13);
        assert_eq!(colours(&text), [None, None]);
        toggle(4..7);
        assert_eq!(colours(&text), [None, Some("yellow"), None]);
    }
}
