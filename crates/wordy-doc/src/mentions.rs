//! Entity mention detection: an Aho-Corasick automaton over every entity's
//! title and aliases, with whole-word boundary checks after each match.
//!
//! Shared by the editor (auto-link decorations) and the index (auto backlinks).

use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;

use aho_corasick::AhoCorasick;
use loro::TreeID;

use crate::paragraphs::Paragraphs;

/// One entity's names, as fed to the matcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityNames {
    pub id: TreeID,
    pub names: Vec<String>,
}

/// A detected mention: a byte range into the scanned text and every entity
/// whose name matches there. More than one candidate means the mention is
/// ambiguous and needs pinning to an explicit link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub range: Range<usize>,
    pub candidates: Vec<TreeID>,
}

impl Mention {
    pub fn is_ambiguous(&self) -> bool {
        self.candidates.len() > 1
    }
}

#[derive(Debug, Clone)]
pub struct Matcher {
    ac: Option<AhoCorasick>,
    /// Pattern index → entities sharing that (case-folded) name, each with
    /// the name as its author wrote it.
    owners: Vec<Vec<(TreeID, String)>>,
}

/// A letter, a digit, or an accent typed as its own character after a letter.
pub fn is_letter(c: char) -> bool {
    c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c)
}

fn is_word_char(c: char) -> bool {
    is_letter(c) || c == '_'
}

/// Lowercase without moving any byte: a letter whose lowercase form has a
/// different length stays as it is, so offsets into the result fit the input.
fn fold(s: &str) -> String {
    s.chars()
        .map(|c| {
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(l), None) if l.len_utf8() == c.len_utf8() => l,
                _ => c,
            }
        })
        .collect()
}

fn starts_with_capital(word: &str) -> bool {
    word.chars().find(|c| c.is_alphabetic()).is_some_and(char::is_uppercase)
}

/// Every word the author capitalised in `name` must be capitalised in `text`.
/// A leading article is let off, because "The Harbourmaster" is written "the
/// Harbourmaster" in the middle of a sentence.
fn casing_fits(name: &str, text: &str) -> bool {
    let several_words = name.split_whitespace().nth(1).is_some();
    name.split_whitespace()
        .zip(text.split_whitespace())
        .enumerate()
        .all(|(i, (n, t))| {
            let article = i == 0 && several_words && matches!(fold(n).as_str(), "the" | "a" | "an");
            article || !starts_with_capital(n) || starts_with_capital(t)
        })
}

impl Matcher {
    pub fn empty() -> Self {
        Self {
            ac: None,
            owners: Vec::new(),
        }
    }

    pub fn new(entries: &[EntityNames]) -> Self {
        let mut by_name: HashMap<String, usize> = HashMap::new();
        let mut patterns: Vec<String> = Vec::new();
        let mut owners: Vec<Vec<(TreeID, String)>> = Vec::new();
        for e in entries {
            for n in &e.names {
                let n = n.trim();
                if n.len() < 2 {
                    continue;
                }
                let ix = *by_name.entry(fold(n)).or_insert_with_key(|key| {
                    patterns.push(key.clone());
                    owners.push(Vec::new());
                    patterns.len() - 1
                });
                owners[ix].push((e.id, n.to_string()));
            }
        }
        if patterns.is_empty() {
            return Self::empty();
        }
        let ac = AhoCorasick::new(&patterns).ok();
        Self { ac, owners }
    }

    pub fn is_empty(&self) -> bool {
        self.ac.is_none()
    }

    /// Scan `text` for whole-word mentions. Ranges are byte offsets into `text`.
    pub fn scan(&self, text: &str) -> Vec<Mention> {
        let Some(ac) = &self.ac else {
            return Vec::new();
        };
        let mut found: Vec<Mention> = ac
            .find_overlapping_iter(&fold(text))
            .filter_map(|m| {
                let (start, end) = (m.start(), m.end());
                if text[..start].chars().next_back().is_some_and(is_word_char)
                    || text[end..].chars().next().is_some_and(is_word_char)
                {
                    return None;
                }
                let mut candidates: Vec<TreeID> = Vec::new();
                for (id, name) in &self.owners[m.pattern().as_usize()] {
                    if casing_fits(name, &text[start..end]) && !candidates.contains(id) {
                        candidates.push(*id);
                    }
                }
                (!candidates.is_empty()).then_some(Mention {
                    range: start..end,
                    candidates,
                })
            })
            .collect();
        // Leftmost, then longest, chosen after the checks above so that a long
        // name that fails them does not hide a shorter one that passes.
        found.sort_by_key(|m| (m.range.start, Reverse(m.range.end)));
        let mut covered = 0;
        found.retain(|m| {
            let keep = m.range.start >= covered;
            if keep {
                covered = m.range.end;
            }
            keep
        });
        found
    }

    /// Scan, dropping candidates equal to `exclude` (an entity's own sheet
    /// should not mention itself).
    pub fn scan_excluding(&self, text: &str, exclude: Option<TreeID>) -> Vec<Mention> {
        let mut v = self.scan(text);
        if let Some(x) = exclude {
            for m in &mut v {
                m.candidates.retain(|c| *c != x);
            }
            v.retain(|m| !m.candidates.is_empty());
        }
        v
    }

