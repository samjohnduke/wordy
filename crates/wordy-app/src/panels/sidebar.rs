//! The space sidebar: tree of nodes for the current space, with creation,
//! rename, drag-and-drop reorder, duplicate, status, compile toggle, and trash.

use std::collections::HashSet;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::Panel;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::templates::{self, Template};
use wordy_doc::{NodeKind, Project, Space, Status, TreeID};

use crate::app::{
    SharedProject, SidebarActivate, SidebarBack, SidebarDown, SidebarLeft, SidebarRename, SidebarRight, SidebarTrash,
    SidebarUp, SIDEBAR_CONTEXT,
};
use crate::panels::settings::{Section, SettingsPanel};
use crate::{describe, icons};

pub enum SidebarEvent {
    /// Open a node with a body in an editor tab.
    Open(TreeID),
    /// Titles, order, or metadata changed.
    Changed,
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
/// made from a chapter, or from a scene in it, follows that chapter.
fn place(project: &Project, anchor: TreeID, kind: NodeKind) -> Place {
    if kind == NodeKind::Chapter {
        let mut at = Some(anchor);
        while let Some(node) = at.and_then(|id| project.node(id).ok()) {
            if node.kind() == NodeKind::Chapter {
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

/// The rows under `parent`, top to bottom, leaving out what is folded away.
fn unfolded_rows(project: &Project, parent: TreeID, collapsed: &HashSet<TreeID>, out: &mut Vec<TreeID>) {
    for child in project.children(parent) {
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
    let title = project.node(id).ok()?.title();
    let mut inside = 0;
    project.walk(id, &mut |_, _| inside += 1);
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

fn after_naming(created: bool, has_body: bool, still_focused: bool) -> AfterNaming {
    if created && has_body {
        AfterNaming::Open
    } else if still_focused {
        AfterNaming::FocusTree
    } else {
        AfterNaming::Stay
    }
}

struct Rename {
    id: TreeID,
    /// Naming a new item rather than renaming an old one.
    created: bool,
    input: Entity<InputState>,
    _sub: Subscription,
}

pub struct SidebarPanel {
    project: SharedProject,
    space: Space,
    selected: Option<TreeID>,
    collapsed: HashSet<TreeID>,
    rename: Option<Rename>,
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
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the project, or #tag"));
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

    /// `#tag` queries list every node carrying that tag.
    fn render_tag_results(&self, tag: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let ids = self.project.nodes_with_tag(tag);
        if ids.is_empty() {
            return vec![div()
                .p_2()
                .text_sm()
                .text_color(muted)
                .child(format!("Nothing tagged #{tag}."))
                .into_any_element()];
        }
        ids.into_iter()
            .filter_map(|id| self.project.project.node(id).ok())
            .enumerate()
            .map(|(ix, node)| {
                let id = node.id;
                let tags = node
                    .tags()
                    .iter()
                    .map(|t| format!("#{t}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                v_flex()
                    .id(ElementId::Name(format!("tag-hit-{ix}").into()))
                    .w_full()
                    .px_2()
                    .py_1()
                    .gap_0()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().secondary))
                    .child(div().text_sm().font_semibold().child(node.title()))
                    .child(div().text_xs().text_color(muted).child(tags))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_result(id, cx)))
                    .into_any_element()
            })
            .collect()
    }

    fn render_search_results(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(tag) = self.query.strip_prefix('#') {
            return self.render_tag_results(&tag.trim().to_lowercase(), cx);
        }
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

    /// Select `id` and scroll to it, leaving folded items folded.
    pub fn select(&mut self, id: Option<TreeID>, cx: &mut Context<Self>) {
        self.selected = id;
        self.scroll_to = id;
        cx.notify();
    }

    /// The open item is now `id`. A row clicked here is already selected, so
    /// the list only moves when the change came from elsewhere.
    pub fn follow(&mut self, id: TreeID, cx: &mut Context<Self>) {
        let hold_still = std::mem::take(&mut self.hold_still);
        if self.selected == Some(id) {
            return;
        }
        if hold_still {
            self.selected = Some(id);
            cx.notify();
        } else {
            self.reveal(id, cx);
        }
    }

    pub fn hold_still(&mut self) {
        self.hold_still = true;
    }

    /// Select `id`, unfold it and every ancestor so the row and its children
    /// show, and scroll to it.
    pub fn reveal(&mut self, id: TreeID, cx: &mut Context<Self>) {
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
        self.selected.filter(|id| self.visible_rows().contains(id))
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
        let ix = self.selected.and_then(|s| rows.iter().position(|r| *r == s));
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
        if node.kind().is_container() && !self.collapsed.contains(&id) && !p.children(id).is_empty() {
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
        let Ok(node) = p.node(id) else { return };
        if !node.kind().is_container() {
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
        let Ok(node) = self.project.project.node(id) else {
            return;
        };
        if node.kind().is_container() {
            self.toggle_folded(id, cx);
        } else {
            self.activate(id, cx);
        }
    }

    fn on_back(&mut self, _: &SidebarBack, window: &mut Window, cx: &mut Context<Self>) {
        if self.rename.is_some() {
            cx.propagate();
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
            self.begin_rename(id, false, window, cx);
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

    /// The kinds a user may create in this space: (leaf, container).
    fn kinds(&self) -> (NodeKind, NodeKind) {
        match self.space {
            Space::Manuscript => (NodeKind::Scene, NodeKind::Chapter),
            Space::World => (NodeKind::Entity, NodeKind::Folder),
            Space::Notes => (NodeKind::Note, NodeKind::Folder),
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.project.project.commit_meta();
        cx.emit(SidebarEvent::Changed);
        cx.notify();
    }

    /// Create the space's leaf kind next to the selection (or at the root).
    pub fn new_leaf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let (leaf, _) = self.kinds();
        let anchor = creation_anchor(&self.project.project, self.selected, self.space);
        self.create(anchor, leaf, window, cx);
    }

    /// The header's button: a chapter goes by the selection, a folder at the
    /// top level.
    fn new_container(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (_, container) = self.kinds();
        let project = &self.project.project;
        let anchor = match container {
            NodeKind::Chapter => creation_anchor(project, self.selected, self.space),
            _ => project.root(self.space),
        };
        self.create(anchor, container, window, cx);
    }

    /// Create something of this type in World, beside the selection.
    fn new_of_type(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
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
        self.begin_rename(id, true, window, cx);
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

    /// Create `kind` at `anchor` (see `place`) and start naming it.
    fn create(&mut self, anchor: TreeID, kind: NodeKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.finish_rename(true, cx);
        let p = &self.project.project;
        let result = match place(p, anchor, kind) {
            Place::Inside(parent) => p.create_node(parent, kind, kind.default_title()),
            Place::After(sibling) => p.create_node_after(sibling, kind, kind.default_title()),
        };
        match result {
            Ok(id) => {
                self.changed(cx);
                if self.settings.is_some() && kind.has_body() {
                    // The Settings sections are in the tree's place, so there is no row to name it in.
                    cx.emit(SidebarEvent::Open(id));
                    return;
                }
                self.set_mention_filter(None, cx);
                self.clear_search(window, cx);
                self.reveal(id, cx);
                // Name it first; committing the name opens it (see `commit_rename`).
                self.begin_rename(id, true, window, cx);
            }
            Err(e) => tracing::error!("create node: {e:#}"),
        }
    }

    fn begin_rename(&mut self, id: TreeID, created: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let Ok(node) = self.project.project.node(id) else {
            return;
        };
        let title = node.title();
        if self.rename.as_ref().is_some_and(|r| r.id != id) {
            self.finish_rename(true, cx);
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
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
            created,
            input,
            _sub: sub,
        });
        cx.notify();
    }

    pub fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.rename.as_ref() else {
            return;
        };
        let (id, created) = (rename.id, rename.created);
        let naming = rename.input.read(cx).focus_handle(cx).is_focused(window);
        if !self.finish_rename(true, cx) {
            return;
        }
        let has_body = self.project.project.node(id).is_ok_and(|n| n.kind().has_body());
        match after_naming(created, has_body, naming) {
            AfterNaming::Open => cx.emit(SidebarEvent::Open(id)),
            AfterNaming::FocusTree => window.focus(&self.focus, cx),
            AfterNaming::Stay => {}
        }
    }

    /// Keep the name being typed, if any, without going anywhere. `announce`
    /// has the workspace offer to update what used the old one.
    pub fn finish_rename(&mut self, announce: bool, cx: &mut Context<Self>) -> bool {
        let Some(rename) = self.rename.take() else {
            return false;
        };
        if self.project.read_only() {
            cx.notify();
            return false;
        }
        let value = rename.input.read(cx).value().trim().to_string();
        if !value.is_empty() {
            if let Ok(node) = self.project.project.node(rename.id) {
                let from = node.title();
                if from != value {
                    if let Err(e) = node.set_title(&value) {
                        tracing::error!("rename: {e:#}");
                    } else if announce {
                        cx.emit(SidebarEvent::Renamed {
                            id: rename.id,
                            from,
                            to: value.clone(),
                        });
                    }
                }
            }
        }
        self.changed(cx);
        true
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
        let result = if delta < 0 {
            if ix == 0 {
                return;
            }
            p.move_before(id, siblings[ix - 1])
        } else {
            if ix + 1 >= siblings.len() {
                return;
            }
            p.move_after(id, siblings[ix + 1])
        };
        if let Err(e) = result {
            tracing::error!("move: {e:#}");
        }
        self.changed(cx);
    }

    fn duplicate(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        match self.project.project.duplicate_node(id) {
            Ok(new_id) => self.selected = Some(new_id),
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
        let result = match zone {
            DropZone::Before => p.move_before(dragged, target),
            DropZone::After => p.move_after(dragged, target),
            DropZone::Into => p.move_into(dragged, target),
        };
        if let Err(e) = result {
            tracing::error!("drop: {e:#}");
        }
        if zone == DropZone::Into && self.collapsed.remove(&target) {
            cx.emit(SidebarEvent::LayoutChanged);
        }
        self.selected = Some(dragged);
        self.changed(cx);
    }

    /// Drop on the empty space under the tree: append to the space root.
    fn drop_at_end(&mut self, dragged: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.drop_hint = None;
        let root = self.project.project.root(self.space);
        if let Err(e) = self.project.project.move_into(dragged, root) {
            tracing::error!("drop: {e:#}");
        }
        self.selected = Some(dragged);
        self.changed(cx);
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
        let zone = if is_container {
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
        if let Err(e) = self.project.project.trash_node(id) {
            tracing::error!("trash: {e:#}");
        }
        if self.selected == Some(id) {
            self.selected = None;
        }
        cx.emit(SidebarEvent::Removed(id));
        self.changed(cx);
    }

    fn restore(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Err(e) = self.project.project.restore_node(id) {
            tracing::error!("restore: {e:#}");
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

    fn set_status(&mut self, id: TreeID, status: Status, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Ok(node) = self.project.project.node(id) {
            if let Err(e) = node.set_status(status) {
                tracing::error!("status: {e:#}");
            }
        }
        self.changed(cx);
    }

    fn toggle_compile(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Ok(node) = self.project.project.node(id) {
            if let Err(e) = node.set_include_in_compile(!node.include_in_compile()) {
                tracing::error!("compile toggle: {e:#}");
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
        if let Ok(node) = self.project.project.node(id) {
            if node.kind().has_body() {
                cx.emit(SidebarEvent::Open(id));
            }
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn node_menu(
        project: &SharedProject,
        this: WeakEntity<Self>,
        (leaf, container): (NodeKind, NodeKind),
        id: TreeID,
        in_trash: bool,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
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

        let mut menu = menu
            .item(PopupMenuItem::new(leaf.default_title()).on_click({
                let this = this.clone();
                move |_, window, cx| {
                    this.update(cx, |s, cx| s.create(id, leaf, window, cx))
                        .ok()
                        .unwrap_or(())
                }
            }))
            .item(PopupMenuItem::new(container.default_title()).on_click({
                let this = this.clone();
                move |_, window, cx| {
                    this.update(cx, |s, cx| s.create(id, container, window, cx))
                        .ok()
                        .unwrap_or(())
                }
            }))
            .separator()
            .item(PopupMenuItem::new("Rename").on_click({
                let this = this.clone();
                move |_, window, cx| {
                    this.update(cx, |s, cx| s.begin_rename(id, false, window, cx))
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

        if kind == NodeKind::Scene {
            let current = node.status();
            let include = node.include_in_compile();
            menu = menu.separator().submenu("Status", window, cx, {
                let this = this.clone();
                move |menu, _, _| {
                    let mut menu = menu;
                    for st in Status::ALL {
                        let this = this.clone();
                        menu = menu.item(PopupMenuItem::new(st.label()).checked(st == current).on_click(
                            move |_, _, cx| this.update(cx, |s, cx| s.set_status(id, st, cx)).ok().unwrap_or(()),
                        ));
                    }
                    menu
                }
            });
            menu = menu.item(PopupMenuItem::new("Include in the book").checked(include).on_click({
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
        let children = self.project.project.children(id);
        let is_container = kind.is_container();
        let collapsed = self.collapsed.contains(&id);
        let selected = self.selected == Some(id);
        let theme = cx.theme();
        let dim = kind == NodeKind::Scene && !node.include_in_compile();
        let renaming = self.rename.as_ref().filter(|r| r.id == id).map(|r| r.input.clone());
        let renaming_none = renaming.is_none();
        let menu_project = self.project.clone();
        let menu_this = self.weak.clone();
        let menu_kinds = self.kinds();

        let chevron = if is_container {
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
                .child(node.title())
                .into_any_element(),
        };

        // Containers show how much they hold, so a folded chapter is not a mystery.
        let count: Option<AnyElement> = (is_container && !children.is_empty()).then(|| {
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(children.len().to_string())
                .into_any_element()
        });

        let status: Option<AnyElement> = (kind == NodeKind::Scene).then(|| {
            let status = node.status();
            let color = theme.muted_foreground;
            let dot = |size: f32| div().size(px(size)).rounded_full();
            let ring = || {
                h_flex()
                    .justify_center()
                    .size(px(9.))
                    .rounded_full()
                    .border_1()
                    .border_color(color)
            };
            let mark = match status_mark(status) {
                StatusMark::Ring => ring().into_any_element(),
                StatusMark::DottedRing => ring().child(dot(4.).bg(color)).into_any_element(),
                StatusMark::Disc => dot(9.).bg(color).into_any_element(),
                StatusMark::Check => Icon::new(IconName::Check).xsmall().text_color(color).into_any_element(),
            };
            h_flex()
                .id(ElementId::Name(format!("status-{id}").into()))
                .size(px(14.))
                .justify_center()
                .flex_shrink_0()
                .tooltip(move |window, cx| Tooltip::new(status.label()).build(window, cx))
                .child(mark)
                .into_any_element()
        });

        let hint = self.drop_hint.filter(|h| h.0 == id).map(|h| h.1);
        let title: SharedString = node.title().into();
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
            .children(status)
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
            .context_menu(move |menu, window, cx| {
                Self::node_menu(
                    &menu_project,
                    menu_this.clone(),
                    menu_kinds,
                    id,
                    in_trash,
                    menu,
                    window,
                    cx,
                )
            });
        out.push(row.into_any_element());

        if is_container && !collapsed {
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
        let (leaf, container) = self.kinds();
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
                        .child(if self.space == Space::World {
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
                        .child(
                            Button::new("new-container")
                                .ghost()
                                .xsmall()
                                .label("▣")
                                .tooltip(container.default_title())
                                .on_click(cx.listener(|this, _, window, cx| this.new_container(window, cx))),
                        ),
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
                        .tooltip("Show every scene again")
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
                                    .child(format!("No scene mentions {name} yet.")),
                            );
                        }
                        // The welcome page already offers the first chapter.
                        let (hint, action) = match self.space {
                            Space::Manuscript => ("Your chapters and scenes will be listed here.", None),
                            Space::World => ("No people, places or things yet.", Some("Add a character")),
                            Space::Notes => ("No notes yet.", Some("New note")),
                        };
                        d.child(
                            v_flex()
                                .p_3()
                                .gap_2()
                                .items_start()
                                .child(div().text_sm().text_color(muted).child(hint))
                                .when_some(action.filter(|_| !read_only), |d, action| {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StatusMark {
    Ring,
    DottedRing,
    Disc,
    Check,
}

/// Told apart by shape, since colours differ between themes and readers.
fn status_mark(status: Status) -> StatusMark {
    match status {
        Status::Idea => StatusMark::Ring,
        Status::Draft => StatusMark::DottedRing,
        Status::Revised => StatusMark::Disc,
        Status::Final => StatusMark::Check,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        after_naming, creation_anchor, delete_warning, drawn_rows, new_title, place, status_mark, templates, unfold_to,
        unfolded_rows, AfterNaming, HashSet, NodeKind, Place, Project, Space, Status,
    };

    #[test]
    fn every_scene_status_has_its_own_shape() {
        let shapes: HashSet<_> = Status::ALL.into_iter().map(status_mark).collect();
        assert_eq!(shapes.len(), Status::ALL.len());
    }

    #[test]
    fn only_a_new_item_opens_once_it_is_named() {
        assert_eq!(after_naming(true, true, true), AfterNaming::Open);
        assert_eq!(after_naming(true, true, false), AfterNaming::Open);
        assert_eq!(after_naming(true, false, true), AfterNaming::FocusTree);
        assert_eq!(after_naming(false, true, true), AfterNaming::FocusTree);
        assert_eq!(after_naming(false, true, false), AfterNaming::Stay);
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
    }
}
