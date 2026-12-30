//! Home tab: the book's title, how long it is, and the way back into it.
//! Export, the account and the rest live in the Settings tab.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::Panel;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::Project;

use crate::app::{CloseTab, SharedProject};
use crate::describe::count;

pub enum HomeEvent {
    /// Open the page the author was last on, or make the first one.
    Write,
    AddCharacter,
    /// The tab became the displayed one.
    Activated,
    /// The tab was closed.
    Closed,
}

pub struct HomePanel {
    project: SharedProject,
    /// The only tab in the centre, so the tab bar needs its own close button.
    sole_tab: bool,
    pub focus: FocusHandle,
}

impl HomePanel {
    pub fn new(project: SharedProject, cx: &mut Context<Self>) -> Self {
        Self {
            project,
            sole_tab: false,
            focus: cx.focus_handle(),
        }
    }

    pub fn set_sole_tab(&mut self, sole: bool, cx: &mut Context<Self>) {
        if self.sole_tab != sole {
            self.sole_tab = sole;
            cx.notify();
        }
    }
}

/// What the button says, if there is anything for it to do.
fn invitation(project: &Project, read_only: bool) -> Option<&'static str> {
    match (project.manuscript_scenes().is_empty(), read_only) {
        (false, false) => Some("Continue writing"),
        (false, true) => Some("Read the book"),
        (true, false) => Some("Start writing"),
        (true, true) => None,
    }
}

impl gpui_kit::component::dock::BasePanel for HomePanel {
    fn panel_name(&self) -> &'static str {
        "Home"
    }
    fn closable(&self, _: &App) -> bool {
        true
    }
    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if active {
            cx.emit(HomeEvent::Activated);
            cx.notify();
        }
    }
    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(HomeEvent::Closed);
    }
}

impl EventEmitter<gpui_kit::component::dock::PanelEvent> for HomePanel {}

impl Focusable for HomePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Panel for HomePanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Home".into())
    }

    /// The dock draws no close button on a lone tab, since it will not empty
    /// itself through one. The app allows an empty centre, so the sole tab
    /// offers its own close at the end of the tab bar.
    fn title_suffix(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<impl IntoElement> {
        self.sole_tab.then(|| {
            Button::new("close-sole-tab")
                .icon(IconName::Close)
                .xsmall()
                .ghost()
                .tab_stop(false)
                .tooltip("Close tab")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CloseTab), cx))
        })
    }

    /// The panel draws its own header, so the extra gap the tab group adds
    /// under the tab bar once a second tab opens would only shift the layout.
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<HomeEvent> for HomePanel {}

impl Render for HomePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.project.project;
        let theme = cx.theme();
        let starting = p.manuscript_scenes().is_empty() && !self.project.read_only();
        let button = invitation(p, self.project.read_only()).map(|label| {
            Button::new("home-write")
                .label(label)
                .primary()
                .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::Write)))
        });
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .bg(theme.background)
            .items_center()
            .justify_center()
            .gap_2()
            .p_4()
            .child(div().text_2xl().font_semibold().text_center().child(p.name()))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(count(p.manuscript_word_count() as usize, "word")),
            )
            .when(starting, |d| {
                d.child(div().pt_4().font_semibold().child("Start your first chapter"))
                    .child(
                        div()
                            .text_sm()
                            .text_center()
                            .text_color(theme.muted_foreground)
                            .child("It opens on a blank page. You can add more chapters and scenes as you go."),
                    )
            })
            .child(h_flex().pt_4().gap_2().children(button).when(starting, |d| {
                d.child(
                    Button::new("home-character")
                        .outline()
                        .label("Add a character")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::AddCharacter))),
                )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::invitation;
    use wordy_doc::{NodeKind, Project, Space};

    #[test]
    fn home_offers_a_way_in_only_where_there_is_one() {
        let p = Project::new_in_memory("Book").unwrap();
        assert_eq!(invitation(&p, false), Some("Start writing"));
        assert_eq!(invitation(&p, true), None);
        p.create_node(p.root(Space::Manuscript), NodeKind::Scene, "Dawn")
            .unwrap();
        assert_eq!(invitation(&p, false), Some("Continue writing"));
        assert_eq!(invitation(&p, true), Some("Read the book"));
    }
}
