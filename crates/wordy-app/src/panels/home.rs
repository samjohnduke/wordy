//! Home tab: one page with today's count, goals, the manuscript's shape,
//! the placeholder scan and the writing reports. Export, the account
//! and the rest live in the Settings tab.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::chart::BarChart;
use gpui_kit::component::dock::Panel;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::chrono::{Duration, NaiveDate};
use wordy_doc::momentum::{date_str, parse_deadline, parse_goal, today};
use wordy_doc::{Goals, NodeKind, Space, Status, TreeID};

use super::{fields, section};
use crate::app::{CloseTab, SharedProject};
use crate::describe::{count, grouped};

pub enum HomeEvent {
    /// Open a node in an editor tab.
    Open(TreeID),
    /// Open a node and select `len` code points at `offset`.
    Reveal { id: TreeID, offset: usize, len: usize },
    /// Goals changed; persist.
    Changed,
    /// The tab became the displayed one.
    Activated,
    /// The tab was closed.
    Closed,
}

struct Day {
    label: String,
    words: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum GoalKind {
    Daily,
    Manuscript,
    Deadline,
}

impl GoalKind {
    const ALL: [GoalKind; 3] = [GoalKind::Daily, GoalKind::Manuscript, GoalKind::Deadline];

    fn label(self) -> &'static str {
        match self {
            GoalKind::Daily => "Daily goal",
            GoalKind::Manuscript => "Manuscript",
            GoalKind::Deadline => "Deadline",
        }
    }

    fn example(self) -> &'static str {
        match self {
            GoalKind::Daily => "e.g. 500",
            GoalKind::Manuscript => "e.g. 80,000",
            GoalKind::Deadline => "e.g. 31 December 2026",
        }
    }

    fn text(self, goals: &Goals) -> String {
        match self {
            GoalKind::Daily => goals.daily.map(|n| n.to_string()),
            GoalKind::Manuscript => goals.manuscript.map(|n| n.to_string()),
            GoalKind::Deadline => goals.deadline.map(date_str),
        }
        .unwrap_or_default()
    }

    fn read(self, text: &str, goals: &mut Goals) -> Result<(), &'static str> {
        match self {
            GoalKind::Daily => goals.daily = parse_goal(text)?,
            GoalKind::Manuscript => goals.manuscript = parse_goal(text)?,
            GoalKind::Deadline => goals.deadline = parse_deadline(text)?,
        }
        Ok(())
    }
}

struct GoalField {
    kind: GoalKind,
    input: Entity<InputState>,
    /// Text as last loaded or saved, so leaving an untouched field cannot undo a synced change.
    saved: String,
    error: Option<&'static str>,
}

/// The chapter row whose goal is being typed.
struct ChapterGoal {
    chapter: TreeID,
    input: Entity<InputState>,
    /// Text it opened with, so leaving it untouched cannot undo a synced change.
    seen: String,
    error: Option<&'static str>,
    _sub: Subscription,
}

