//! The one row of controls above a page. What does not fit moves into its menu.

use gpui_kit::prelude::*;
use gpui_kit::{canvas, point, px, size, AnyElement, App, AvailableSpace, KeyBinding, NoAction, Pixels, Window};

/// The boxes for word goal and tags.
pub const BOX_CONTEXT: &str = "BarBox";

pub fn init(cx: &mut App) {
    // A popover closes on both keys; a tag can hold spaces and may not be the last.
    cx.bind_keys([
        KeyBinding::new("space", NoAction, Some(BOX_CONTEXT)),
        KeyBinding::new("enter", NoAction, Some(BOX_CONTEXT)),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Stands in for the formatting on a page that can only be read.
    ViewOnly,
    Block,
    /// Bold, italic, underline.
    Marks,
    /// Strikethrough, small caps.
    MoreMarks,
    Highlight,
    Comment,
    Link,
    Clear,
    /// Tags and the word count never fold: a box open over either would close.
    Tags,
    Words,
    Status,
    Versions,
}

/// What an author misses least goes first.
const FOLD_ORDER: [Part; 10] = [
    Part::Clear,
    Part::MoreMarks,
    Part::Link,
    Part::Versions,
    Part::Highlight,
    Part::Status,
    Part::Comment,
    Part::Marks,
    Part::Block,
    Part::ViewOnly,
];

const HEIGHT: Pixels = px(28.);
const GAP: Pixels = px(4.);
const PAD: Pixels = px(8.);
/// Room for the menu button, held even while there is nothing to put in it.
const MENU: Pixels = px(24.);

/// The parts to move into the menu so that the rest fit in `room`.
fn folded(room: Pixels, widths: &[(Part, Pixels)]) -> Vec<Part> {
    let mut needed = widths.iter().fold(px(0.), |sum, (_, w)| sum + *w + GAP);
    let mut out = Vec::new();
    for part in FOLD_ORDER {
        if needed <= room {
            break;
        }
        if let Some((_, w)) = widths.iter().find(|(p, _)| *p == part) {
            needed -= *w + GAP;
            out.push(part);
        }
    }
    out
}

/// `left` and `right` sit at either end; `menu` builds the button at the far
/// right, given what was folded away.
pub fn bar(
    left: Vec<(Part, AnyElement)>,
    right: Vec<(Part, AnyElement)>,
    menu: impl FnOnce(&[Part]) -> Option<AnyElement> + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let natural = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
            let measure = |parts: Vec<(Part, AnyElement)>, window: &mut Window, cx: &mut App| -> Vec<_> {
                parts
                    .into_iter()
                    .map(|(part, mut el)| {
                        let size = el.layout_as_root(natural, window, cx);
                        (part, el, size)
                    })
                    .collect()
            };
            let left = measure(left, window, cx);
            let right = measure(right, window, cx);
            let widths: Vec<_> = left.iter().chain(&right).map(|(p, _, s)| (*p, s.width)).collect();
            let away = folded(bounds.size.width - PAD * 2. - MENU, &widths);

            let mut shown = Vec::new();
            let top = |height: Pixels| bounds.origin.y + (bounds.size.height - height) * 0.5;
            let mut x = bounds.origin.x + PAD;
            for (_, mut el, size) in left.into_iter().filter(|(p, ..)| !away.contains(p)) {
                el.prepaint_at(point(x, top(size.height)), window, cx);
                x += size.width + GAP;
                shown.push(el);
            }
            let mut x = bounds.origin.x + bounds.size.width - PAD;
            if let Some(mut el) = menu(&away) {
                let size = el.layout_as_root(natural, window, cx);
                el.prepaint_at(point(x - size.width, top(size.height)), window, cx);
                shown.push(el);
            }
            x -= MENU;
            for (_, mut el, size) in right.into_iter().rev().filter(|(p, ..)| !away.contains(p)) {
                x -= size.width;
                el.prepaint_at(point(x, top(size.height)), window, cx);
                x -= GAP;
                shown.push(el);
            }
            shown
        },
        |_, shown, window, cx| {
            for mut el in shown {
                el.paint(window, cx);
            }
        },
    )
    .w_full()
    .h(HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::{folded, Part, FOLD_ORDER};
    use gpui_kit::{px, Pixels};

    const SCENE: [(Part, Pixels); 11] = [
        (Part::Block, px(100.)),
        (Part::Marks, px(68.)),
        (Part::MoreMarks, px(44.)),
        (Part::Highlight, px(60.)),
        (Part::Comment, px(62.)),
        (Part::Link, px(32.)),
        (Part::Clear, px(38.)),
        (Part::Tags, px(60.)),
        (Part::Words, px(110.)),
        (Part::Status, px(42.)),
        (Part::Versions, px(76.)),
    ];

    #[test]
    fn a_wide_page_shows_everything() {
        assert_eq!(folded(px(900.), &SCENE), []);
    }

    #[test]
    fn a_narrower_page_folds_no_more_than_it_must() {
        let mut last = 0;
        for room in (100..900).rev() {
            let room = px(room as f32);
            let away = folded(room, &SCENE);
            assert_eq!(away, FOLD_ORDER[..away.len()]);
            assert!(away.len() >= last, "nothing comes back as the page narrows");
            last = away.len();
        }
        assert_eq!(folded(px(500.), &SCENE).len(), 5);
    }

    #[test]
    fn the_word_count_is_always_there() {
        assert!(!folded(px(0.), &SCENE).contains(&Part::Words));
    }

    #[test]
    fn a_sheet_only_folds_what_it_has() {
        let sheet = &SCENE[..7];
        assert_eq!(folded(px(380.), sheet), [Part::Clear, Part::MoreMarks]);
    }
}
