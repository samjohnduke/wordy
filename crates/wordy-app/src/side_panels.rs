//! Which side panels fit beside the page. In a window too narrow for both, one
//! shows at a time and the writer's choices wait for more room.

/// The narrowest page still worth reading. The sidebar at its first width
/// leaves this much in the smallest window.
const MIN_PAGE: f32 = 400.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The sidebar.
    Left,
    /// The reference pane.
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Open {
    pub left: bool,
    pub right: bool,
}

impl Open {
    pub fn has(self, side: Side) -> bool {
        match side {
            Side::Left => self.left,
            Side::Right => self.right,
        }
    }

    fn set(&mut self, side: Side, open: bool) {
        match side {
            Side::Left => self.left = open,
            Side::Right => self.right = open,
        }
    }

    fn only(side: Side) -> Self {
        let mut open = Self::default();
        open.set(side, true);
        open
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Widths {
    /// The page and both panels together.
    pub room: f32,
    pub left: f32,
    pub right: f32,
}

/// Who has the one place there is in a narrow window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Place {
    /// The sidebar if it is wanted, else the reference pane, if it fits.
    #[default]
    Usual,
    /// The writer opened this one here, so it stays even over a narrow page.
    Opened { side: Side, over_other: bool },
    /// The writer closed the one that was here.
    Closed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SidePanels {
    wanted: Open,
    shown: Open,
    place: Place,
}

impl SidePanels {
    pub fn new(wanted: Open) -> Self {
        Self {
            wanted,
            ..Self::default()
        }
    }

    /// The writer's choices, which narrow windows don't change.
    pub fn wanted(&self) -> Open {
        self.wanted
    }

    pub fn shown(&self) -> Open {
        self.shown
    }

    /// Have `side` open where there is room, without taking the other's place.
    pub fn want(&mut self, side: Side, open: bool) {
        self.wanted.set(side, open);
    }

    /// Like `want`, for something the writer just asked to see: a place they
    /// emptied earlier is free again.
    pub fn offer(&mut self, side: Side) {
        if self.place == Place::Closed {
            self.place = Place::Usual;
        }
        self.want(side, true);
    }

    /// The writer dragged this panel's edge, so if both no longer fit it is
    /// the other one that gives way.
    pub fn resized(&mut self, side: Side) {
        let opened = matches!(self.place, Place::Opened { side: opened, .. } if opened == side);
        if self.shown.has(side) && !opened {
            let over_other = self.shown.left && self.shown.right;
            self.place = Place::Opened { side, over_other };
        }
    }

    pub fn open(&mut self, side: Side) {
        let over_other = !self.shown.has(side) && self.shown != Open::default();
        if !self.shown.has(side) {
            self.place = Place::Opened { side, over_other };
        }
        self.want(side, true);
    }

    pub fn close(&mut self, side: Side) {
        self.place = match self.place {
            Place::Opened {
                side: opened,
                over_other: true,
            } if opened == side => Place::Usual,
            _ => Place::Closed,
        };
        self.want(side, false);
    }

    /// Settle what shows at these widths.
    pub fn fit(&mut self, widths: Widths) -> Open {
        let page_beside = |panels: f32| widths.room - panels >= MIN_PAGE;
        self.shown = if page_beside(widths.left + widths.right) {
            self.place = Place::Usual;
            self.wanted
        } else {
            match self.place {
                Place::Opened { side, .. } if self.wanted.has(side) => Open::only(side),
                Place::Closed => Open::default(),
                _ if self.wanted.left && page_beside(widths.left) => Open::only(Side::Left),
                _ if !self.wanted.left && self.wanted.right && page_beside(widths.right) => Open::only(Side::Right),
                _ => Open::default(),
            }
        };
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: Open = Open {
        left: true,
        right: true,
    };
    const NONE: Open = Open {
        left: false,
        right: false,
    };
    const LEFT: Open = Open {
        left: true,
        right: false,
    };
    const RIGHT: Open = Open {
        left: false,
        right: true,
    };

    fn at(window: f32) -> Widths {
        Widths {
            room: window - 56.,
            left: 260.,
            right: 320.,
        }
    }

    #[test]
    fn a_narrow_window_hides_the_reference_pane_until_there_is_room() {
        let mut panels = SidePanels::new(BOTH);
        assert_eq!(panels.fit(at(1280.)), BOTH);
        assert_eq!(panels.fit(at(1036.)), BOTH);
        assert_eq!(panels.fit(at(1035.)), LEFT);
        assert_eq!(panels.fit(at(720.)), LEFT, "the smallest window keeps the sidebar");
        assert_eq!(panels.wanted(), BOTH);
        assert_eq!(panels.fit(at(1280.)), BOTH);
    }

    #[test]
    fn a_panel_alone_shows_only_where_it_fits() {
        let mut panels = SidePanels::new(RIGHT);
        assert_eq!(panels.fit(at(800.)), RIGHT);
        assert_eq!(panels.fit(at(720.)), NONE);
        let wide_sidebar = Widths { left: 300., ..at(720.) };
        assert_eq!(SidePanels::new(BOTH).fit(wide_sidebar), NONE);
    }

    #[test]
    fn a_panel_opened_in_a_narrow_window_shows_and_gives_its_place_back() {
        let mut panels = SidePanels::new(LEFT);
        panels.fit(at(720.));
        panels.open(Side::Right);
        assert_eq!(panels.fit(at(720.)), RIGHT, "even though the page gets narrow");
        assert_eq!(panels.fit(at(760.)), RIGHT, "and resizing does not take it away");
        panels.close(Side::Right);
        assert_eq!(panels.fit(at(760.)), LEFT);
        assert_eq!(panels.wanted(), LEFT);
    }

    #[test]
    fn closing_a_panel_in_a_narrow_window_does_not_bring_in_the_other() {
        let mut panels = SidePanels::new(BOTH);
        panels.fit(at(900.));
        panels.close(Side::Left);
        assert_eq!(panels.fit(at(900.)), NONE);
        panels.open(Side::Left);
        assert_eq!(panels.fit(at(900.)), LEFT);
        panels.close(Side::Left);
        assert_eq!(panels.fit(at(900.)), NONE);
        assert_eq!(panels.fit(at(1280.)), RIGHT);
    }

    #[test]
    fn a_panel_the_app_wants_waits_its_turn() {
        let mut panels = SidePanels::new(LEFT);
        panels.fit(at(900.));
        panels.want(Side::Right, true);
        assert_eq!(panels.fit(at(900.)), LEFT);
        assert_eq!(panels.fit(at(1280.)), BOTH);
    }

    #[test]
    fn a_panel_put_away_for_settings_comes_back_where_it_was() {
        let mut panels = SidePanels::new(LEFT);
        panels.fit(at(900.));
        panels.open(Side::Right);
        panels.fit(at(900.));
        panels.want(Side::Right, false);
        assert_eq!(panels.fit(at(900.)), LEFT);
        panels.want(Side::Right, true);
        assert_eq!(panels.fit(at(900.)), RIGHT);
    }

    #[test]
    fn something_the_writer_opens_shows_after_a_panel_was_closed() {
        let mut panels = SidePanels::new(BOTH);
        panels.fit(at(900.));
        panels.close(Side::Left);
        assert_eq!(panels.fit(at(900.)), NONE);
        panels.offer(Side::Right);
        assert_eq!(panels.fit(at(900.)), RIGHT);

        panels.open(Side::Left);
        assert_eq!(panels.fit(at(900.)), LEFT);
        panels.offer(Side::Right);
        assert_eq!(panels.fit(at(900.)), LEFT, "without taking the other's place");
    }

    #[test]
    fn dragging_a_panel_wider_puts_the_other_one_away() {
        for (side, dragged, alone) in [
            (
                Side::Right,
                Widths {
                    right: 400.,
                    ..at(1036.)
                },
                RIGHT,
            ),
            (
                Side::Left,
                Widths {
                    left: 330.,
                    ..at(1036.)
                },
                LEFT,
            ),
        ] {
            let mut panels = SidePanels::new(BOTH);
            assert_eq!(panels.fit(at(1036.)), BOTH);
            panels.resized(side);
            assert_eq!(panels.fit(dragged), alone);
            assert_eq!(panels.wanted(), BOTH);
            assert_eq!(panels.fit(at(1280.)), BOTH);
        }
    }

    #[test]
    fn a_panel_dragged_over_a_narrow_page_stays() {
        let mut panels = SidePanels::new(LEFT);
        panels.fit(at(720.));
        panels.resized(Side::Left);
        assert_eq!(panels.fit(Widths { left: 360., ..at(720.) }), LEFT);
    }

    #[test]
    fn asking_for_a_panel_already_there_changes_nothing() {
        let mut panels = SidePanels::new(BOTH);
        panels.fit(at(900.));
        let before = panels;
        panels.open(Side::Left);
        assert_eq!(panels, before);
    }
}
