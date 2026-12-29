//! Finding text in a body, forgiving about case and about straight or curly
//! quotes. Pure functions so they can be unit tested.

use std::ops::Range;

use wordy_doc::is_letter;

/// Where `query` occurs in `text`, in code points, left to right without
/// overlaps. With `whole_words`, a match may not start or end inside a word.
pub fn find_matches(text: &str, query: &str, whole_words: bool) -> Vec<Range<usize>> {
    let needle: Vec<char> = query.chars().flat_map(fold).collect();
    // One character can fold to several, so each keeps the position it came from.
    let (hay, origin): (Vec<char>, Vec<usize>) = text
        .chars()
        .enumerate()
        .flat_map(|(i, c)| fold(c).map(move |f| (f, i)))
        .unzip();
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    let guard_start = whole_words && is_letter(needle[0]);
    let guard_end = whole_words && is_letter(needle[needle.len() - 1]);
    let splits_char = |i: usize| i > 0 && i < origin.len() && origin[i - 1] == origin[i];
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        let end = i + needle.len();
        if hay[i..end] == needle[..]
            && !splits_char(i)
            && !splits_char(end)
            && !(guard_start && inside_word(&hay, i))
            && !(guard_end && inside_word(&hay, end))
        {
            out.push(origin[i]..origin[end - 1] + 1);
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Whether position `i` falls inside a word. An apostrophe joins its letters
/// into one word ("can't"), except before the `s` of "Will's".
fn inside_word(hay: &[char], i: usize) -> bool {
    let word = |i: Option<usize>| i.and_then(|i| hay.get(i)).is_some_and(|c| is_letter(*c));
    let apostrophe = |i: Option<usize>| i.and_then(|i| hay.get(i)) == Some(&'\'');
    let (before, after) = (i.checked_sub(1), Some(i));
    let (before2, after2) = (i.checked_sub(2), Some(i + 1));
    if word(before) && apostrophe(after) && word(after2) {
        return hay[i + 1] != 's' || word(Some(i + 2));
    }
    word(before) && word(after) || word(before2) && apostrophe(before) && word(after)
}

fn fold(c: char) -> std::char::ToLowercase {
    match c {
        '‘' | '’' => '\'',
        '“' | '”' => '"',
        c => c,
    }
    .to_lowercase()
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    #[test]
    fn ignores_case_and_quote_style() {
        assert_eq!(
            find_matches("Don’t. DON'T. don‘t", "don't", false),
            [0..5, 7..12, 14..19]
        );
        assert_eq!(find_matches("“Yes,” she said", "\"yes,\"", false), [0..6]);
        assert_eq!(find_matches("\"Yes\"", "“yes”", false), [0..5]);
        assert_eq!(find_matches("Will was willing", "will", false), [0..4, 9..13]);
        assert!(find_matches("anything", "", false).is_empty());
    }

    #[test]
    fn positions_hold_after_letters_that_lengthen_in_lowercase() {
        assert_eq!(find_matches("İİ Anna met Anna", "anna", false), [3..7, 12..16]);
        assert_eq!(find_matches("in İstanbul", "İstanbul", false), [3..11]);
        assert!(find_matches("İ", "i", false).is_empty(), "never half of a letter");
    }

    fn words(text: &str, query: &str) -> Vec<Range<usize>> {
        find_matches(text, query, true)
    }

    #[test]
    fn whole_words_leave_longer_words_alone() {
        assert_eq!(words("Ann and Anna, ANN.", "ann"), [0..3, 14..17]);
        assert_eq!(words("Jo-Ann_e", "ann"), [3..6]);
        assert!(words("Élan", "lan").is_empty());
        assert_eq!(words("Zoe\u{308} and Zoe", "zoe"), [9..12]);
        assert_eq!(words("Zoe\u{308}s, Zoe\u{308}", "zoe\u{308}"), [7..11]);
        assert_eq!(words("the old man, old maniac", "old man"), [4..11]);
    }

    #[test]
    fn whole_words_and_apostrophes() {
        assert_eq!(words("Will’s hat, Will'd say", "will"), [0..4]);
        assert!(words("I can’t", "can").is_empty());
        assert!(words("I can’t", "t").is_empty());
        assert!(words("O’Shea", "O").is_empty());
        assert_eq!(words("‘Will’ said", "will"), [1..5]);
        assert_eq!(words("I can’t", "can't"), [2..7]);
    }

    #[test]
    fn whole_words_only_guard_edges_that_are_letters() {
        assert_eq!(words("wait...what", "..."), [4..7]);
        assert_eq!(words("one  two", "  "), [3..5]);
        assert_eq!(words("“Yes”", "“"), [0..1, 4..5]);
        assert_eq!(words("can't", "'"), [3..4]);
    }
}
