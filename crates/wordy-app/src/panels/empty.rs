//! What the centre shows when no tab is open: a button that starts an empty
//! book, else a short line and a search box that jumps to any scene, note or
//! World page. It is not a panel, so it carries no tab bar; the dock renderer
//! draws it in the empty centre, or in place of Home or Settings after a move
//! to a space with no page open.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::base::dock::{
    DockArea, DockAreaRenderer, DockContext, NodeId, PanelId, PanelState, PanelView, TabGroupRenderer,
};
use gpui_kit::base::ResizeHandleContext;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::DockSkin;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::{NodeKind, Project, Space, TreeID};

use crate::app::SharedProject;
use crate::describe;
use crate::side_panels::Side;
use crate::workspace::match_rank;

/// How many matches the empty centre lists.
const EMPTY_LIMIT: usize = 8;

#[derive(Clone)]
pub enum EmptyCenterEvent {
    /// A match was chosen; the workspace opens it like a palette hit.
    Open { id: TreeID, space: Space, has_body: bool },
    /// Make the first chapter and open it.
    StartWriting,
    /// The tab this covers was clicked.
    Uncover,
    /// A side panel's button in the tab bar was clicked.
    TogglePanel(Side),
}

/// Where the empty centre is drawn, if anywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    No,
    /// No tab is open.
    Alone,
    /// In place of this tab's page.
    Over(PanelId),
}

/// What the empty centre offers.
#[derive(Debug, PartialEq, Eq)]
enum Offer {
    StartWriting,
    PickAPage,
    /// Someone else's book, with nothing in it yet.
    NothingYet,
}

fn offer(project: &Project, read_only: bool) -> Offer {
    let unwritten = project.manuscript_scenes().is_empty();
    match (unwritten, read_only) {
        (true, false) => Offer::StartWriting,
        (true, true) if project.all_nodes().is_empty() => Offer::NothingYet,
        _ => Offer::PickAPage,
    }
}

/// Give a manuscript with no scenes a page to write on: a new chapter, or a
/// scene in the first chapter it has. Returns what was added. The caller commits.
/// `None` when there is a scene already.
pub fn first_page(project: &Project) -> Result<Option<TreeID>> {
    let root = project.root(Space::Manuscript);
    let (mut act, mut chapter, mut written) = (None, None, false);
    project.walk(root, &mut |id, node| match node.kind() {
        NodeKind::Act => act = act.or(Some(id)),
        NodeKind::Chapter => chapter = chapter.or(Some(id)),
        NodeKind::Scene => written = true,
        _ => {}
    });
    if written {
        return Ok(None);
    }
    if let Some(chapter) = chapter {
        return project.add_scene(chapter).map(Some);
    }
    project.create_chapter(act.unwrap_or(root)).map(Some)
}

struct Hit {
    id: TreeID,
    title: String,
    space: Space,
    has_body: bool,
}

pub struct EmptyCenter {
    project: SharedProject,
    input: Entity<InputState>,
    selected: usize,
    /// Set by the workspace.
    shown: Shown,
    /// Holds the keyboard while there is no search box to type in.
    focus: FocusHandle,
    _sub: Subscription,
}

