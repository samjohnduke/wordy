//! Keeping text fields in step with a project that can change while someone types.

use gpui_kit::base::input::{InputBaseState, InputModeKind};
use gpui_kit::*;

fn is_focused<M: InputModeKind>(input: &Entity<InputBaseState<M>>, window: &Window, cx: &App) -> bool {
    input.read(cx).focus_handle(cx).is_focused(window)
}

/// Show `now` in a field that saves as it is typed in, unless the cursor is there.
pub fn show_unless_focused<M: InputModeKind>(
    input: &Entity<InputBaseState<M>>,
    now: &str,
    window: &mut Window,
    cx: &mut App,
) {
    if input.read(cx).value().trim() != now && !is_focused(input, window, cx) {
        input.update(cx, |s, cx| s.set_value(now.to_string(), window, cx));
    }
}

/// Show `now` in a field that saves when left, unless the cursor or an unsaved
/// edit is there. A reader cannot save, so theirs is dropped.
pub fn show_unless_edited<M: InputModeKind>(
    input: &Entity<InputBaseState<M>>,
    seen: &mut String,
    now: String,
    read_only: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let edited = input.read(cx).value().trim() != seen.as_str();
    let current = !edited && *seen == now;
    if current || (edited && !read_only) || is_focused(input, window, cx) {
        return false;
    }
    input.update(cx, |s, cx| s.set_value(now.clone(), window, cx));
    *seen = now;
    true
}

/// Show `now` even with the cursor in the field, as long as nothing was typed.
pub fn show_around_caret<M: InputModeKind>(
    input: &Entity<InputBaseState<M>>,
    seen: &mut String,
    now: String,
    window: &mut Window,
    cx: &mut App,
) {
    if is_busy(input, seen, window, cx) {
        return;
    }
    input.update(cx, |s, cx| {
        let was = s.value().to_string();
        if was != now {
            let focused = s.focus_handle(cx).is_focused(window);
            let caret = s.selected_range();
            s.set_value(now.clone(), window, cx);
            if focused {
                let moved = |at| caret_after(&was, &now, at);
                s.set_selected_range(moved(caret.start)..moved(caret.end), cx);
            }
        }
    });
    *seen = now;
}

/// Someone is typing here, or an input method is part way through a character.
pub fn is_busy<M: InputModeKind>(
    input: &Entity<InputBaseState<M>>,
    seen: &str,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    is_focused(input, window, cx)
        && input.update(cx, |s, cx| {
            s.value() != seen || s.marked_text_range(window, cx).is_some()
        })
}

/// Where a caret at byte `at` of `was` belongs once the text reads `now`.
fn caret_after(was: &str, now: &str, at: usize) -> usize {
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| -> usize {
        a.zip(b).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum()
    };
    let start = same(&mut was.chars(), &mut now.chars());
    let end = same(&mut was[start..].chars().rev(), &mut now[start..].chars().rev());
    if at <= start {
        at
    } else if at >= was.len() - end {
        now.len() - (was.len() - at)
    } else {
        start
    }
}

#[cfg(test)]
mod tests {
    use super::caret_after;

    #[test]
    fn the_caret_keeps_its_place_when_the_text_around_it_changes() {
        assert_eq!(caret_after("tall, dark", "tall, pale", 4), 4);
        assert_eq!(caret_after("dark eyes", "very dark eyes", 4), 9);
        assert_eq!(caret_after("dark eyes", "dark brown eyes", 9), 15);
        assert_eq!(caret_after("one two three", "one 2 three", 6), 4);
        assert_eq!(caret_after("gone", "", 4), 0);
        assert_eq!(caret_after("", "new", 0), 0);
    }

    #[test]
    fn the_caret_never_lands_inside_a_character() {
        let (was, now) = ("café noir", "cafè noir");
        for at in (0..=was.len()).filter(|at| was.is_char_boundary(*at)) {
            assert!(now.is_char_boundary(caret_after(was, now, at)), "{at}");
        }
    }
}