    /// The candidates of every mention in a body that no explicit link covers.
    pub fn scan_unlinked(&self, paras: &Paragraphs, exclude: Option<TreeID>) -> Vec<Vec<TreeID>> {
        let links = paras.link_spans();
        let mut out = Vec::new();
        for p in paras.iter() {
            for m in self.scan_excluding(&p.text, exclude) {
                let start = p.start_cp + p.byte_to_cp(m.range.start);
                let end = p.start_cp + p.byte_to_cp(m.range.end);
                if !links.iter().any(|(l, _)| l.start < end && start < l.end) {
                    out.push(m.candidates);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loro::TreeID;

    fn tid(n: u32) -> TreeID {
        TreeID {
            peer: 1,
            counter: n as i32,
        }
    }

    fn entity(n: u32, names: &[&str]) -> EntityNames {
        EntityNames {
            id: tid(n),
            names: names.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn found<'a>(m: &Matcher, text: &'a str) -> Vec<&'a str> {
        m.scan(text).into_iter().map(|h| &text[h.range]).collect()
    }

    #[test]
    fn whole_words_only() {
        let m = Matcher::new(&[entity(1, &["Anna", "the captain"]), entity(2, &["Annabel"])]);
        let hits = m.scan("Anna met Annabel, the captain. Hannah too.");
        let ranges: Vec<_> = hits.iter().map(|h| (h.range.clone(), h.candidates.clone())).collect();
        assert_eq!(
            ranges,
            vec![(0..4, vec![tid(1)]), (9..16, vec![tid(2)]), (18..29, vec![tid(1)])]
        );
    }

    #[test]
    fn a_separate_accent_is_part_of_the_word() {
        let m = Matcher::new(&[entity(1, &["Zoe"]), entity(2, &["Rene\u{301}"])]);
        assert_eq!(
            found(&m, "Zoe\u{308} met Zoe. Rene\u{301}’s hat"),
            ["Zoe", "Rene\u{301}"]
        );
        assert_eq!(m.scan("Zoe\u{308} met Zoe")[0].range, 10..13);
    }

    #[test]
    fn capitalised_names_need_a_capital() {
        let m = Matcher::new(&[entity(1, &["Will", "Grace"])]);
        let text = "Will said grace. She will go, WILL! Grace won't.";
        assert_eq!(found(&m, text), ["Will", "WILL", "Grace"]);
    }

    #[test]
    fn lowercase_names_match_any_case() {
        let m = Matcher::new(&[entity(1, &["the ledger"])]);
        let text = "The ledger. He shut the ledger. THE LEDGER";
        assert_eq!(found(&m, text), ["The ledger", "the ledger", "THE LEDGER"]);
    }

    #[test]
    fn each_word_of_a_name_keeps_its_own_capital() {
        let text = "The Harbourmaster met the Harbourmaster, not the harbourmaster. THE HARBOURMASTER";
        let expected = ["The Harbourmaster", "the Harbourmaster", "THE HARBOURMASTER"];
        for name in ["the Harbourmaster", "The Harbourmaster"] {
            assert_eq!(found(&Matcher::new(&[entity(1, &[name])]), text), expected, "{name}");
        }
        let m = Matcher::new(&[entity(1, &["Will Turner"])]);
        assert_eq!(found(&m, "will Turner, Will turner, Will Turner"), ["Will Turner"]);
    }

    #[test]
    fn same_spelling_with_different_casing() {
        let m = Matcher::new(&[entity(1, &["Hope"]), entity(2, &["hope"])]);
        let hits = m.scan("hope and Hope");
        assert_eq!(hits[0].candidates, vec![tid(2)]);
        assert_eq!(hits[1].candidates, vec![tid(1), tid(2)]);
        let m = Matcher::new(&[entity(1, &["Hope", "hope"])]);
        assert_eq!(m.scan("Hope")[0].candidates, vec![tid(1)]);
    }

    #[test]
    fn accented_capitals_follow_the_same_rule() {
        let m = Matcher::new(&[entity(1, &["Élise"]), entity(2, &["élève"])]);
        assert_eq!(found(&m, "Élise, élise, ÉLISE. Élève"), ["Élise", "ÉLISE", "Élève"]);
        assert_eq!(found(&m, "İİ Élise"), ["Élise"]);
    }

    #[test]
    fn a_rejected_long_name_does_not_hide_a_short_one() {
        let m = Matcher::new(&[entity(1, &["Will"]), entity(2, &["Will Power"])]);
        assert_eq!(
            found(&m, "Will power. Will Powers. Will Power"),
            ["Will", "Will", "Will Power"]
        );
    }

    #[test]
    fn ambiguous_and_exclusion() {
        let m = Matcher::new(&[
            EntityNames {
                id: tid(1),
                names: vec!["Sam".into()],
            },
            EntityNames {
                id: tid(2),
                names: vec!["Sam".into(), "Samantha".into()],
            },
        ]);
        let hits = m.scan("Sam and Samantha");
        assert!(hits[0].is_ambiguous());
        assert_eq!(hits[1].candidates, vec![tid(2)]);
        let hits = m.scan_excluding("Sam and Samantha", Some(tid(2)));
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].candidates, vec![tid(1)]);
    }

    #[test]
    fn possessives_match_the_name() {
        let m = Matcher::new(&[EntityNames {
            id: tid(1),
            names: vec!["Sam".into()],
        }]);
        let hits = m.scan("Sam's lamp. Sam\u{2019}s boat. Samson's.");
        let ranges: Vec<_> = hits.iter().map(|h| h.range.clone()).collect();
        assert_eq!(ranges, vec![0..3, 12..15]);
    }

    #[test]
    fn empty_matcher() {
        assert!(Matcher::new(&[]).scan("anything").is_empty());
    }
}
