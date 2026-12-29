//! Smart typography applied as you type: curly quotes, em dashes, ellipses.
//! Pure functions over the text before the caret so they can be unit tested.

/// Given the text before the caret in the same paragraph and the character
/// just typed, return how many characters to delete backwards and what to
/// insert instead of the typed character.
pub fn smart_replace(before: &str, ch: char) -> Option<(usize, &'static str)> {
    let last = before.chars().last();
    let opens = |unclosed: fn(&str) -> bool| match last {
        None => true,
        // Speech can break off at a dash or start after one.
        Some('—' | '–') => !unclosed(before),
        Some(c) => c.is_whitespace() || matches!(c, '(' | '[' | '{' | '‘' | '“' | '/'),
    };
    match ch {
        '"' => Some((0, if opens(unclosed_double) { "“" } else { "”" })),
        '\'' => Some((0, if opens(unclosed_single) { "‘" } else { "’" })),
        '-' if last == Some('-') => Some((1, "—")),
        '.' if before.ends_with("..") => Some((2, "…")),
        _ => None,
    }
}

fn unclosed_double(text: &str) -> bool {
    text.chars().fold(false, |open, c| match c {
        '“' => true,
        '”' => false,
        '"' => !open,
        _ => open,
    })
}

fn unclosed_single(text: &str) -> bool {
    let mut open = false;
    let mut prev = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '‘' => open = true,
            '’' => {
                let apostrophe =
                    chars.peek().is_some_and(|n| n.is_alphanumeric()) || prev.is_none_or(char::is_whitespace);
                open &= apostrophe;
            }
            _ => {}
        }
        prev = Some(c);
    }
    open
}

/// When `ch` completes a word that is always written with a leading
/// apostrophe ('tis, '90s) and it was given an opening quote, how many
/// characters back from the caret that quote is.
pub fn wrong_opening_quote(before: &str, ch: char) -> Option<usize> {
    // A second quote straight after the word means the word was being quoted.
    if ch.is_alphanumeric() || matches!(ch, '\'' | '’') {
        return None;
    }
    let (_, word) = before.rsplit_once('‘')?;
    let decade = matches!(word.as_bytes(), [a, b, b's'] if a.is_ascii_digit() && b.is_ascii_digit());
    let elided = matches!(word.to_lowercase().as_str(), "tis" | "twas" | "em" | "cause");
    (decade || elided).then(|| word.chars().count() + 1)
}

/// `text` as it would read if typed after `before`.
pub fn smarten(before: &str, text: &str) -> String {
    let mut all: Vec<char> = before.chars().collect();
    let start = all.len();
    for ch in text.chars() {
        let so_far: String = all.iter().collect();
        if let Some(at) = wrong_opening_quote(&so_far, ch).map(|back| all.len() - back) {
            if at >= start {
                all[at] = '’';
            }
        }
        match smart_replace(&so_far, ch) {
            Some((back, with)) if all.len() - back >= start => {
                all.truncate(all.len() - back);
                all.extend(with.chars());
            }
            _ => all.push(ch),
        }
    }
    all[start..].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_open_and_close_by_context() {
        assert_eq!(smart_replace("", '"'), Some((0, "“")));
        assert_eq!(smart_replace("He said ", '"'), Some((0, "“")));
        assert_eq!(smart_replace("word", '"'), Some((0, "”")));
        assert_eq!(smart_replace("(", '"'), Some((0, "“")));
        assert_eq!(smart_replace("don", '\''), Some((0, "’")));
        assert_eq!(smart_replace(" ", '\''), Some((0, "‘")));
    }

    fn typed(text: &str) -> String {
        smarten("", text)
    }

    #[test]
    fn quotes_after_a_dash_close_open_speech() {
        assert_eq!(typed("\"I never--\" She left."), "“I never—” She left.");
        assert_eq!(typed("She left--\"Wait!\""), "She left—“Wait!”");
        assert_eq!(typed("\"No,\" he said--\"never--\""), "“No,” he said—“never—”");
        assert_eq!(typed("'I never--' She left."), "‘I never—’ She left.");
        assert_eq!(typed("She left--'Wait!'"), "She left—‘Wait!’");
        assert_eq!(typed("\"He said 'I never--'\""), "“He said ‘I never—’”");
        assert_eq!(
            typed("\"She yelled--'Stop!'--and ran--\""),
            "“She yelled—‘Stop!’—and ran—”"
        );
        assert_eq!(
            smart_replace("\"I never—", '"'),
            Some((0, "”")),
            "straight quote from a paste"
        );
    }

    #[test]
    fn apostrophes_do_not_close_single_quoted_speech() {
        assert_eq!(typed("'I don't--'"), "‘I don’t—’");
        assert_eq!(typed("'Get 'em off, I--'"), "‘Get ’em off, I—’");
        assert_eq!(typed("I don't--'Stop!'"), "I don’t—‘Stop!’");
    }

    #[test]
    fn leading_apostrophes_are_put_right_when_the_word_ends() {
        assert_eq!(typed("'Tis late. 'Twas"), "’Tis late. ‘Twas", "not until the word ends");
        assert_eq!(typed("get 'em, in the '90s."), "get ’em, in the ’90s.");
        assert_eq!(typed("the word 'cause' is"), "the word ‘cause’ is");
        assert_eq!(typed("'Embers glow"), "‘Embers glow");
        assert_eq!(typed("''Tis late,' he said"), "‘’Tis late,’ he said");
    }

    #[test]
    fn dashes_and_ellipses() {
        assert_eq!(smart_replace("a-", '-'), Some((1, "—")));
        assert_eq!(smart_replace("a", '-'), None);
        assert_eq!(smart_replace("a..", '.'), Some((2, "…")));
        assert_eq!(smart_replace("a.", '.'), None);
    }

    #[test]
    fn ordinary_characters_pass_through() {
        assert_eq!(smart_replace("abc", 'd'), None);
        assert_eq!(smart_replace("", ' '), None);
    }

    #[test]
    fn smartening_depends_on_the_text_before_but_leaves_it_alone() {
        assert_eq!(smarten("He said ", "\"no\""), "“no”");
        assert_eq!(smarten("“I never—", "\""), "”");
        assert_eq!(smarten("a-", "-b"), "-b");
        assert_eq!(smarten("‘tis", " true"), " true");
        assert_eq!(smarten("", "don't"), "don’t");
    }
}