impl EmptyCenter {
    pub fn new(project: SharedProject, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Jump to a chapter, character or note…"));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => {
                this.selected = 0;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.confirm(window, cx),
            _ => {}
        });
        Self {
            project,
            input,
            selected: 0,
            shown: Shown::No,
            focus: cx.focus_handle(),
            _sub: sub,
        }
    }

    pub fn covers(&self, panel: PanelId) -> bool {
        self.shown == Shown::Over(panel)
    }

    pub fn set_shown(&mut self, shown: Shown, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            cx.notify();
        }
    }

    fn offer(&self) -> Offer {
        offer(&self.project.project, self.project.read_only())
    }

    /// Put the caret in the search box, if there is one, with the last query
    /// cleared.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offer() != Offer::PickAPage {
            window.focus(&self.focus, cx);
            return;
        }
        self.selected = 0;
        self.input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
    }

    /// The cursor is in the search box, with nothing typed.
    pub fn is_untouched(&self, window: &Window, cx: &App) -> bool {
        let input = self.input.read(cx);
        input.focus_handle(cx).is_focused(window) && input.value().is_empty()
    }

    fn hits(&self, cx: &App) -> Vec<Hit> {
        let query = self.input.read(cx).value().trim().to_lowercase();
        let terms: Vec<&str> = query.split_whitespace().collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let p = &self.project.project;
        let mut ranked: Vec<(u8, usize, Hit)> = Vec::new();
        for (order, id) in p.items().into_iter().enumerate() {
            let Ok(n) = p.node(id) else { continue };
            let title = p.display_title(id);
            let Some(rank) = match_rank(&title, &query, &terms) else {
                continue;
            };
            ranked.push((
                rank,
                order,
                Hit {
                    id,
                    title,
                    space: n.space(),
                    has_body: p.text_node(id).is_some(),
                },
            ));
        }
        ranked.sort_by_key(|(rank, order, _)| (std::cmp::Reverse(*rank), *order));
        let mut out: Vec<Hit> = ranked.into_iter().map(|(_, _, h)| h).collect();
        out.truncate(EMPTY_LIMIT);
        out
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.hits(cx).len();
        if n > 0 {
            self.selected = (self.selected as isize + delta).rem_euclid(n as isize) as usize;
            cx.notify();
        }
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut hits = self.hits(cx);
        if hits.is_empty() {
            return;
        }
        let sel = self.selected.min(hits.len() - 1);
        let hit = hits.swap_remove(sel);
        self.input.update(cx, |s, cx| s.set_value("", window, cx));
        self.selected = 0;
        cx.emit(EmptyCenterEvent::Open {
            id: hit.id,
            space: hit.space,
            has_body: hit.has_body,
        });
        cx.notify();
    }
}

impl EventEmitter<EmptyCenterEvent> for EmptyCenter {}

impl Render for EmptyCenter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hits = self.hits(cx);
        let searching = !self.input.read(cx).value().trim().is_empty();
        let selected = self.selected.min(hits.len().saturating_sub(1));
        let (accent, secondary, muted, border, popover) = {
            let t = cx.theme();
            (t.accent, t.secondary, t.muted_foreground, t.border, t.popover)
        };
        let rows: Vec<AnyElement> = hits
            .into_iter()
            .enumerate()
            .map(|(ix, hit)| {
                let detail = describe::place_and_type(&self.project.project, hit.id);
                h_flex()
                    .id(ElementId::Name(format!("empty-hit-{ix}").into()))
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_sm()
                    .cursor_pointer()
                    .when(ix == selected, |d| d.bg(accent))
                    .when(ix != selected, |d| d.hover(|s| s.bg(secondary)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(hit.title),
                    )
                    .child(div().text_xs().text_color(muted).flex_shrink_0().child(detail))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected = ix;
                        this.confirm(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        let none = searching && rows.is_empty();
        let offer = self.offer();
        let line = match offer {
            Offer::StartWriting => "Your book starts here.",
            Offer::PickAPage => "Pick a page from the sidebar, or search.",
            Offer::NothingYet => "There is nothing in this book yet.",
        };

        v_flex()
            .id("empty-center")
            .track_focus(&self.focus)
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .px_6()
            .bg(cx.theme().background)
            // The input swallows plain up/down, so steer the list from the
            // raw key event before bindings are consulted.
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                let k = &ev.keystroke;
                let delta = match (k.key.as_str(), k.modifiers.control) {
                    ("up", _) | ("p", true) => -1,
                    ("down", _) | ("n", true) => 1,
                    _ => return,
                };
                this.step(delta, cx);
                cx.stop_propagation();
            }))
            .child(div().text_sm().text_color(muted).child(line))
            .when(offer == Offer::StartWriting, |d| {
                d.child(
                    Button::new("start-writing")
                        .primary()
                        .label("Start writing")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(EmptyCenterEvent::StartWriting))),
                )
            })
            .when(offer == Offer::PickAPage, |d| {
                d.child(
                    v_flex()
                        .w(px(440.))
                        .max_w_full()
                        .gap_1()
                        .child(Input::new(&self.input).small())
                        .when(searching, |d| {
                            d.child(
                                v_flex()
                                    .w_full()
                                    .p_1()
                                    .gap_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(border)
                                    .bg(popover)
                                    .children(rows)
                                    .when(none, |d| {
                                        d.child(div().px_2().py_1().text_sm().text_color(muted).child("No matches."))
                                    }),
                            )
                        }),
                )
            })
    }
}

