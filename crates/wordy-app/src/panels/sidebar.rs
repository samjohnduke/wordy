//! The space sidebar: tree of nodes for the current space, with creation,
//! rename, drag-and-drop reorder, duplicate, compile toggle, and trash.

use std::collections::HashSet;

use anyhow::Result;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::Panel;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::templates::{self, Template};
use wordy_doc::{NodeKind, Project, Space, TreeID};

use crate::app::{
    SharedProject, SidebarActivate, SidebarBack, SidebarDown, SidebarLeft, SidebarRename, SidebarRight, SidebarTrash,
    SidebarUp, SIDEBAR_CONTEXT,
};
use crate::arranging::{Change, Step};
use crate::panels::empty::first_page;
use crate::panels::settings::{Section, SettingsPanel};
use crate::{describe, icons};

pub enum SidebarEvent {
    /// Open a node with text, or a page, in an editor tab.
    Open(TreeID),
    /// Titles, order, or metadata changed.
    Changed,
    /// Something the writer can undo was done. Sent before what follows from it.
    Did(Step),
    /// A node was trashed or deleted; close its tab and those of everything
    /// inside it.
    Removed(TreeID),
    /// Escape: hand focus back to the active editor.
    FocusEditor,
    /// Collapse state changed (persisted in layout.json).
    LayoutChanged,
    /// A node's title changed from `from` to `to`.
    Renamed { id: TreeID, from: String, to: String },
}

/// Where a new item goes: beside the selection when that is in `space` and
/// not in Trash, else at the top level of `space`.
fn creation_anchor(project: &Project, selected: Option<TreeID>, space: Space) -> TreeID {
    let root = project.root(space);
    selected.filter(|id| project.is_descendant(*id, root)).unwrap_or(root)
}

#[derive(Debug, PartialEq, Eq)]
enum Place {
    Inside(TreeID),
    After(TreeID),
}

/// Where a new `kind` made at `anchor` goes. Chapters sit side by side: one
/// made from a chapter, or from a scene in it, follows that chapter. Acts sit
/// side by side at the top level.
fn place(project: &Project, anchor: TreeID, kind: NodeKind) -> Place {
    if matches!(kind, NodeKind::Chapter | NodeKind::Act) {
        let mut at = Some(anchor);
        while let Some(node) = at.and_then(|id| project.node(id).ok()) {
            let top_level = node.parent() == Some(project.root(node.space()));
            if node.kind() == NodeKind::Chapter && kind == NodeKind::Chapter || top_level && kind == NodeKind::Act {
                return Place::After(node.id);
            }
            at = node.parent();
        }
    }
    if project.node(anchor).map(|n| n.kind().is_container()).unwrap_or(true) {
        Place::Inside(anchor)
    } else {
        Place::After(anchor)
    }
}

/// What can be made in `space`, in menu order. New Item makes the first.
fn new_kinds(space: Space) -> &'static [NodeKind] {
    match space {
        Space::Manuscript => &[NodeKind::Chapter, NodeKind::Scene, NodeKind::Act],
        Space::World => &[NodeKind::Entity, NodeKind::Folder],
        Space::Notes => &[NodeKind::Note, NodeKind::Folder],
    }
}

/// What the menu on `id` calls making a `kind` from it.
fn new_label(project: &Project, id: TreeID, kind: NodeKind) -> &'static str {
    let in_chapter = kind == NodeKind::Scene && project.node(id).is_ok_and(|n| n.kind() == NodeKind::Chapter);
    match (in_chapter, needs_a_scene(project, id)) {
        (true, true) => "Start writing",
        (true, false) => "Add scene",
        _ => kind.default_title(),
    }
}

/// Make a `kind` at `place`. Scenes start without a name, and a chapter with
/// the scene its text goes in.
fn make(project: &Project, place: Place, kind: NodeKind) -> Result<TreeID> {
    match (kind, place) {
        (NodeKind::Chapter, Place::Inside(parent)) => project.create_chapter(parent),
        (NodeKind::Chapter, Place::After(sibling)) => project.create_chapter_after(sibling),
        (NodeKind::Scene, Place::Inside(parent)) => project.add_scene(parent),
        (NodeKind::Scene, Place::After(sibling)) => project.add_scene_after(sibling),
        (_, Place::Inside(parent)) => project.create_node(parent, kind, kind.default_title()),
        (_, Place::After(sibling)) => project.create_node_after(sibling, kind, kind.default_title()),
    }
}

/// A chapter with nothing in it yet to write in.
fn needs_a_scene(project: &Project, id: TreeID) -> bool {
    project.node(id).is_ok_and(|n| n.kind() == NodeKind::Chapter) && project.children(id).is_empty()
}

/// What `id` holds, as the author sees it: a page is one item.
fn children_shown(project: &Project, id: TreeID) -> Vec<TreeID> {
    if project.page_scene(id).is_some() {
        return Vec::new();
    }
    project.children(id)
}

/// Whether `id` has rows of its own to fold away. A page has none.
fn folds(project: &Project, id: TreeID) -> bool {
    project.node(id).is_ok_and(|n| n.kind().is_container()) && project.page_scene(id).is_none()
}

/// The rows under `parent`, top to bottom, leaving out what is folded away.
fn unfolded_rows(project: &Project, parent: TreeID, collapsed: &HashSet<TreeID>, out: &mut Vec<TreeID>) {
    for child in children_shown(project, parent) {
        out.push(child);
        if !collapsed.contains(&child) {
            unfolded_rows(project, child, collapsed, out);
        }
    }
}

/// The rows the tree draws, top to bottom. Search results take the tree's
/// place unless the list is filtered to `mentions`, which also hides the trash.
fn drawn_rows(
    project: &Project,
    space: Space,
    collapsed: &HashSet<TreeID>,
    searching: bool,
    mentions: Option<&HashSet<TreeID>>,
    show_trash: bool,
) -> Vec<TreeID> {
    let mut rows = Vec::new();
    if searching && mentions.is_none() {
        return rows;
    }
    unfolded_rows(project, project.root(space), collapsed, &mut rows);
    if let Some(mentions) = mentions {
        rows.retain(|id| mentions.contains(id));
    } else if show_trash {
        unfolded_rows(project, project.trash(space), collapsed, &mut rows);
    }
    rows
}

/// Unfold `id` and everything it sits in; true when something was folded.
fn unfold_to(project: &Project, id: TreeID, collapsed: &mut HashSet<TreeID>) -> bool {
    let mut changed = false;
    let mut cur = Some(id);
    while let Some(id) = cur {
        changed |= collapsed.remove(&id);
        cur = project.node(id).ok().and_then(|n| n.parent());
    }
    changed
}

/// The name something new in World starts with, until the writer types one.
fn new_title(template: Template) -> String {
    if template == templates::CUSTOM {
        return "New item".into();
    }
    format!("New {}", template.label.to_lowercase())
}

/// What to say before `id` and everything inside it is deleted for good.
fn delete_warning(project: &Project, id: TreeID) -> Option<(String, String)> {
    project.node(id).ok()?;
    let title = project.full_title(id);
    let mut inside = 0;
    project.walk(id, &mut |id, _| {
        inside += usize::from(project.page_chapter(id).is_none())
    });
    let detail = match inside {
        0 => "You can't undo this.".to_string(),
        1 => "The 1 item inside it goes too. You can't undo this.".to_string(),
        n => format!("The {n} items inside it go too. You can't undo this."),
    };
    Some((format!("Delete “{title}” permanently?"), detail))
}

/// The dragged row's floating preview.
#[derive(Clone)]
struct DragNode {
    id: TreeID,
    title: SharedString,
}

impl Render for DragNode {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_sm()
            .text_sm()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_md()
            .child(self.title.clone())
    }
}

