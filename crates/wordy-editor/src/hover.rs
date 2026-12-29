//! When the card about a name opens and closes. No clock and no window: the
//! editor feeds it events and the time, so every rule here can be tested.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui_kit::{px, Pixels, Point};

/// How long the pointer rests on a name before its card opens.
pub(crate) const REST: Duration = Duration::from_millis(400);
/// How long the card outlives the pointer, so it can cross from name to card.
pub(crate) const GRACE: Duration = Duration::from_millis(300);
/// A hand is never quite still: this much travel still counts as resting.
const JITTER: Pixels = px(4.);

/// A name in the text, and the wrapped row of its paragraph being pointed at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Name {
    pub range: Range<usize>,
    pub row: usize,
}

/// What the pointer is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Over {
    Name(Name),
    Card,
    Elsewhere,
}

struct Resting {
    name: Name,
    at: Point<Pixels>,
    since: Instant,
}

struct Open {
    name: Name,
    /// The pointer has been on the name or the card. A card opened from the
    /// keyboard ignores the pointer until then.
    entered: bool,
    left: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct NameHover {
    pointer: Option<Point<Pixels>>,
    resting: Option<Resting>,
    open: Option<Open>,
    /// The name whose card was closed under the pointer; it stays closed
    /// until the pointer has been somewhere else.
    declined: Option<Range<usize>>,
}

impl NameHover {
    pub fn open(&self) -> Option<&Name> {
        self.open.as_ref().map(|o| &o.name)
    }

    /// The pointer moved to `at`. `blocked` while a card must not open: a
    /// button is held, an accent is being composed, another popup is up.
    pub fn pointer(&mut self, at: Point<Pixels>, over: Over, blocked: bool, now: Instant) {
        // Text scrolled or typed under a still pointer is not pointing at it.
        if self.pointer.replace(at) == Some(at) {
            return;
        }
        let name = match over {
            Over::Name(name) => Some(name),
            Over::Card => {
                self.resting = None;
                if let Some(open) = &mut self.open {
                    open.entered = true;
                    open.left = None;
                }
                return;
            }
            Over::Elsewhere => None,
        };
        if self.declined.is_some() && self.declined.as_ref() != name.as_ref().map(|n| &n.range) {
            self.declined = None;
        }
        if let Some(open) = &mut self.open {
            if name.as_ref().is_some_and(|n| n.range == open.name.range) {
                open.entered = true;
                open.left = None;
                self.resting = None;
                return;
            }
            if open.entered {
                open.left.get_or_insert(now);
            }
        }
        let Some(name) = name.filter(|n| !blocked && self.declined.as_ref() != Some(&n.range)) else {
            self.resting = None;
            return;
        };
        let still = self.resting.as_ref().is_some_and(|r| {
            r.name.range == name.range && (r.at.x - at.x).abs() <= JITTER && (r.at.y - at.y).abs() <= JITTER
        });
        if !still {
            self.resting = Some(Resting { name, at, since: now });
        }
    }

    /// The pointer left the window.
    pub fn pointer_left(&mut self, now: Instant) {
        self.pointer = None;
        self.resting = None;
        self.declined = None;
        if let Some(open) = self.open.as_mut().filter(|o| o.entered) {
            open.left.get_or_insert(now);
        }
    }

    /// The text changed or scrolled, so whatever is under the pointer now got
    /// there by itself.
    pub fn text_moved(&mut self) {
        self.open = None;
        self.resting = None;
        self.declined = None;
    }

    /// Esc, a click, a key: close, and stay closed while the pointer is still
    /// on the same name.
    pub fn dismiss(&mut self) {
        let open = self.open.take().map(|o| o.name.range);
        let resting = self.resting.take().map(|r| r.name.range);
        self.declined = open.or(resting).or(self.declined.take());
    }

    /// Open the card without the pointer.
    pub fn open_at(&mut self, name: Name) {
        self.resting = None;
        self.open = Some(Open {
            name,
            entered: false,
            left: None,
        });
    }

    /// The card is showing something else and may no longer be under the
    /// pointer; that is not the pointer leaving it.
    pub fn card_replaced(&mut self) {
        if let Some(open) = &mut self.open {
            open.entered = false;
            open.left = None;
        }
    }

    /// When [`Self::tick`] next has something to do.
    pub fn deadline(&self) -> Option<Instant> {
        let opens = self.resting.as_ref().map(|r| r.since + REST);
        let closes = self.open.as_ref().and_then(|o| o.left).map(|left| left + GRACE);
        opens.into_iter().chain(closes).min()
    }

