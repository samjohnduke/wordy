//! The page's scroll position, as gpui-kit's scrollbar wants it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::{point, px, size, Bounds, Pixels, Point, Size};

use crate::element::FrameLayout;

#[derive(Clone)]
pub(crate) struct PageScroll {
    pub y: Rc<Cell<Pixels>>,
    pub frame: Rc<RefCell<Option<FrameLayout>>>,
}

impl ScrollbarHandle for PageScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.frame
            .borrow()
            .as_ref()
            .map(|f| Bounds::new(f.bounds_origin, size(f.view_width, f.view_height)))
            .unwrap_or_default()
    }

    /// Scrollbars count downwards as negative.
    fn offset(&self) -> Point<Pixels> {
        point(px(0.), -self.y.get())
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let max = self.frame.borrow().as_ref().map_or(px(0.), |f| f.max_scroll);
        self.y.set((-offset.y).max(px(0.)).min(max));
    }

    fn content_size(&self) -> Size<Pixels> {
        self.frame
            .borrow()
            .as_ref()
            .map(|f| size(f.view_width, f.view_height + f.max_scroll))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(max_scroll: f32) -> PageScroll {
        PageScroll {
            y: Rc::new(Cell::new(px(0.))),
            frame: Rc::new(RefCell::new(Some(FrameLayout {
                bounds_origin: point(px(200.), px(40.)),
                origin: point(px(248.), px(80.)),
                wrap_width: px(504.),
                view_width: px(600.),
                view_height: px(500.),
                paras: Vec::new(),
                text: Default::default(),
                max_scroll: px(max_scroll),
                cards: Vec::new(),
            }))),
        }
    }

    #[test]
    fn dragging_moves_the_page_and_stops_at_both_ends() {
        let page = page(900.);
        page.set_offset(point(px(0.), px(-300.)));
        assert_eq!(page.y.get(), px(300.));
        assert_eq!(page.offset().y, px(-300.));
        page.set_offset(point(px(0.), px(-5000.)));
        assert_eq!(page.y.get(), px(900.));
        page.set_offset(point(px(0.), px(20.)));
        assert_eq!(page.y.get(), px(0.));
    }

    #[test]
    fn a_page_that_fits_needs_no_scrollbar() {
        assert_eq!(page(0.).content_size(), page(0.).viewport_bounds().size);
        assert_eq!(page(900.).content_size().height, px(1400.));
    }
}