/// Only a scene can join a page. A chapter dropped in one would bury the page's text.
fn can_drop_into(project: &Project, dragged: TreeID, target: TreeID) -> bool {
    project.page_scene(target).is_none() || project.node(dragged).is_ok_and(|n| n.kind() == NodeKind::Scene)
}

/// Where a dragged row would land relative to the row under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropZone {
    Before,
    Into,
    After,
}

/// What a finished name box does next.
#[derive(Debug, PartialEq, Eq)]
enum AfterNaming {
    Open,
    FocusTree,
    /// A click elsewhere ended it, and that is where the keyboard belongs.
    Stay,
}

fn after_naming(naming: Naming, has_text: bool, still_focused: bool) -> AfterNaming {
    let open = match naming {
        Naming::New => true,
        Naming::NewAndOpen => still_focused,
        Naming::Old => false,
    };
    if open && has_text {
        AfterNaming::Open
    } else if still_focused {
        AfterNaming::FocusTree
    } else {
        AfterNaming::Stay
    }
}

/// The title `typed` for `id` leaves it with. Nothing typed keeps the one it
/// has, except on a scene that goes back to its number.
fn title_to_save(project: &Project, id: TreeID, typed: &str) -> Option<String> {
    let title = project.node(id).ok()?.title();
    let typed = typed.trim();
    if typed == title || (typed.is_empty() && !project.can_be_untitled(id)) {
        return None;
    }
    Some(typed.to_string())
}

/// What a name box is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Naming {
    Old,
    New,
    /// A new page, open behind the name box.
    NewAndOpen,
}

struct Rename {
    id: TreeID,
    naming: Naming,
    input: Entity<InputState>,
    _sub: Subscription,
}