pub struct HomePanel {
    project: SharedProject,
    goal_fields: Vec<GoalField>,
    chapter_goal: Option<ChapterGoal>,
    /// The only tab in the centre, so the tab bar needs its own close button.
    sole_tab: bool,
    pub focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl HomePanel {
    pub fn new(project: SharedProject, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let goals = project.project.goals();
        let goal_fields: Vec<GoalField> = GoalKind::ALL
            .into_iter()
            .map(|kind| {
                let saved = kind.text(&goals);
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(saved.clone())
                        .placeholder(kind.example())
                });
                GoalField {
                    kind,
                    input,
                    saved,
                    error: None,
                }
            })
            .collect();
        let subs = goal_fields
            .iter()
            .map(|field| {
                let kind = field.kind;
                cx.subscribe_in(&field.input, window, move |this, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_goal(kind, window, cx);
                    }
                })
            })
            .collect();
        Self {
            project,
            goal_fields,
            chapter_goal: None,
            sole_tab: false,
            focus: cx.focus_handle(),
            _subs: subs,
        }
    }

    /// Told by the workspace: this is the only tab in the centre.
    pub fn set_sole_tab(&mut self, sole: bool, cx: &mut Context<Self>) {
        if self.sole_tab != sole {
            self.sole_tab = sole;
            cx.notify();
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.project.project.commit_meta();
        cx.emit(HomeEvent::Changed);
        cx.notify();
    }

    fn save_goal(&mut self, kind: GoalKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let Some(field) = self.goal_fields.iter_mut().find(|f| f.kind == kind) else {
            return;
        };
        let text = field.input.read(cx).value().trim().to_string();
        field.error = None;
        cx.notify();
        if text == field.saved {
            return;
        }
        let current = self.project.project.goals();
        let mut goals = current.clone();
        if let Err(help) = kind.read(&text, &mut goals) {
            field.error = Some(help);
            return;
        }
        field.saved = kind.text(&goals);
        let saved = field.saved.clone();
        field.input.update(cx, |s, cx| s.set_value(saved, window, cx));
        if goals != current {
            if let Err(e) = self.project.project.set_goals(&goals) {
                tracing::error!("set goals: {e:#}");
            }
            self.changed(cx);
        }
    }

    /// Save every goal typed but not yet left. One that makes no sense keeps its old value.
    pub fn save_goals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for kind in GoalKind::ALL {
            self.save_goal(kind, window, cx);
        }
        self.save_chapter_goal(cx);
    }

    fn refresh_goals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read_only = self.project.read_only();
        let goals = self.project.project.goals();
        for field in &mut self.goal_fields {
            let now = field.kind.text(&goals);
            if fields::show_unless_edited(&field.input, &mut field.saved, now, read_only, window, cx) {
                field.error = None;
            }
        }
        if read_only {
            self.chapter_goal = None;
        }
    }

    fn edit_chapter_goal(&mut self, chapter: TreeID, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let Ok(node) = self.project.project.node(chapter) else {
            return;
        };
        let current = node.word_goal().map(|g| g.to_string()).unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(current.clone())
                .placeholder("e.g. 5,000")
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.save_chapter_goal(cx);
            }
        });
        self.chapter_goal = Some(ChapterGoal {
            chapter,
            input,
            seen: current,
            error: None,
            _sub: sub,
        });
        cx.notify();
    }

    fn save_chapter_goal(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.chapter_goal else {
            return;
        };
        cx.notify();
        let text = edit.input.read(cx).value();
        if self.project.read_only() || text.trim() == edit.seen {
            self.chapter_goal = None;
            return;
        }
        let goal = match parse_goal(&text) {
            Ok(goal) => goal,
            Err(help) => {
                edit.error = Some(help);
                return;
            }
        };
        let chapter = edit.chapter;
        self.chapter_goal = None;
        let Ok(node) = self.project.project.node(chapter) else {
            return;
        };
        if node.word_goal() != goal {
            if let Err(e) = node.set_word_goal(goal) {
                tracing::error!("chapter goal: {e:#}");
            }
            self.changed(cx);
        }
    }

    fn chapter_goal_cell(&self, chapter: TreeID, words: usize, goal: Option<i64>, cx: &Context<Self>) -> AnyElement {
        let progress = goal
            .filter(|g| *g > 0)
            .map(|g| format!("{}% of {}", (words as i64 * 100 / g).min(999), grouped(g)));
        if self.project.read_only() {
            let muted = cx.theme().muted_foreground;
            return div().text_xs().text_color(muted).children(progress).into_any_element();
        }
        if let Some(edit) = self.chapter_goal.as_ref().filter(|e| e.chapter == chapter) {
            return div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(&edit.input).xsmall())
                .into_any_element();
        }
        Button::new(ElementId::Name(format!("dash-goal-{chapter}").into()))
            .ghost()
            .xsmall()
            .label(progress.unwrap_or_else(|| "Set goal".to_string()))
            .tooltip("Word goal for this chapter")
            .on_click(cx.listener(move |this, _, window, cx| this.edit_chapter_goal(chapter, window, cx)))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn structure_row(
        id: String,
        title: String,
        scenes: usize,
        words: usize,
        muted_title: bool,
        goal: Option<AnyElement>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        h_flex()
            .id(ElementId::Name(id.into()))
            .w_full()
            .px_1()
            .py_0p5()
            .rounded_sm()
            .cursor_pointer()
            .hover(|s| s.bg(theme.secondary))
            .text_sm()
            .child(
                div()
                    .flex_1()
                    .when(muted_title, |d| d.italic().text_color(muted))
                    .child(title),
            )
            .child(div().w(px(80.)).text_color(muted).child(count(scenes, "scene")))
            .child(div().w(px(80.)).text_right().child(grouped(words as i64)))
            .child(h_flex().w(px(130.)).justify_end().children(goal))
            .on_click(on_click)
    }

    fn render_dashboard(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.project.project;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let today = today();
        let goals = p.goals();
        let words_today = p.words_on(today);
        let streak = p.streak(today);
        let manuscript = p.manuscript_word_count();

        let big = |n: String, label: &str| {
            v_flex()
                .gap_0()
                .child(div().text_2xl().font_semibold().child(n))
                .child(div().text_xs().text_color(muted).child(label.to_string()))
        };

        // ---- today ----
        let mut today_box = section("Today", cx).child(
            h_flex()
                .gap_6()
                .child(big(format!("{words_today:+}"), "words today"))
                .child(big(format!("{streak}"), "day streak"))
                .child(big(grouped(manuscript), "manuscript words")),
        );
        if let Some(d) = goals.daily {
            let pct = ((words_today.max(0) as f32 / d as f32) * 100.).min(100.);
            today_box = today_box.child(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child(format!(
                        "Daily goal: {} / {}",
                        grouped(words_today),
                        grouped(d)
                    )))
                    .child(Progress::new("daily-progress").value(pct).color(theme.primary)),
            );
        }

        // ---- manuscript goal ----
        let mut goal_box = section("Goals", cx);
        if let Some(m) = goals.manuscript {
            let pct = ((manuscript as f32 / m as f32) * 100.).min(100.);
            goal_box = goal_box.child(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child(format!(
                        "Manuscript: {} / {}",
                        grouped(manuscript),
                        grouped(m)
                    )))
                    .child(Progress::new("ms-progress").value(pct).color(theme.primary)),
            );
            if let Some(dl) = goals.deadline {
                let days = (dl - today).num_days();
                let line = match goals.required_pace(manuscript, today) {
                    Some(pace) if days >= 0 => {
                        format!(
                            "Deadline {} · {} left · {} words a day needed",
                            date_str(dl),
                            count(days as usize + 1, "day"),
                            grouped(pace)
                        )
                    }
                    _ if days < 0 => format!("Deadline {} passed", date_str(dl)),
                    _ => format!("Deadline {} · goal reached", date_str(dl)),
                };
                goal_box = goal_box.child(div().text_sm().child(line));
            }
        }
        let read_only = self.project.read_only();
        let danger = theme.danger;
        goal_box = goal_box.children(self.goal_fields.iter().map(|field| {
            h_flex()
                .gap_2()
                .items_center()
                .child(div().w(px(90.)).text_xs().text_color(muted).child(field.kind.label()))
                .child(
                    div()
                        .w(px(180.))
                        .child(Input::new(&field.input).small().readonly(read_only)),
                )
                .children(
                    field
                        .error
                        .map(|help| div().flex_1().min_w_0().text_xs().text_color(danger).child(help)),
                )
        }));

        // ---- structure ----
        // Chapters are rows; scenes sitting directly under the root (not yet
        // filed into a chapter) are gathered into one "Unsorted" row.
        let root = p.root(Space::Manuscript);
        let mut rows = v_flex().gap_0().w_full();
        let mut by_status = [0usize; 4];
        let mut unsorted: Vec<(TreeID, usize)> = Vec::new();
        for chapter in p.children(root) {
            let Ok(node) = p.node(chapter) else { continue };
            if node.kind() == NodeKind::Scene {
                let ix = Status::ALL.iter().position(|s| *s == node.status()).unwrap_or(1);
                by_status[ix] += 1;
                unsorted.push((
                    chapter,
                    if node.include_in_compile() {
                        node.word_count()
                    } else {
                        0
                    },
                ));
                continue;
            }
            let mut words = 0usize;
            let mut scenes = 0usize;
            p.walk(chapter, &mut |_, n| {
                if n.kind() == NodeKind::Scene {
                    scenes += 1;
                    if n.include_in_compile() {
                        words += n.word_count();
                    }
                    let ix = Status::ALL.iter().position(|s| *s == n.status()).unwrap_or(1);
                    by_status[ix] += 1;
                }
            });
            let id = chapter;
            rows = rows.child(Self::structure_row(
                format!("dash-ch-{chapter}"),
                node.title(),
                scenes,
                words,
                false,
                (node.kind() == NodeKind::Chapter)
                    .then(|| self.chapter_goal_cell(chapter, words, node.word_goal(), cx)),
                cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::Open(id))),
                cx,
            ));
        }
        if let Some((first, _)) = unsorted.first().copied() {
            let words: usize = unsorted.iter().map(|(_, w)| w).sum();
            rows = rows.child(Self::structure_row(
                "dash-unsorted".to_string(),
                "Unsorted scenes".to_string(),
                unsorted.len(),
                words,
                true,
                None,
                cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::Open(first))),
                cx,
            ));
        }
        let status_line = Status::ALL
            .iter()
            .zip(by_status)
            .filter(|(_, n)| *n > 0)
            .map(|(s, n)| format!("{n} {}", s.label().to_lowercase()))
            .collect::<Vec<_>>()
            .join(" · ");
        let structure = section("Manuscript", cx)
            .child(div().text_xs().text_color(muted).child(if status_line.is_empty() {
                "No scenes yet.".to_string()
            } else {
                status_line
            }))
            .child(rows)
            .children(
                self.chapter_goal
                    .as_ref()
                    .and_then(|edit| edit.error)
                    .map(|help| div().text_xs().text_right().text_color(danger).child(help)),
            );

        v_flex()
            .gap_3()
            .w_full()
            .child(today_box)
            .child(goal_box)
            .child(structure)
            .into_any_element()
    }

    fn render_reports(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.project.project;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let today = today();
        let sessions = p.sessions();
        let mut days: Vec<Day> = Vec::new();
        let mut total = 0i64;
        let mut active = 0usize;
        let mut seconds = 0i64;
        for i in (0..30).rev() {
            let d: NaiveDate = today - Duration::days(i);
            let s = sessions.iter().find(|s| s.date == d);
            let words = s.map(|s| s.words().max(0)).unwrap_or(0);
            if let Some(s) = s {
                seconds += s.seconds;
            }
            if words > 0 {
                active += 1;
            }
            total += words;
            days.push(Day {
                label: d.format("%-d").to_string(),
                words: words as f64,
            });
        }
        let avg = if active > 0 { total / active as i64 } else { 0 };
        let best = sessions.iter().map(|s| s.words()).max().unwrap_or(0);

        let chart = BarChart::new(days)
            .id("words-per-day")
            .band(|d: &Day| d.label.clone())
            .value(|d: &Day| d.words)
            .label_axis(true)
            .value_axis(true)
            .grid(true)
            .tooltip_title(|d: &Day| format!("Day {}", d.label).into())
            .tooltip_value(|_, v| count(v as usize, "word").into());

        let summary = h_flex()
            .gap_6()
            .text_sm()
            .child(div().child(format!("{} in the last 30 days", count(total as usize, "word"))))
            .child(div().text_color(muted).child(format!(
                "Wrote on {} · average {} · best {}",
                count(active, "day"),
                grouped(avg),
                grouped(best)
            )))
            .child(
                div()
                    .text_color(muted)
                    .child(format!("{} written", count(seconds as usize / 3600, "hour"))),
            );

        section("Words per day (last 30 days)", cx)
            .child(summary)
            .child(div().w_full().h(px(220.)).child(chart))
            .into_any_element()
    }

    fn render_placeholders(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.project.project;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let hits = p.placeholders();
        let mut list = v_flex().gap_0p5().w_full();
        let mut last: Option<TreeID> = None;
        for (ix, h) in hits.iter().enumerate() {
            if last != Some(h.node) {
                list = list.child(
                    div()
                        .mt_2()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(h.title.clone()),
                );
                last = Some(h.node);
            }
            let (id, offset, len) = (h.node, h.offset, h.marker.chars().count());
            list = list.child(
                h_flex()
                    .id(ElementId::Name(format!("ph-{ix}").into()))
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.secondary))
                    .text_sm()
                    .child(
                        div()
                            .w(px(160.))
                            .flex_shrink_0()
                            .font_semibold()
                            .child(h.marker.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_color(muted)
                            .child(h.snippet.clone()),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::Reveal { id, offset, len }))),
            );
        }
        if hits.is_empty() {
            list = list.child(div().text_sm().text_color(muted).child(
                "Nothing to fill in. Markers like [TODO], [TK], [FIX], [CHECK], [?] and TK / TBD / XXX are listed here.",
            ));
        }
        section(&format!("Placeholders · {}", hits.len()), cx)
            .child(list)
            .into_any_element()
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
    fn on_removed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_goals(window, cx);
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_goals(window, cx);
        let body = v_flex()
            .gap_3()
            .w_full()
            .child(self.render_dashboard(cx))
            .child(self.render_placeholders(cx))
            .child(self.render_reports(cx));
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .bg(cx.theme().background)
            .child(
                div()
                    .id("home-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(div().max_w(px(820.)).w_full().mx_auto().p_4().child(body)),
            )
    }
}
