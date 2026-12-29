//! Finding text in a body, forgiving about case and about straight or curly
//! quotes. Pure functions so they can be unit tested.

use std::ops::Range;

/// Where `query` occurs in `text`, in code points, left to right without
/// overlaps.
pub fn find_matches(text: &str, query: &str) -> Vec<Range<usize>> {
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
    let splits_char = |i: usize| i > 0 && i < origin.len() && origin[i - 1] == origin[i];
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        let end = i + needle.len();
        if hay[i..end] == needle[..] && !splits_char(i) && !splits_char(end) {
            out.push(origin[i]..origin[end - 1] + 1);
            i = end;
        } else {
            i += 1;
        }
    }
    out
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
mod tests {
    use super::*;

    #[test]
    fn ignores_case_and_quote_style() {
        assert_eq!(find_matches("Don’t. DON'T. don‘t", "don't"), [0..5, 7..12, 14..19]);
        assert_eq!(find_matches("“Yes,” she said", "\"yes,\""), [0..6]);
        assert_eq!(find_matches("\"Yes\"", "“yes”"), [0..5]);
        assert_eq!(find_matches("Will was willing", "will"), [0..4, 9..13]);
        assert!(find_matches("anything", "").is_empty());
    }

    #[test]
    fn positions_hold_after_letters_that_lengthen_in_lowercase() {
        assert_eq!(find_matches("İİ Anna met Anna", "anna"), [3..7, 12..16]);
        assert_eq!(find_matches("in İstanbul", "İstanbul"), [3..11]);
        assert!(find_matches("İ", "i").is_empty(), "never half of a letter");
    }
}