pub struct SidebarPanel {
    project: SharedProject,
    space: Space,
    selected: Option<TreeID>,
    collapsed: HashSet<TreeID>,
    rename: Option<Rename>,
    /// A new chapter to name. Its tab takes the keyboard when it opens, so the box waits for that.
    name_once_open: Option<TreeID>,
    /// Row under a dragged node and where it would drop.
    drop_hint: Option<(TreeID, DropZone)>,
    show_trash: bool,
    search: Entity<InputState>,
    query: String,
    /// Only show scenes mentioning this entity (and their chapters).
    mention_filter: Option<(TreeID, String)>,
    filter_ids: HashSet<TreeID>,
    scroll: ScrollHandle,
    /// Item to scroll to once its row is on show.
    scroll_to: Option<TreeID>,
    /// Trashing the open item brings another tab forward; don't scroll to that one.
    hold_still: bool,
    /// Set while the Settings tab is in front: the sidebar then lists its
    /// sections instead of the tree, and the tab reads "Settings".
    settings: Option<(Entity<SettingsPanel>, Subscription)>,
    weak: WeakEntity<Self>,
    pub focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl SidebarPanel {
    pub fn new(project: SharedProject, space: Space, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the project"));
        let sub = cx.subscribe_in(&search, window, |this, input, ev: &InputEvent, _window, cx| {
            if matches!(ev, InputEvent::Change) {
                this.query = input.read(cx).value().trim().to_string();
                cx.notify();
            }
        });
        Self {
            project,
            space,
            selected: None,
            collapsed: HashSet::new(),
            rename: None,
            name_once_open: None,
            drop_hint: None,
            show_trash: false,
            search,
            query: String::new(),
            mention_filter: None,
            filter_ids: HashSet::new(),
            scroll: ScrollHandle::new(),
            scroll_to: None,
            hold_still: false,
            settings: None,
            weak: cx.weak_entity(),
            focus: cx.focus_handle(),
            _subs: vec![sub],
        }
    }

    /// Show the Settings sections in place of the tree (`Some`), or the
    /// tree again (`None`). The workspace calls this as the front tab changes.
    pub fn set_settings(&mut self, settings: Option<Entity<SettingsPanel>>, cx: &mut Context<Self>) {
        let shown = self.settings.as_ref().map(|(s, _)| s.entity_id());
        if shown == settings.as_ref().map(|s| s.entity_id()) {
            return;
        }
        if settings.is_some() {
            self.finish_rename(true, cx);
        }
        self.settings = settings.map(|s| {
            // Redraw when the page changes from inside the tab, e.g. restore.
            let sub = cx.observe(&s, |_, _, cx| cx.notify());
            (s, sub)
        });
        cx.notify();
    }

    pub fn showing_settings(&self) -> bool {
        self.settings.is_some()
    }

    fn render_settings_nav(&self, settings: &Entity<SettingsPanel>, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let current = settings.read(cx).section_shown();
        let settings = settings.clone();
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context(SIDEBAR_CONTEXT)
            .on_action(cx.listener(Self::on_up))
            .on_action(cx.listener(Self::on_down))
            .p_1()
            .gap_0p5()
            .child(div().px_2().py_1().child(super::heading("Settings", cx)))
            .children(Section::ALL.into_iter().map(|s| {
                let on = s == current;
                let settings = settings.clone();
                div()
                    .id(s.id())
                    .w_full()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_sm()
                    .when(on, |d| d.bg(theme.secondary).font_semibold())
                    .when(!on, |d| {
                        d.text_color(theme.muted_foreground)
                            .hover(|s| s.bg(theme.secondary.opacity(0.5)))
                    })
                    .child(s.label())
                    .on_click(move |_, _, cx| settings.update(cx, |p, cx| p.show_section(s, cx)))
            }))
    }

    /// Focus the project search box.
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            // No search box while the sections are shown; take the keyboard.
            window.focus(&self.focus, cx);
            return;
        }
        self.search.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
    }

    pub fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Setting the value sends no change event, so the query is cleared here too.
        self.query.clear();
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn render_search_results(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let hits = self.project.search(&self.query, 50);
        let muted = cx.theme().muted_foreground;
        if hits.is_empty() {
            return vec![div()
                .p_2()
                .text_sm()
                .text_color(muted)
                .child("No matches.")
                .into_any_element()];
        }
        hits.into_iter()
            .enumerate()
            .map(|(ix, hit)| {
                let id = hit.node;
                let snippet: String = hit.snippet.chars().filter(|c| *c != '\u{1}' && *c != '\u{2}').collect();
                v_flex()
                    .id(ElementId::Name(format!("hit-{ix}").into()))
                    .w_full()
                    .px_2()
                    .py_1()
                    .gap_0()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().secondary))
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(div().text_sm().font_semibold().child(hit.title))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(describe::place_and_type(&self.project.project, id)),
                            ),
                    )
                    .child(div().text_xs().text_color(muted).child(snippet))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_result(id, cx)))
                    .into_any_element()
            })
            .collect()
    }

    pub fn set_space(&mut self, space: Space, cx: &mut Context<Self>) {
        self.finish_rename(true, cx);
        self.space = space;
        if space != Space::Manuscript {
            self.mention_filter = None;
            self.filter_ids.clear();
        }
        cx.notify();
    }

    /// Show only Manuscript scenes that mention `entity` (plus their chapters),
    /// or everything again with `None`.
    pub fn set_mention_filter(&mut self, entity: Option<TreeID>, cx: &mut Context<Self>) {
        self.filter_ids.clear();
        self.mention_filter = None;
        if let Some(entity) = entity {
            let title = self.project.project.node(entity).map(|n| n.title()).unwrap_or_default();
            self.mention_filter = Some((entity, title));
            self.refresh_filter();
        }
        cx.notify();
    }

    /// Recompute the filtered set from the index (after edits or renames).
    pub fn refresh_filter(&mut self) {
        let Some((entity, title)) = self.mention_filter.as_mut() else {
            return;
        };
        if let Ok(n) = self.project.project.node(*entity) {
            *title = n.title();
        }
        let entity = *entity;
        self.filter_ids.clear();
        for b in self.project.appears_in(entity) {
            if b.space != Space::Manuscript.as_str() {
                continue;
            }
            let mut cur = Some(b.node);
            while let Some(id) = cur {
                if !self.filter_ids.insert(id) {
                    break;
                }
                cur = self.project.project.node(id).ok().and_then(|n| n.parent());
            }
        }
    }

    /// The selected item. What was picked may have become a page's scene, or
    /// stopped being one, since.
    fn selection(&self) -> Option<TreeID> {
        self.selected.map(|id| self.project.project.item(id))
    }

    /// Select `id` and scroll to it, leaving folded items folded.
    pub fn select(&mut self, id: Option<TreeID>, cx: &mut Context<Self>) {
        let id = id.map(|id| self.project.project.item(id));
        self.selected = id;
        self.scroll_to = id;
        cx.notify();
    }

    /// The open item is now `id`. A row clicked here is already selected, so
    /// the list only moves when the change came from elsewhere.
    pub fn follow(&mut self, id: TreeID, cx: &mut Context<Self>) {
        let hold_still = std::mem::take(&mut self.hold_still);
        let id = self.project.project.item(id);
        if self.selection() == Some(id) {
            return;
        }
        if hold_still {
            self.selected = Some(id);
            cx.notify();
        } else {
            self.reveal(id, cx);
        }
    }

    /// The page `id` has opened and taken the keyboard: name it if it is new.
    pub fn name_if_new(&mut self, id: TreeID, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.project.project.item(id);
        if self.name_once_open.take() == Some(id) {
            self.begin_rename(id, Naming::NewAndOpen, window, cx);
        }
    }

    pub fn hold_still(&mut self) {
        self.hold_still = true;
    }

    /// Select `id`, unfold it and every ancestor so the row and its children
    /// show, and scroll to it.
    pub fn reveal(&mut self, id: TreeID, cx: &mut Context<Self>) {
        let id = self.project.project.item(id);
        if unfold_to(&self.project.project, id, &mut self.collapsed) {
            cx.emit(SidebarEvent::LayoutChanged);
        }
        self.select(Some(id), cx);
    }

    pub fn collapsed_ids(&self) -> Vec<TreeID> {
        self.collapsed.iter().copied().collect()
    }

    pub fn set_collapsed(&mut self, ids: Vec<TreeID>, cx: &mut Context<Self>) {
        self.collapsed = ids.into_iter().collect();
        cx.notify();
    }

    fn set_folded(&mut self, id: TreeID, folded: bool, cx: &mut Context<Self>) {
        let changed = if folded {
            self.collapsed.insert(id)
        } else {
            self.collapsed.remove(&id)
        };
        if changed {
            cx.emit(SidebarEvent::LayoutChanged);
        }
        cx.notify();
    }

    fn toggle_folded(&mut self, id: TreeID, cx: &mut Context<Self>) {
        let folded = !self.collapsed.contains(&id);
        self.set_folded(id, folded, cx);
    }

    // ----- keyboard navigation --------------------------------------------

    /// Focus the tree for arrow-key navigation, selecting the first row if
    /// nothing is selected.
    pub fn focus_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            self.selected = self.visible_rows().first().copied();
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn visible_rows(&self) -> Vec<TreeID> {
        self.rows(self.show_trash)
    }

    fn rows(&self, show_trash: bool) -> Vec<TreeID> {
        drawn_rows(
            &self.project.project,
            self.space,
            &self.collapsed,
            !self.query.is_empty(),
            self.mention_filter.as_ref().map(|_| &self.filter_ids),
            show_trash,
        )
    }

    /// The selected item, if its row is on show for keys to act on.
    fn selected_row(&self) -> Option<TreeID> {
        self.selection().filter(|id| self.visible_rows().contains(id))
    }

    /// Scroll to the item waiting for it, if the tree shows its row.
    fn scroll_to_waiting(&mut self) {
        let Some(id) = self.scroll_to else { return };
        if let Some(ix) = self.rows(false).iter().position(|r| *r == id) {
            self.scroll.scroll_to_item(ix);
            self.scroll_to = None;
        }
    }

    /// Keys go to the search box or the rename field while one has focus.
    fn keyboard_blocked(&self, window: &Window, cx: &App) -> bool {
        self.rename.is_some() || self.search.read(cx).focus_handle(cx).is_focused(window)
    }

    fn step_selection(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((settings, _)) = &self.settings {
            // Up and Down walk the Settings pages while the tab is in front.
            settings.update(cx, |p, cx| p.show_section(p.section_shown().step(delta), cx));
            return;
        }
        if self.keyboard_blocked(window, cx) {
            cx.propagate();
            return;
        }
        let rows = self.visible_rows();
        if rows.is_empty() {
            return;
        }
        let ix = self.selection().and_then(|s| rows.iter().position(|r| *r == s));
        let next = match ix {
            Some(i) => (i as isize + delta).clamp(0, rows.len() as isize - 1) as usize,
            None if delta > 0 => 0,
            None => rows.len() - 1,
        };
        self.selected = Some(rows[next]);
        cx.notify();
    }

    fn on_up(&mut self, _: &SidebarUp, window: &mut Window, cx: &mut Context<Self>) {
        self.step_selection(-1, window, cx);
    }

    fn on_down(&mut self, _: &SidebarDown, window: &mut Window, cx: &mut Context<Self>) {
        self.step_selection(1, window, cx);
    }

    /// Left: collapse an open container, else jump to the parent.
    fn on_left(&mut self, _: &SidebarLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.keyboard_blocked(window, cx) {
            cx.propagate();
            return;
        }
        let Some(id) = self.selected_row() else { return };
        let p = &self.project.project;
        let Ok(node) = p.node(id) else { return };
        if !self.collapsed.contains(&id) && !children_shown(p, id).is_empty() {
            self.set_folded(id, true, cx);
        } else if let Some(parent) = node.parent() {
            let parent_is_root = p
                .node(parent)
                .map(|n| matches!(n.kind(), NodeKind::Root | NodeKind::Trash))
                .unwrap_or(true);
            if !parent_is_root {
                self.selected = Some(parent);
            }
        }
        cx.notify();
    }

    /// Right: expand a collapsed container, else step into its first child.
    fn on_right(&mut self, _: &SidebarRight, window: &mut Window, cx: &mut Context<Self>) {
        if self.keyboard_blocked(window, cx) {
            cx.propagate();
            return;
        }
        let Some(id) = self.selected_row() else { return };
        let p = &self.project.project;
        if !folds(p, id) {
            return;
        }
        if self.collapsed.contains(&id) {
            self.set_folded(id, false, cx);
            return;
        }
        let rows = self.visible_rows();
        if let Some(first) = p.children(id).into_iter().find(|child| rows.contains(child)) {
            self.selected = Some(first);
        }
        cx.notify();
    }

    /// Enter: open a document, or fold/unfold a container.
    fn on_activate(&mut self, _: &SidebarActivate, window: &mut Window, cx: &mut Context<Self>) {
        if self.keyboard_blocked(window, cx) {
            cx.propagate();
            return;
        }
        let Some(id) = self.selected_row() else { return };
        if folds(&self.project.project, id) {
            self.toggle_folded(id, cx);
        } else {
            self.activate(id, cx);
        }
    }

    fn on_back(&mut self, _: &SidebarBack, window: &mut Window, cx: &mut Context<Self>) {
        if self.rename.is_some() {
            self.cancel_rename(window, cx);
            return;
        }
        if !self.query.is_empty() {
            self.clear_search(window, cx);
            return;
        }
        cx.emit(SidebarEvent::FocusEditor);
    }

    fn on_rename(&mut self, _: &SidebarRename, window: &mut Window, cx: &mut Context<Self>) {
        if self.keyboard_blocked(window, cx) {
            cx.propagate();
            return;
        }
        if let Some(id) = self.selected_row() {
            self.begin_rename(id, Naming::Old, window, cx);
        }
    }

    /// Delete: move the selection to the trash (never deletes for good).
    fn on_trash(&mut self, _: &SidebarTrash, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if self.keyboard_blocked(window, cx) {
            cx.propagate();
            return;
        }
        let Some(id) = self.selected_row() else { return };
        if !self.project.project.is_live(id) {
            return;
        }
        let rows = self.visible_rows();
        let ix = rows.iter().position(|r| *r == id);
        self.trash(id, cx);
        // Keep the keyboard somewhere useful: the row that moved up into place.
        let rows = self.visible_rows();
        if let Some(ix) = ix {
            self.selected = rows.get(ix).or_else(|| rows.last()).copied();
        }
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.project.project.commit_meta();
        cx.emit(SidebarEvent::Changed);
        cx.notify();
    }

    /// Create what this space is mostly made of, next to the selection.
    pub fn new_leaf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_by_selection(new_kinds(self.space)[0], window, cx);
    }

    fn new_by_selection(&mut self, kind: NodeKind, window: &mut Window, cx: &mut Context<Self>) {
        let anchor = creation_anchor(&self.project.project, self.selection(), self.space);
        self.create(anchor, kind, window, cx);
    }

    /// The header's button: a folder at the top level.
    fn new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.project.project.root(self.space);
        self.create(root, NodeKind::Folder, window, cx);
    }

    /// Start a book with nothing to write in yet.
    pub fn start_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.finish_rename(true, cx);
        match first_page(&self.project.project) {
            Ok(Some(added)) => {
                self.did_add(added, true, cx);
                self.changed(cx);
                let chapter = self.project.project.item(added);
                self.set_mention_filter(None, cx);
                self.clear_search(window, cx);
                self.reveal(chapter, cx);
                cx.emit(SidebarEvent::Open(chapter));
            }
            Ok(None) => {}
            Err(e) => tracing::error!("start writing: {e:#}"),
        }
    }

    /// Create something of this type in World, beside the selection.
    pub fn new_of_type(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.new_leaf(window, cx);
        let Some(id) = self.rename.as_ref().map(|r| r.id) else {
            return;
        };
        let typed = self.project.project.node(id).and_then(|node| {
            node.set_template(template.id)?;
            node.set_title(&new_title(template))
        });
        if let Err(e) = typed {
            tracing::error!("set type: {e:#}");
        }
        self.changed(cx);
        self.begin_rename(id, Naming::New, window, cx);
    }

    /// The + menu in the manuscript.
    fn new_menu(this: &WeakEntity<Self>, menu: PopupMenu) -> PopupMenu {
        new_kinds(Space::Manuscript).iter().fold(menu, |menu, kind| {
            let this = this.clone();
            menu.item(PopupMenuItem::new(kind.default_title()).on_click(move |_, window, cx| {
                this.update(cx, |s, cx| s.new_by_selection(*kind, window, cx)).ok();
            }))
        })
    }

    /// The + menu in World: one entry per type.
    fn type_menu(this: &WeakEntity<Self>, menu: PopupMenu) -> PopupMenu {
        templates::ALL.into_iter().fold(menu, |menu, template| {
            let this = this.clone();
            menu.item(
                PopupMenuItem::new(template.label)
                    .icon(icons::for_type(template.id))
                    .on_click(move |_, window, cx| {
                        this.update(cx, |s, cx| s.new_of_type(template, window, cx)).ok();
                    }),
            )
        })
    }

    /// Create `kind` at `anchor` (see `place`) and show it.
    fn create(&mut self, anchor: TreeID, kind: NodeKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.finish_rename(true, cx);
        let p = &self.project.project;
        match make(p, place(p, anchor, kind), kind) {
            Ok(id) => self.show_new(id, kind, window, cx),
            Err(e) => tracing::error!("create node: {e:#}"),
        }
    }

    /// Save something just made, and open it or start naming it.
    fn show_new(&mut self, id: TreeID, kind: NodeKind, window: &mut Window, cx: &mut Context<Self>) {
        self.did_add(id, true, cx);
        self.changed(cx);
        let p = &self.project.project;
        let text = p.text_node(id);
        if self.settings.is_some() && text.is_some() {
            // The Settings sections are in the tree's place, so there is no row to name it in.
            cx.emit(SidebarEvent::Open(id));
            return;
        }
        let numbered = p.can_be_untitled(id);
        self.set_mention_filter(None, cx);
        self.clear_search(window, cx);
        self.reveal(id, cx);
        if kind == NodeKind::Chapter && text.is_some() {
            self.name_once_open = Some(id);
            cx.emit(SidebarEvent::Open(id));
        } else if numbered {
            cx.emit(SidebarEvent::Open(id));
        } else {
            // Name it first; committing the name opens it (see `commit_rename`).
            self.begin_rename(id, Naming::New, window, cx);
        }
    }

    fn begin_rename(&mut self, id: TreeID, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let id = self.project.project.item(id);
        let Ok(node) = self.project.project.node(id) else {
            return;
        };
        let title = node.title();
        if self.rename.as_ref().is_some_and(|r| r.id != id) {
            self.finish_rename(true, cx);
        }
        let shown = self.project.project.display_title(id);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title).placeholder(shown));
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } | InputEvent::Blur => this.commit_rename(window, cx),
            _ => {}
        });
        self.rename = Some(Rename {
            id,
            naming,
            input,
            _sub: sub,
        });
        cx.notify();
    }

    pub fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.rename.as_ref() else {
            return;
        };
        let (id, naming) = (rename.id, rename.naming);
        let focused = rename.input.read(cx).focus_handle(cx).is_focused(window);
        if self.finish_rename(true, cx) {
            self.go_on_from_naming(id, naming, focused, window, cx);
        }
    }

    /// Escape: leave the name as it was. Something new stays, with the name it started with.
    fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(rename) = self.rename.take() {
            self.go_on_from_naming(rename.id, rename.naming, true, window, cx);
            cx.notify();
        }
    }

    fn go_on_from_naming(
        &mut self,
        id: TreeID,
        naming: Naming,
        focused: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_text = self.project.project.text_node(id).is_some();
        match after_naming(naming, has_text, focused) {
            AfterNaming::Open => cx.emit(SidebarEvent::Open(id)),
            AfterNaming::FocusTree => window.focus(&self.focus, cx),
            AfterNaming::Stay => {}
        }
    }

    /// Keep the name being typed, if any, without going anywhere. `announce`
    /// has the workspace ask about the old one in the text.
    pub fn finish_rename(&mut self, announce: bool, cx: &mut Context<Self>) -> bool {
        let Some(rename) = self.rename.take() else {
            return false;
        };
        if self.project.read_only() {
            cx.notify();
            return false;
        }
        let p = &self.project.project;
        if let (Ok(node), Some(to)) = (
            p.node(rename.id),
            title_to_save(p, rename.id, &rename.input.read(cx).value()),
        ) {
            let from = node.title();
            if let Err(e) = node.set_title(&to) {
                tracing::error!("rename: {e:#}");
            } else if announce {
                cx.emit(SidebarEvent::Renamed {
                    id: rename.id,
                    from,
                    to,
                });
            } else if node.kind() == NodeKind::Entity {
                if let Err(e) = p.keep_old_name(&p.rename(rename.id, &from, &to)) {
                    tracing::error!("keep the old name: {e:#}");
                }
            }
        }
        self.changed(cx);
        true
    }

    fn did(&mut self, id: TreeID, change: Change, cx: &mut Context<Self>) {
        let step = Step::new(&self.project.project, id, change);
        cx.emit(SidebarEvent::Did(step));
    }

    fn did_add(&mut self, id: TreeID, opened: bool, cx: &mut Context<Self>) {
        let mut step = Step::new(&self.project.project, id, Change::Added);
        step.open = opened.then_some(id);
        cx.emit(SidebarEvent::Did(step));
    }

    /// Run `go`, which moves `id`.
    fn relocate(&mut self, id: TreeID, go: impl FnOnce(&Project) -> Result<()>, cx: &mut Context<Self>) {
        let p = &self.project.project;
        let from = p.place_of(id);
        if let Err(e) = go(p) {
            tracing::error!("move: {e:#}");
        }
        if let (Some(from), Some(to)) = (from, p.place_of(id)) {
            if from != to {
                self.did(id, Change::Moved { from, to }, cx);
            }
        }
        self.changed(cx);
    }

    fn move_by(&mut self, id: TreeID, delta: i32, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let p = &self.project.project;
        let Ok(node) = p.node(id) else { return };
        let Some(parent) = node.parent() else { return };
        let siblings = p.children(parent);
        let Some(ix) = siblings.iter().position(|s| *s == id) else {
            return;
        };
        if delta < 0 && ix > 0 {
            self.relocate(id, |p| p.move_before(id, siblings[ix - 1]), cx);
        } else if delta > 0 && ix + 1 < siblings.len() {
            self.relocate(id, |p| p.move_after(id, siblings[ix + 1]), cx);
        }
    }

    fn duplicate(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        match self.project.project.duplicate_node(id) {
            Ok(new_id) => {
                self.selected = Some(new_id);
                self.did_add(new_id, false, cx);
            }
            Err(e) => tracing::error!("duplicate: {e:#}"),
        }
        self.changed(cx);
    }

    /// Finish a drag: put `dragged` before/after/inside `target`.
    fn drop_node(&mut self, dragged: TreeID, target: TreeID, zone: DropZone, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.drop_hint = None;
        let p = &self.project.project;
        if dragged == target || p.is_descendant(target, dragged) || !p.is_live(dragged) {
            cx.notify();
            return;
        }
        if zone == DropZone::Into && self.collapsed.remove(&target) {
            cx.emit(SidebarEvent::LayoutChanged);
        }
        self.selected = Some(dragged);
        self.relocate(
            dragged,
            |p| match zone {
                DropZone::Before => p.move_before(dragged, target),
                DropZone::After => p.move_after(dragged, target),
                DropZone::Into => p.move_into(dragged, target),
            },
            cx,
        );
    }

    /// Drop on the empty space under the tree: append to the space root.
    fn drop_at_end(&mut self, dragged: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.drop_hint = None;
        let root = self.project.project.root(self.space);
        self.selected = Some(dragged);
        self.relocate(dragged, |p| p.move_into(dragged, root), cx);
    }

    /// Track where a drag would land over row `id`.
    fn drag_over_row(&mut self, id: TreeID, is_container: bool, ev: &DragMoveEvent<DragNode>, cx: &mut Context<Self>) {
        let b = ev.bounds;
        let pos = ev.event.position;
        if !b.contains(&pos) {
            if self.drop_hint.map(|h| h.0) == Some(id) {
                self.drop_hint = None;
                cx.notify();
            }
            return;
        }
        let dragged = ev.drag(cx).id;
        if dragged == id || self.project.project.is_descendant(id, dragged) {
            if self.drop_hint.is_some() {
                self.drop_hint = None;
                cx.notify();
            }
            return;
        }
        let frac: f32 = (pos.y - b.origin.y) / b.size.height;
        let zone = if is_container && can_drop_into(&self.project.project, dragged, id) {
            if frac < 0.25 {
                DropZone::Before
            } else if frac > 0.75 {
                DropZone::After
            } else {
                DropZone::Into
            }
        } else if frac < 0.5 {
            DropZone::Before
        } else {
            DropZone::After
        };
        if self.drop_hint != Some((id, zone)) {
            self.drop_hint = Some((id, zone));
            cx.notify();
        }
    }

    fn trash(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let step = Step::new(&self.project.project, id, Change::Trashed);
        match self.project.project.trash_node(id) {
            Ok(()) => cx.emit(SidebarEvent::Did(step)),
            Err(e) => tracing::error!("trash: {e:#}"),
        }
        self.deselect(id);
        cx.emit(SidebarEvent::Removed(id));
        self.changed(cx);
    }

    pub fn deselect(&mut self, id: TreeID) {
        if self.selection() == Some(id) {
            self.selected = None;
        }
    }

    fn restore(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        match self.project.project.restore_node(id) {
            Ok(()) => self.did(id, Change::Restored, cx),
            Err(e) => tracing::error!("restore: {e:#}"),
        }
        self.changed(cx);
    }

    fn ask_to_delete_forever(&mut self, id: TreeID, window: &mut Window, cx: &mut Context<Self>) {
        let Some((message, detail)) = delete_warning(&self.project.project, id) else {
            return;
        };
        super::confirm(&message, &detail, "Delete permanently", window, cx, move |this, cx| {
            this.delete_forever(id, cx)
        });
    }

    fn delete_forever(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Err(e) = self.project.project.delete_node(id) {
            tracing::error!("delete: {e:#}");
        }
        cx.emit(SidebarEvent::Removed(id));
        self.changed(cx);
    }

    fn toggle_compile(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Ok(node) = self.project.project.node(id) {
            let included = !node.include_in_compile();
            match node.set_include_in_compile(included) {
                Ok(()) => self.did(id, Change::Included(included), cx),
                Err(e) => tracing::error!("compile toggle: {e:#}"),
            }
        }
        self.changed(cx);
    }

    /// Open a search result, ready to be seen in the tree once the search is cleared.
    fn open_result(&mut self, id: TreeID, cx: &mut Context<Self>) {
        self.reveal(id, cx);
        self.activate(id, cx);
    }

    fn activate(&mut self, id: TreeID, cx: &mut Context<Self>) {
        self.selected = Some(id);
        if self.project.project.text_node(id).is_some() {
            cx.emit(SidebarEvent::Open(id));
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn node_menu(
        project: &SharedProject,
        this: WeakEntity<Self>,
        kinds: &'static [NodeKind],
        id: TreeID,
        in_trash: bool,
        menu: PopupMenu,
    ) -> PopupMenu {
        let Ok(node) = project.project.node(id) else {
            return menu;
        };
        let kind = node.kind();

        if project.read_only() {
            return menu.label(super::VIEW_ONLY);
        }
        if in_trash {
            return menu
                .item(PopupMenuItem::new("Restore").on_click({
                    let this = this.clone();
                    move |_, _, cx| this.update(cx, |s, cx| s.restore(id, cx)).ok().unwrap_or(())
                }))
                .separator()
                .item(PopupMenuItem::new("Delete permanently…").on_click({
                    let this = this.clone();
                    move |_, window, cx| {
                        this.update(cx, |s, cx| s.ask_to_delete_forever(id, window, cx))
                            .ok()
                            .unwrap_or(())
                    }
                }));
        }

        let menu = kinds.iter().fold(menu, |menu, kind| {
            let this = this.clone();
            menu.item(
                PopupMenuItem::new(new_label(&project.project, id, *kind)).on_click(move |_, window, cx| {
                    this.update(cx, |s, cx| s.create(id, *kind, window, cx)).ok();
                }),
            )
        });
        let mut menu = menu
            .separator()
            .item(PopupMenuItem::new("Rename").on_click({
                let this = this.clone();
                move |_, window, cx| {
                    this.update(cx, |s, cx| s.begin_rename(id, Naming::Old, window, cx))
                        .ok()
                        .unwrap_or(())
                }
            }))
            .item(PopupMenuItem::new("Duplicate").on_click({
                let this = this.clone();
                move |_, _, cx| this.update(cx, |s, cx| s.duplicate(id, cx)).ok().unwrap_or(())
            }))
            .item(PopupMenuItem::new("Move up").on_click({
                let this = this.clone();
                move |_, _, cx| this.update(cx, |s, cx| s.move_by(id, -1, cx)).ok().unwrap_or(())
            }))
            .item(PopupMenuItem::new("Move down").on_click({
                let this = this.clone();
                move |_, _, cx| this.update(cx, |s, cx| s.move_by(id, 1, cx)).ok().unwrap_or(())
            }));

        if matches!(kind, NodeKind::Scene | NodeKind::Chapter) {
            let include = node.include_in_compile();
            menu = menu
                .separator()
                .item(PopupMenuItem::new("Include in the book").checked(include).on_click({
                    let this = this.clone();
                    move |_, _, cx| this.update(cx, |s, cx| s.toggle_compile(id, cx)).ok().unwrap_or(())
                }));
        }

        menu.separator().item(PopupMenuItem::new("Move to trash").on_click({
            let this = this.clone();
            move |_, _, cx| this.update(cx, |s, cx| s.trash(id, cx)).ok().unwrap_or(())
        }))
    }

    fn render_node(&self, id: TreeID, depth: usize, in_trash: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let Ok(node) = self.project.project.node(id) else {
            return out;
        };
        if self.mention_filter.is_some() && !in_trash && !self.filter_ids.contains(&id) {
            return out;
        }
        let kind = node.kind();
        let p = &self.project.project;
        let children = children_shown(p, id);
        let is_container = kind.is_container();
        let folds = folds(p, id);
        let title: SharedString = p.display_title(id).into();
        let collapsed = self.collapsed.contains(&id);
        let selected = self.selection() == Some(id);
        let theme = cx.theme();
        let dim = self.space == Space::Manuscript && !p.is_in_book(id);
        let renaming = self.rename.as_ref().filter(|r| r.id == id).map(|r| r.input.clone());
        let renaming_none = renaming.is_none();
        let menu_project = self.project.clone();
        let menu_this = self.weak.clone();
        let menu_kinds = new_kinds(self.space);

        let chevron = if folds {
            div()
                .id(ElementId::Name(format!("chev-{id}").into()))
                .w(px(14.))
                .flex_shrink_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .cursor_pointer()
                .child(if collapsed { "▸" } else { "▾" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_folded(id, cx);
                    cx.stop_propagation();
                }))
                .into_any_element()
        } else {
            div()
                .w(px(14.))
                .flex_shrink_0()
                .when(kind == NodeKind::Entity, |d| {
                    let icon = icons::for_type(describe::template(&node).id);
                    d.child(Icon::new(icon).xsmall().text_color(theme.muted_foreground))
                })
                .into_any_element()
        };

        let label: AnyElement = match renaming {
            Some(input) => Input::new(&input).xsmall().into_any_element(),
            None => div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .when(is_container, |d| d.font_semibold())
                .when(dim, |d| d.text_color(theme.muted_foreground).italic())
                .child(title.clone())
                .into_any_element(),
        };

        // Containers show how much they hold, so a folded chapter is not a mystery.
        let count: Option<AnyElement> = (!children.is_empty()).then(|| {
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(children.len().to_string())
                .into_any_element()
        });

        let hint = self.drop_hint.filter(|h| h.0 == id).map(|h| h.1);
        let start = (renaming_none && !in_trash && !self.project.read_only() && needs_a_scene(p, id)).then(|| {
            div()
                .id(ElementId::Name(format!("start-{id}").into()))
                .flex_shrink_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .hover(|s| s.underline())
                .child(new_label(p, id, NodeKind::Scene))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.create(id, NodeKind::Scene, window, cx);
                }))
        });
        let marker = |top: bool| {
            div()
                .absolute()
                .left(px(6. + 14. * depth as f32))
                .right_0()
                .h(px(2.))
                .bg(theme.primary)
                .when(top, |d| d.top_0())
                .when(!top, |d| d.bottom_0())
        };

        let row = h_flex()
            .id(ElementId::Name(format!("node-{id}").into()))
            .relative()
            .w_full()
            .items_center()
            .gap_1()
            .pl(px(6. + 14. * depth as f32))
            .pr_2()
            .py_0p5()
            .rounded_sm()
            .text_sm()
            .text_color(theme.foreground)
            .cursor_pointer()
            .when(selected, |d| d.bg(theme.accent))
            .when(!selected, |d| d.hover(|s| s.bg(theme.secondary)))
            .when(hint == Some(DropZone::Into), |d| d.bg(theme.primary.opacity(0.18)))
            .child(chevron)
            .child(label)
            .children(count)
            .children(start)
            .children(hint.filter(|h| *h == DropZone::Before).map(|_| marker(true)))
            .children(hint.filter(|h| *h == DropZone::After).map(|_| marker(false)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.rename.as_ref().map(|r| r.id) == Some(id) {
                    return;
                }
                this.activate(id, cx);
            }))
            .when(!in_trash && renaming_none && !self.project.read_only(), |d| {
                d.on_drag(
                    DragNode {
                        id,
                        title: title.clone(),
                    },
                    |drag, _, _, cx| cx.new(|_| drag.clone()),
                )
                .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DragNode>, _, cx| {
                    this.drag_over_row(id, is_container, ev, cx)
                }))
                .on_drop(cx.listener(move |this, drag: &DragNode, _, cx| {
                    let zone = this
                        .drop_hint
                        .filter(|h| h.0 == id)
                        .map(|h| h.1)
                        .unwrap_or(DropZone::After);
                    this.drop_node(drag.id, id, zone, cx);
                }))
            })
            .context_menu(move |menu, _, _| {
                Self::node_menu(&menu_project, menu_this.clone(), menu_kinds, id, in_trash, menu)
            });
        out.push(row.into_any_element());

        if !collapsed {
            for child in children {
                out.extend(self.render_node(child, depth + 1, in_trash, cx));
            }
        }
        out
    }
}