    pub fn tick(&mut self, now: Instant) {
        if self
            .open
            .as_ref()
            .and_then(|o| o.left)
            .is_some_and(|l| now >= l + GRACE)
        {
            self.open = None;
        }
        if self.resting.as_ref().is_some_and(|r| now >= r.since + REST) {
            self.open = self.resting.take().map(|r| Open {
                name: r.name,
                entered: true,
                left: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::point;

    const MARA: Range<usize> = 10..14;
    const TOBIAS: Range<usize> = 30..36;

    /// A pointer and a clock around the state under test.
    struct Desk {
        hover: NameHover,
        now: Instant,
    }

    impl Desk {
        fn new() -> Self {
            Self {
                hover: NameHover::default(),
                now: Instant::now(),
            }
        }

        fn wait(&mut self, ms: u64) -> &mut Self {
            self.now += Duration::from_millis(ms);
            self.hover.tick(self.now);
            self
        }

        fn point(&mut self, x: f32, over: Over) -> &mut Self {
            self.hover.pointer(point(px(x), px(0.)), over, false, self.now);
            self
        }

        fn shown(&self) -> Option<Range<usize>> {
            self.hover.open().map(|n| n.range.clone())
        }

        fn on_mara() -> Self {
            let mut d = Self::new();
            d.point(10., over(MARA)).wait(400);
            assert_eq!(d.shown(), Some(MARA));
            d
        }
    }

    fn name(range: Range<usize>) -> Name {
        Name { range, row: 0 }
    }

    fn over(range: Range<usize>) -> Over {
        Over::Name(name(range))
    }

    #[test]
    fn a_card_opens_once_the_pointer_has_rested() {
        let mut d = Desk::new();
        d.point(10., over(MARA)).wait(399);
        assert_eq!(d.shown(), None);
        d.wait(1);
        assert_eq!(d.shown(), Some(MARA));
        assert_eq!(d.hover.deadline(), None);
    }

    #[test]
    fn sweeping_along_a_name_is_not_resting_but_a_tremor_is() {
        let mut d = Desk::new();
        d.point(10., over(MARA)).wait(300).point(20., over(MARA)).wait(300);
        assert_eq!(d.shown(), None);
        d.point(22., over(MARA)).wait(100);
        assert_eq!(d.shown(), Some(MARA));
    }

    #[test]
    fn passing_over_a_name_opens_nothing() {
        let mut d = Desk::new();
        d.point(10., over(MARA))
            .wait(200)
            .point(50., Over::Elsewhere)
            .wait(1000);
        assert_eq!(d.shown(), None);
    }

    #[test]
    fn nothing_opens_while_blocked() {
        let mut d = Desk::new();
        d.hover.pointer(point(px(10.), px(0.)), over(MARA), true, d.now);
        d.wait(1000);
        assert_eq!(d.shown(), None);
    }

    #[test]
    fn text_arriving_under_a_still_pointer_opens_nothing() {
        let mut d = Desk::new();
        d.point(10., Over::Elsewhere);
        d.hover.text_moved();
        d.point(10., over(MARA)).wait(1000);
        assert_eq!(d.shown(), None);
        d.point(11., over(MARA)).wait(400);
        assert_eq!(d.shown(), Some(MARA));
    }

    #[test]
    fn typing_starts_the_rest_again() {
        let mut d = Desk::new();
        d.point(10., over(MARA)).wait(300);
        d.hover.text_moved();
        d.wait(1000);
        assert_eq!(d.shown(), None);
    }

    #[test]
    fn the_pointer_can_cross_to_the_card() {
        let mut d = Desk::on_mara();
        d.point(10.5, Over::Elsewhere)
            .wait(200)
            .point(11., Over::Card)
            .wait(5000);
        assert_eq!(d.shown(), Some(MARA));
        d.point(90., Over::Elsewhere).wait(299);
        assert_eq!(d.shown(), Some(MARA));
        d.wait(1);
        assert_eq!(d.shown(), None);
    }

    #[test]
    fn wandering_after_leaving_does_not_extend_the_grace() {
        let mut d = Desk::on_mara();
        d.point(50., Over::Elsewhere)
            .wait(200)
            .point(60., Over::Elsewhere)
            .wait(100);
        assert_eq!(d.shown(), None);
    }

    #[test]
    fn another_name_takes_over_after_its_own_rest() {
        let mut d = Desk::on_mara();
        d.point(60., over(TOBIAS)).wait(300);
        assert_eq!(d.shown(), None);
        d.wait(100);
        assert_eq!(d.shown(), Some(TOBIAS));
    }

    #[test]
    fn a_dismissed_card_waits_for_the_pointer_to_leave_the_name() {
        let mut d = Desk::on_mara();
        d.hover.dismiss();
        assert_eq!(d.shown(), None);
        d.point(12., over(MARA)).wait(1000);
        assert_eq!(d.shown(), None);
        d.point(50., Over::Elsewhere).point(12., over(MARA)).wait(400);
        assert_eq!(d.shown(), Some(MARA));
    }

    #[test]
    fn clicking_a_name_before_the_card_opens_keeps_it_away() {
        let mut d = Desk::new();
        d.point(10., over(MARA)).wait(100);
        d.hover.dismiss();
        d.hover.dismiss();
        d.point(11., over(MARA)).wait(1000);
        assert_eq!(d.shown(), None);
    }

    #[test]
    fn a_card_opened_from_the_keyboard_ignores_the_pointer_until_it_visits() {
        let mut d = Desk::new();
        d.point(90., Over::Elsewhere);
        d.hover.open_at(name(MARA));
        d.point(80., Over::Elsewhere).wait(5000);
        assert_eq!(d.shown(), Some(MARA));
        d.point(20., Over::Card).point(80., Over::Elsewhere).wait(300);
        assert_eq!(d.shown(), None);
    }

    #[test]
    fn a_card_that_shrinks_away_from_the_pointer_stays() {
        let mut d = Desk::on_mara();
        d.point(20., Over::Card);
        d.hover.card_replaced();
        d.point(21., Over::Elsewhere).wait(1000);
        assert_eq!(d.shown(), Some(MARA));
    }

    #[test]
    fn leaving_the_window_closes_the_card() {
        let mut d = Desk::on_mara();
        d.hover.pointer_left(d.now);
        d.wait(300);
        assert_eq!(d.shown(), None);
    }
}