/// The app's dock appearance: gpui-component's skin, plus the empty-centre
/// view in the centre while no tab is open and Wordy's own tab bars
/// (see `panels::tabs`). Every other hook is the skin's.
pub struct WordyDockRenderer {
    skin: Rc<DockSkin>,
    empty: Entity<EmptyCenter>,
    area: WeakEntity<DockArea>,
    tabs_hidden: Rc<Cell<bool>>,
}

impl WordyDockRenderer {
    pub fn new(
        skin: Rc<DockSkin>,
        empty: Entity<EmptyCenter>,
        area: WeakEntity<DockArea>,
        tabs_hidden: Rc<Cell<bool>>,
    ) -> Self {
        Self {
            skin,
            empty,
            area,
            tabs_hidden,
        }
    }
}

impl DockAreaRenderer for WordyDockRenderer {
    fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.skin.frame(window, cx)
    }

    fn split_frame(&self, node: NodeId, axis: Axis, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        // The centre with no tabs is a bare split, and the split's background
        // hides anything drawn behind it in `center_frame`.
        let frame = self.skin.split_frame(node, axis, window, cx);
        if self.empty.read(cx).shown != Shown::Alone {
            return frame;
        }
        frame
            .relative()
            .child(div().absolute().inset_0().size_full().child(self.empty.clone()))
    }

    fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.skin.center_frame(window, cx)
    }

    fn render_split_handle(
        &self,
        handle: &ResizeHandleContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.skin.render_split_handle(handle, window, cx)
    }

    fn render_dock(&self, dock: &DockContext, content: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
        self.skin.render_dock(dock, content, window, cx)
    }

    fn build_placeholder(&self, state: &PanelState, window: &mut Window, cx: &mut App) -> Option<Arc<dyn PanelView>> {
        self.skin.build_placeholder(state, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(super::tabs::WordyTabs::new(
            self.skin.tab_group_renderer(),
            self.area.clone(),
            self.empty.clone(),
            self.tabs_hidden.clone(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{first_page, offer, NodeKind, Offer, Project, Space};

    #[test]
    fn an_empty_book_starts_with_one_page() {
        let p = Project::new_in_memory("t").unwrap();
        assert_eq!(offer(&p, false), Offer::StartWriting);

        let chapter = first_page(&p).unwrap().unwrap();
        let scene = p.page_scene(chapter).unwrap();
        assert_eq!(p.manuscript_scenes(), [scene]);
        assert_eq!(p.display_title(scene), "New chapter");
        assert_eq!(p.children(p.root(Space::Manuscript)), [chapter]);

        assert_eq!(offer(&p, false), Offer::PickAPage);
        assert_eq!(first_page(&p).unwrap(), None);
        assert_eq!(p.manuscript_scenes(), [scene]);
    }

    #[test]
    fn a_book_with_only_empty_chapters_starts_in_the_first_one() {
        let p = Project::new_in_memory("t").unwrap();
        let act = p
            .create_node(p.root(Space::Manuscript), NodeKind::Act, "Act One")
            .unwrap();
        let chapter = p.create_node(act, NodeKind::Chapter, "Dawn").unwrap();
        p.create_node(act, NodeKind::Chapter, "Dusk").unwrap();
        assert_eq!(offer(&p, false), Offer::StartWriting);
        assert_eq!(first_page(&p).unwrap(), p.page_scene(chapter));
        assert!(p.page_scene(chapter).is_some());
        assert_eq!(p.children(act).len(), 2);
        assert_eq!(p.display_title(chapter), "Dawn");
    }

    #[test]
    fn a_view_only_book_is_never_offered_a_first_chapter() {
        let p = Project::new_in_memory("t").unwrap();
        assert_eq!(offer(&p, true), Offer::NothingYet);
        p.create_node(p.root(Space::Notes), NodeKind::Note, "Plan").unwrap();
        assert_eq!(offer(&p, true), Offer::PickAPage);
        assert_eq!(offer(&p, false), Offer::StartWriting);
    }
}