super::impl_panel_boilerplate!(SidebarPanel, "Sidebar", closable = false);

impl Panel for SidebarPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        if self.settings.is_some() {
            return Some("Settings".into());
        }
        Some(self.space.label().into())
    }

    /// The panel draws its own header, so the extra gap the tab group adds
    /// under the tab bar once a second tab opens would only shift the layout.
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<SidebarEvent> for SidebarPanel {}

impl Render for SidebarPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(settings) = self.settings.as_ref().map(|(s, _)| s.clone()) {
            return self.render_settings_nav(&settings, cx).into_any_element();
        }
        if self.drop_hint.is_some() && !cx.has_active_drag() {
            self.drop_hint = None;
        }
        self.scroll_to_waiting();
        let root = self.project.project.root(self.space);
        let trash = self.project.project.trash(self.space);
        let leaf = new_kinds(self.space)[0];
        let read_only = self.project.read_only();
        let items: Vec<AnyElement> = self
            .project
            .project
            .children(root)
            .into_iter()
            .flat_map(|c| self.render_node(c, 0, false, cx))
            .collect();
        let trashed = self.project.project.children(trash);
        let muted = cx.theme().muted_foreground;

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .px_2()
            .py_1()
            .child(super::heading(self.space.label(), cx))
            .when(!read_only, |d| {
                d.child(
                    h_flex()
                        .gap_0p5()
                        .child(if self.space == Space::Manuscript {
                            let this = self.weak.clone();
                            Button::new("new-in-book")
                                .ghost()
                                .xsmall()
                                .label("+")
                                .tooltip("New chapter, scene or act…")
                                .dropdown_menu(move |menu, _, _| Self::new_menu(&this, menu))
                                .into_any_element()
                        } else if self.space == Space::World {
                            let this = self.weak.clone();
                            Button::new("new-of-type")
                                .ghost()
                                .xsmall()
                                .label("+")
                                .tooltip("New character, place or object…")
                                .dropdown_menu(move |menu, _, _| Self::type_menu(&this, menu))
                                .into_any_element()
                        } else {
                            Button::new("new-leaf")
                                .ghost()
                                .xsmall()
                                .label("+")
                                .tooltip(leaf.default_title())
                                .on_click(cx.listener(|this, _, window, cx| this.new_leaf(window, cx)))
                                .into_any_element()
                        })
                        .when(self.space != Space::Manuscript, |d| {
                            d.child(
                                Button::new("new-folder")
                                    .ghost()
                                    .xsmall()
                                    .label("▣")
                                    .tooltip(NodeKind::Folder.default_title())
                                    .on_click(cx.listener(|this, _, window, cx| this.new_folder(window, cx))),
                            )
                        }),
                )
            });

        let searching = !self.query.is_empty();
        let filtering = self.mention_filter.is_some();
        let filter_chip = self.mention_filter.as_ref().map(|(_, title)| {
            h_flex()
                .w_full()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(cx.theme().secondary)
                .text_xs()
                .child(div().text_color(muted).child("Mentions"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .font_semibold()
                        .child(title.clone()),
                )
                .child(
                    Button::new("filter-clear")
                        .ghost()
                        .xsmall()
                        .label("×")
                        .tooltip("Show the whole book again")
                        .on_click(cx.listener(|this, _, _, cx| this.set_mention_filter(None, cx))),
                )
        });
        let trash_section = (!searching && !filtering && !trashed.is_empty()).then(|| {
            let show = self.show_trash;
            let mut section = v_flex().w_full().mt_2().child(
                div()
                    .id("trash-toggle")
                    .px_2()
                    .py_0p5()
                    .text_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .child(format!("{} TRASH ({})", if show { "▾" } else { "▸" }, trashed.len()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_trash = !this.show_trash;
                        cx.notify();
                    })),
            );
            if show {
                let items: Vec<AnyElement> = trashed
                    .into_iter()
                    .flat_map(|c| self.render_node(c, 0, true, cx))
                    .collect();
                section = section.children(items);
            }
            section
        });

        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context(SIDEBAR_CONTEXT)
            .on_action(cx.listener(Self::on_up))
            .on_action(cx.listener(Self::on_down))
            .on_action(cx.listener(Self::on_left))
            .on_action(cx.listener(Self::on_right))
            .on_action(cx.listener(Self::on_activate))
            .on_action(cx.listener(Self::on_back))
            .on_action(cx.listener(Self::on_rename))
            .on_action(cx.listener(Self::on_trash))
            .p_1()
            .child(header)
            .child(
                div()
                    .px_1()
                    .pb_1()
                    .when(!filtering, |d| d.child(Input::new(&self.search).small()))
                    .children(filter_chip),
            )
            .child(
                div()
                    .id("tree-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .when(searching && !filtering, |d| d.children(self.render_search_results(cx)))
                    .when(!searching && items.is_empty(), |d| {
                        if let Some((_, name)) = &self.mention_filter {
                            return d.child(
                                div()
                                    .p_3()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(format!("Nothing in the book mentions {name} yet.")),
                            );
                        }
                        let (hint, action) = match self.space {
                            Space::Manuscript => ("Chapters and scenes will line up here.", "New chapter"),
                            Space::World => ("No people, places or things yet.", "Add a character"),
                            Space::Notes => ("No notes yet.", "New note"),
                        };
                        d.child(
                            v_flex()
                                .p_3()
                                .gap_2()
                                .items_start()
                                .child(div().text_sm().text_color(muted).child(hint))
                                .when(!read_only, |d| {
                                    d.child(Button::new("empty-create").outline().small().label(action).on_click(
                                        cx.listener(move |this, _, window, cx| this.create(root, leaf, window, cx)),
                                    ))
                                }),
                        )
                    })
                    .when(!searching || filtering, |d| d.children(items))
                    .children(trash_section)
                    .when(!searching && !read_only, |d| {
                        d.child(
                            // Dropping below the last row appends to the space root.
                            div()
                                .id("tree-tail")
                                .w_full()
                                .flex_1()
                                .min_h(px(32.))
                                .drag_over::<DragNode>(|style, _, _, cx| {
                                    style.border_t_2().border_color(cx.theme().primary)
                                })
                                .on_drop(cx.listener(|this, drag: &DragNode, _, cx| this.drop_at_end(drag.id, cx))),
                        )
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        after_naming, can_drop_into, creation_anchor, delete_warning, drawn_rows, folds, make, new_kinds, new_label,
        new_title, place, templates, title_to_save, unfold_to, unfolded_rows, AfterNaming, HashSet, Naming, NodeKind,
        Place, Project, Space, TreeID,
    };

    #[test]
    fn only_a_new_item_opens_once_it_is_named() {
        assert_eq!(after_naming(Naming::New, true, true), AfterNaming::Open);
        assert_eq!(after_naming(Naming::New, true, false), AfterNaming::Open);
        assert_eq!(after_naming(Naming::New, false, true), AfterNaming::FocusTree);
        assert_eq!(after_naming(Naming::Old, true, true), AfterNaming::FocusTree);
        assert_eq!(after_naming(Naming::Old, true, false), AfterNaming::Stay);
    }

    #[test]
    fn naming_a_new_page_goes_on_to_its_text_unless_the_writer_clicked_elsewhere() {
        assert_eq!(after_naming(Naming::NewAndOpen, true, true), AfterNaming::Open);
        assert_eq!(after_naming(Naming::NewAndOpen, true, false), AfterNaming::Stay);
    }

    fn page(p: &Project, title: &str) -> (TreeID, TreeID) {
        let chapter = p.create_chapter(p.root(Space::Manuscript)).unwrap();
        p.node(chapter).unwrap().set_title(title).unwrap();
        (chapter, p.page_scene(chapter).unwrap())
    }

    #[test]
    fn the_new_menu_starts_with_a_chapter() {
        assert_eq!(
            new_kinds(Space::Manuscript),
            [NodeKind::Chapter, NodeKind::Scene, NodeKind::Act]
        );
        assert_eq!(new_kinds(Space::World)[0], NodeKind::Entity);
        assert_eq!(new_kinds(Space::Notes)[0], NodeKind::Note);
    }

    #[test]
    fn a_page_is_one_row_until_it_gains_a_scene() {
        let p = Project::new_in_memory("t").unwrap();
        let root = p.root(Space::Manuscript);
        let (chapter, first) = page(&p, "Dawn");
        let rows = || {
            let mut out = Vec::new();
            unfolded_rows(&p, root, &HashSet::new(), &mut out);
            out
        };
        assert_eq!(rows(), [chapter]);
        assert!(!folds(&p, chapter));

        let second = make(&p, place(&p, chapter, NodeKind::Scene), NodeKind::Scene).unwrap();
        assert_eq!(rows(), [chapter, first, second]);
        assert!(folds(&p, chapter));
        let middle = make(&p, place(&p, first, NodeKind::Scene), NodeKind::Scene).unwrap();
        assert_eq!(rows(), [chapter, first, middle, second]);

        p.trash_node(middle).unwrap();
        p.trash_node(first).unwrap();
        assert_eq!(rows(), [chapter]);
        assert_eq!(p.text_node(chapter), Some(second));
    }

    #[test]
    fn the_scene_command_says_what_it_does_to_a_chapter() {
        let p = Project::new_in_memory("t").unwrap();
        let empty = p
            .create_node(p.root(Space::Manuscript), NodeKind::Chapter, "One")
            .unwrap();
        assert_eq!(new_label(&p, empty, NodeKind::Scene), "Start writing");
        assert_eq!(new_label(&p, empty, NodeKind::Chapter), "New chapter");
        let scene = make(&p, place(&p, empty, NodeKind::Scene), NodeKind::Scene).unwrap();
        assert_eq!(p.page_scene(empty), Some(scene));
        assert_eq!(new_label(&p, empty, NodeKind::Scene), "Add scene");
        p.add_scene(empty).unwrap();
        assert_eq!(new_label(&p, scene, NodeKind::Scene), "New scene");
    }

    #[test]
    fn only_a_numbered_scene_can_lose_its_name() {
        let p = Project::new_in_memory("t").unwrap();
        let (chapter, first) = page(&p, "Dawn");
        p.add_scene(chapter).unwrap();
        assert_eq!(title_to_save(&p, chapter, "  "), None);
        assert_eq!(title_to_save(&p, chapter, "Dawn"), None);
        assert_eq!(title_to_save(&p, chapter, " Dusk "), Some("Dusk".into()));
        assert_eq!(title_to_save(&p, first, ""), None, "nothing typed, nothing saved");
        p.node(first).unwrap().set_title("The boat").unwrap();
        assert_eq!(title_to_save(&p, first, ""), Some(String::new()));

        let loose = p.add_scene(p.root(Space::Manuscript)).unwrap();
        p.node(loose).unwrap().set_title("Prologue").unwrap();
        assert_eq!(title_to_save(&p, loose, ""), None);
    }

    #[test]
    fn only_a_scene_can_be_dropped_into_a_page() {
        let p = Project::new_in_memory("t").unwrap();
        let (dawn, _) = page(&p, "Dawn");
        let (dusk, _) = page(&p, "Dusk");
        let loose = p.add_scene(p.root(Space::Manuscript)).unwrap();
        assert!(!can_drop_into(&p, dusk, dawn));
        assert!(can_drop_into(&p, loose, dawn));
        p.move_into(loose, dawn).unwrap();
        assert_eq!(p.display_title(loose), "Scene 2");
    }

    #[test]
    fn new_items_go_beside_a_live_selection_in_the_visible_space() {
        let p = Project::new_in_memory("t").unwrap();
        let root = p.root(Space::Manuscript);
        let chapter = p.create_node(root, NodeKind::Chapter, "One").unwrap();
        let scene = p.create_node(chapter, NodeKind::Scene, "Dawn").unwrap();
        let anchor = |selected, space| creation_anchor(&p, selected, space);

        assert_eq!(anchor(Some(scene), Space::Manuscript), scene);
        assert_eq!(anchor(None, Space::Manuscript), root);
        assert_eq!(anchor(Some(scene), Space::Notes), p.root(Space::Notes));

        p.trash_node(chapter).unwrap();
        assert_eq!(anchor(Some(chapter), Space::Manuscript), root);
        assert_eq!(anchor(Some(scene), Space::Manuscript), root);

        p.delete_node(chapter).unwrap();
        assert_eq!(anchor(Some(chapter), Space::Manuscript), root);
        assert_eq!(anchor(Some(scene), Space::Manuscript), root);
    }

    #[test]
    fn a_new_chapter_follows_the_chapter_it_was_made_from() {
        let p = Project::new_in_memory("t").unwrap();
        let root = p.root(Space::Manuscript);
        let chapter = p.create_node(root, NodeKind::Chapter, "One").unwrap();
        let scene = p.create_node(chapter, NodeKind::Scene, "Dawn").unwrap();
        let loose = p.create_node(root, NodeKind::Scene, "Prologue").unwrap();
        let act = p.create_node(root, NodeKind::Act, "Part One").unwrap();

        assert_eq!(place(&p, chapter, NodeKind::Chapter), Place::After(chapter));
        assert_eq!(place(&p, scene, NodeKind::Chapter), Place::After(chapter));
        assert_eq!(place(&p, loose, NodeKind::Chapter), Place::After(loose));
        assert_eq!(place(&p, act, NodeKind::Chapter), Place::Inside(act));
        assert_eq!(place(&p, root, NodeKind::Chapter), Place::Inside(root));
        assert_eq!(place(&p, scene, NodeKind::Act), Place::After(chapter));
        assert_eq!(place(&p, act, NodeKind::Act), Place::After(act));
        assert_eq!(place(&p, root, NodeKind::Act), Place::Inside(root));
        assert_eq!(place(&p, chapter, NodeKind::Scene), Place::Inside(chapter));
        assert_eq!(place(&p, scene, NodeKind::Scene), Place::After(scene));

        let folder = p.create_node(p.root(Space::World), NodeKind::Folder, "People").unwrap();
        assert_eq!(place(&p, folder, NodeKind::Folder), Place::Inside(folder));
    }

    #[test]
    fn showing_an_item_unfolds_only_what_it_sits_in() {
        let p = Project::new_in_memory("t").unwrap();
        let root = p.root(Space::Manuscript);
        let one = p.create_node(root, NodeKind::Chapter, "One").unwrap();
        let dawn = p.create_node(one, NodeKind::Scene, "Dawn").unwrap();
        let two = p.create_node(root, NodeKind::Chapter, "Two").unwrap();
        let dusk = p.create_node(two, NodeKind::Scene, "Dusk").unwrap();
        let rows = |collapsed: &HashSet<_>| {
            let mut out = Vec::new();
            unfolded_rows(&p, root, collapsed, &mut out);
            out
        };

        let mut collapsed = HashSet::from([one, two]);
        assert_eq!(rows(&collapsed), [one, two]);
        assert!(unfold_to(&p, dusk, &mut collapsed));
        assert_eq!(rows(&collapsed), [one, two, dusk]);
        assert!(!unfold_to(&p, dusk, &mut collapsed));

        collapsed.clear();
        assert_eq!(rows(&collapsed), [one, dawn, two, dusk]);
    }

    #[test]
    fn keys_reach_only_the_rows_on_show() {
        let p = Project::new_in_memory("t").unwrap();
        let add = |parent, kind, title| p.create_node(parent, kind, title).unwrap();
        let root = p.root(Space::Manuscript);
        let one = add(root, NodeKind::Chapter, "One");
        let dawn = add(one, NodeKind::Scene, "Dawn");
        let dusk = add(one, NodeKind::Scene, "Dusk");
        let old = add(root, NodeKind::Scene, "Old");
        p.trash_node(old).unwrap();

        let mut collapsed = HashSet::new();
        let mentions = HashSet::from([root, one, dusk]);
        let rows = |collapsed: &HashSet<_>, searching, filter: bool, trash| {
            let mentions = filter.then_some(&mentions);
            drawn_rows(&p, Space::Manuscript, collapsed, searching, mentions, trash)
        };
        assert_eq!(rows(&collapsed, false, false, false), [one, dawn, dusk]);
        assert_eq!(rows(&collapsed, false, false, true), [one, dawn, dusk, old]);
        assert!(
            rows(&collapsed, true, false, true).is_empty(),
            "search results replace the tree"
        );
        assert_eq!(
            rows(&collapsed, false, true, true),
            [one, dusk],
            "a filter hides the trash"
        );
        assert_eq!(rows(&collapsed, true, true, true), [one, dusk]);
        collapsed.insert(one);
        assert_eq!(rows(&collapsed, false, true, false), [one]);
    }

    #[test]
    fn new_things_in_world_are_named_after_their_type() {
        assert_eq!(
            templates::ALL.map(new_title),
            [
                "New character",
                "New place",
                "New culture",
                "New system",
                "New object",
                "New item"
            ]
        );
    }

    #[test]
    fn deleting_names_the_item_and_counts_what_goes_with_it() {
        let p = Project::new_in_memory("t").unwrap();
        let chapter = p
            .create_node(p.root(Space::Manuscript), NodeKind::Chapter, "One")
            .unwrap();
        let detail = || delete_warning(&p, chapter).unwrap().1;
        assert_eq!(delete_warning(&p, chapter).unwrap().0, "Delete “One” permanently?");
        assert_eq!(detail(), "You can't undo this.");
        p.create_node(chapter, NodeKind::Scene, "Dawn").unwrap();
        assert_eq!(detail(), "The 1 item inside it goes too. You can't undo this.");
        p.create_node(chapter, NodeKind::Scene, "Dusk").unwrap();
        p.trash_node(chapter).unwrap();
        assert_eq!(detail(), "The 2 items inside it go too. You can't undo this.");

        let (page, _) = page(&p, "Dusk");
        assert_eq!(delete_warning(&p, page).unwrap().1, "You can't undo this.");
    }
}
