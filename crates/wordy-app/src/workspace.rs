//! The main window: title bar, space rail, dock area, status bar.
//! Owns the open editor tabs, the autosave timer, focus mode, the quick-open
//! palette and keyboard navigation between tabs and documents.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::base::dock::PanelId;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{panel_handle, DockArea, DockEvent, DockLayout, DockPlacement, DockSkin, PanelStyle};
use gpui_kit::component::input::{self, Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Sizable as _, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::rc::Rc;
use wordy_doc::{storage, templates, NodeKind, Project, Rename, Space, TreeID, Version, BULK_ORIGIN};
use wordy_editor::SpellState;

use crate::app::{
    self, CloseQuickOpen, CloseTab, ExportBook, Find, FindNext, FindPrev, FocusSidebar, LeaveFocusMode, Minimize,
    NewItem, NewProject, NextDocument, NextTab, OpenProjectFolder, PrevDocument, PrevTab, QuickOpen, QuickOpenDown,
    QuickOpenUp, Replace, Save, SearchProject, SharedProject, ShowHome, ShowSettings, ShowShortcuts, SpaceManuscript,
    SpaceNotes, SpaceWorld, ToggleFocusMode, ToggleReference, ToggleSpellcheck, ToggleTheme, ToggleTypewriter, Zoom,
    QUICK_OPEN_CONTEXT,
};
use crate::arranging::{Arranging, Change, Step, Travelled, Way};
use crate::describe::{self, count};
use crate::keys::{shortcut, with_shortcut};
use crate::layout::{Layout, ScenePosition};
use crate::lock;
use crate::menus;
use crate::panels::editor::{EditorPanel, EditorPanelEvent};
use crate::panels::empty::{EmptyCenter, EmptyCenterEvent, Shown, WordyDockRenderer};
use crate::panels::home::{HomeEvent, HomePanel};
use crate::panels::reference::{ReferenceEvent, ReferencePanel};
use crate::panels::settings::{Section, SettingsEvent, SettingsPanel};
use crate::panels::sheet::SheetEvent;
use crate::panels::sidebar::{SidebarEvent, SidebarPanel};
use crate::panels::SHOW_IN_FILE_MANAGER;
use crate::prefs::Prefs;
use crate::projects::{self, KnownProject, Opened};
use crate::side_panels::{Open, Side, SidePanels, Widths};
use crate::sync::{SyncEvent, SyncManager};
use crate::unsaved;
use crate::updates;

const AUTOSAVE_DELAY: Duration = Duration::from_millis(1500);
/// Wait before trying again after a save that failed.
const SAVE_RETRY_DELAY: Duration = Duration::from_secs(10);
/// Layout changes (tabs, docks, collapse state) are written after this pause.
const LAYOUT_DELAY: Duration = Duration::from_millis(400);
/// A snapshot copy goes to `snapshots/` on the first save of a session and
/// then at most this often (Ctrl-S always writes one).
const BACKUP_INTERVAL: Duration = Duration::from_secs(30 * 60);
/// How long a message stays up, longer when it has something to press.
const MESSAGE_TIME: Duration = Duration::from_secs(4);
const OFFER_TIME: Duration = Duration::from_secs(8);
const RAIL_WIDTH: Pixels = px(56.);
/// Rows shown in the quick-open palette.
const QUICK_OPEN_LIMIT: usize = 12;
/// Commands mixed into a node search (a `>` prefix shows commands only).
const QUICK_OPEN_MIXED_ACTIONS: usize = 3;

/// What was just done, shown over the page for a few seconds.
struct Message {
    text: String,
    can_undo: bool,
    _gone: Task<()>,
}

/// The palette (Ctrl-P): a filter box over every node and every command.
struct QuickOpenState {
    input: Entity<InputState>,
    selected: usize,
    /// Other projects on this machine, read once when the palette opens:
    /// their names come from each project's JSON mirror, too slow per keystroke.
    projects: Vec<KnownProject>,
    _sub: Subscription,
}

/// One palette row.
enum QuickOpenHit {
    Node {
        id: TreeID,
        title: String,
        /// The other name that matched, when the title did not match as well.
        also_called: Option<String>,
        space: Space,
        has_body: bool,
    },
    Action {
        group: &'static str,
        label: &'static str,
        action: Box<dyn Action>,
    },
    /// Another project on this machine; chosen, it replaces this one.
    Project(KnownProject),
}

/// How well a title matches the palette query; higher sorts first.
pub(crate) fn match_rank(title: &str, query: &str, terms: &[&str]) -> Option<u8> {
    if terms.is_empty() {
        return Some(1);
    }
    let lower = title.to_lowercase();
    if lower.starts_with(terms[0]) && terms.iter().all(|t| lower.contains(t)) {
        return Some(3);
    }
    if terms.iter().all(|t| lower.contains(t)) {
        return Some(2);
    }
    // Fuzzy: the query's letters appear in order ("chp1" finds "Chapter 1").
    let mut chars = query.chars().filter(|c| !c.is_whitespace());
    let mut want = chars.next()?;
    for c in lower.chars() {
        if c == want {
            match chars.next() {
                Some(n) => want = n,
                None => return Some(1),
            }
        }
    }
    None
}

/// How well an item matches by its title or one of its other names, and which
/// other name it was. The title wins a tie; other names never match fuzzily.
fn best_name(
    title: &str,
    other_names: impl FnOnce() -> Vec<String>,
    query: &str,
    terms: &[&str],
) -> Option<(u8, Option<String>)> {
    let by_title = match_rank(title, query, terms);
    if terms.is_empty() || by_title == Some(3) {
        return by_title.map(|rank| (rank, None));
    }
    let mut best = by_title.map(|rank| (rank, None));
    for name in other_names() {
        if let Some(rank) = match_rank(&name, query, terms).filter(|r| *r > 1) {
            if best.as_ref().is_none_or(|(b, _)| rank > *b) {
                best = Some((rank, Some(name)));
            }
        }
    }
    best
}

/// Every command the palette offers. Editor commands only when a document is
/// open, and nothing that writes in a project shared to read.
fn palette_actions(has_editor: bool, read_only: bool) -> Vec<(&'static str, &'static str, Box<dyn Action>)> {
    let mut v: Vec<(&'static str, &'static str, Box<dyn Action>)> = vec![
        ("Go", "Home", Box::new(ShowHome)),
        ("Go", "Settings", Box::new(ShowSettings)),
        ("Go", "Manuscript", Box::new(SpaceManuscript)),
        ("Go", "World", Box::new(SpaceWorld)),
        ("Go", "Notes", Box::new(SpaceNotes)),
        ("Go", "Next tab", Box::new(NextTab)),
        ("Go", "Previous tab", Box::new(PrevTab)),
        ("Go", "Close tab", Box::new(CloseTab)),
        ("Go", "Next document", Box::new(NextDocument)),
        ("Go", "Previous document", Box::new(PrevDocument)),
        ("Go", "Focus the sidebar", Box::new(FocusSidebar)),
        ("View", "Show or hide the reference pane", Box::new(ToggleReference)),
        ("View", "Focus mode", Box::new(ToggleFocusMode)),
        ("View", "Typewriter scrolling", Box::new(ToggleTypewriter)),
        ("View", "Switch light or dark", Box::new(ToggleTheme)),
        ("Project", "Search the project", Box::new(SearchProject)),
        ("Project", "New chapter or page", Box::new(NewItem)),
        ("Edit", "Undo", Box::new(input::Undo)),
        ("Edit", "Redo", Box::new(input::Redo)),
        ("Project", "Save now", Box::new(Save)),
        ("Project", "Export book…", Box::new(ExportBook)),
        ("Project", "Check spelling while typing", Box::new(ToggleSpellcheck)),
        ("Project", "New project…", Box::new(NewProject)),
        ("Project", "Open project…", Box::new(OpenProjectFolder)),
    ];
    if has_editor {
        use wordy_editor::*;
        v.extend([
            ("Edit", "Find", Box::new(Find) as Box<dyn Action>),
            ("Edit", "Find and replace", Box::new(Replace)),
            ("Edit", "Next match", Box::new(FindNext)),
            ("Edit", "Previous match", Box::new(FindPrev)),
            ("Edit", "Select all", Box::new(SelectAll)),
            ("Format", "Bold", Box::new(ToggleBold)),
            ("Format", "Italic", Box::new(ToggleItalic)),
            ("Format", "Underline", Box::new(ToggleUnderline)),
            ("Format", "Highlight", Box::new(ToggleHighlight)),
            ("Format", "Clear formatting", Box::new(ClearFormatting)),
            ("Format", "Paragraph", Box::new(SetParagraph)),
            ("Format", "Heading 1", Box::new(SetHeading1)),
            ("Format", "Heading 2", Box::new(SetHeading2)),
            ("Format", "Heading 3", Box::new(SetHeading3)),
            ("Format", "Quote", Box::new(SetQuote)),
            ("Format", "Scene break", Box::new(InsertSceneBreak)),
            ("Notes", "Add comment", Box::new(AddComment)),
            ("Notes", "Edit comment at the cursor", Box::new(EditCommentAtCaret)),
            (
                "Notes",
                "Show or hide resolved comments",
                Box::new(ToggleResolvedComments),
            ),
            (
                "Notes",
                "Show the card for the name at the cursor",
                Box::new(ShowNameCard),
            ),
            ("Notes", "Insert link", Box::new(InsertLink)),
            ("Notes", "Remove link", Box::new(RemoveLink)),
        ]);
    }
    if read_only {
        v.retain(|(group, _, action)| *group != "Format" && !writes(action.as_ref()));
    }
    v
}

fn writes(action: &dyn Action) -> bool {
    use wordy_editor::*;
    let writing: [&dyn Action; 9] = [
        &NewItem,
        &ToggleSpellcheck,
        &Replace,
        &input::Undo,
        &input::Redo,
        &AddComment,
        &EditCommentAtCaret,
        &InsertLink,
        &RemoveLink,
    ];
    writing.iter().any(|w| w.partial_eq(action))
}

/// A centre tab: one of the fixed pages, or a document.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Home,
    Settings,
    Node(TreeID),
}

/// The place `delta` away from `cur` in a list of `len`, or `None` past either
/// end. With nothing current, the end that `delta` starts from.
fn step(cur: Option<usize>, delta: isize, len: usize) -> Option<usize> {
    let next = match cur {
        Some(ix) => ix.checked_add_signed(delta)?,
        None if delta > 0 => 0,
        None => len.checked_sub(1)?,
    };
    (next < len).then_some(next)
}

/// The page of `space` most recently in front; `recent` lists it last.
fn last_page(project: &Project, recent: &[TreeID], space: Space) -> Option<TreeID> {
    let in_space = |id: &TreeID| project.node(*id).is_ok_and(|n| n.space() == space);
    recent.iter().copied().rev().find(in_space)
}

/// The scene to go on with: the last one open, else the last with any words.
fn page_to_write(project: &Project, recent: &[TreeID]) -> Option<TreeID> {
    let scenes = project.manuscript_scenes();
    let written = |id: &&TreeID| project.node(**id).is_ok_and(|n| n.word_count() > 0);
    last_page(project, recent, Space::Manuscript)
        .or_else(|| scenes.iter().rev().find(written).copied())
        .or_else(|| scenes.first().copied())
}

/// Which fixed page was last in front; decides between Home and Settings
/// when no document is active.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fixed {
    Home,
    Settings,
}

/// Why the last save failed, as far as the error says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SaveProblem {
    DiskFull,
    NoPermission,
    Unknown,
}

impl SaveProblem {
    fn of(error: &anyhow::Error) -> Self {
        use std::io::ErrorKind::*;
        let kind = error
            .chain()
            .find_map(|c| c.downcast_ref::<std::io::Error>())
            .map(|e| e.kind());
        match kind {
            Some(StorageFull | QuotaExceeded) => Self::DiskFull,
            Some(PermissionDenied | ReadOnlyFilesystem) => Self::NoPermission,
            _ => Self::Unknown,
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Self::DiskFull => "The disk is full.",
            Self::NoPermission => "Wordy isn't allowed to write to the project folder.",
            Self::Unknown => "Wordy will keep trying.",
        }
    }
}

/// Something that ends this window, and so waits for a save that works or
/// for the user to give up the unsaved changes.
enum Leave {
    Close,
    /// `skip` holds the windows whose unsaved changes were already given up.
    Quit {
        skip: Vec<EntityId>,
    },
    Switch(Box<dyn FnOnce() -> anyhow::Result<Opened>>),
}

impl Leave {
    /// How the dialog says it: the detail's verb, then the button.
    fn wording(&self) -> (&'static str, &'static str) {
        match self {
            Self::Close => ("close this window", "Close anyway"),
            Self::Quit { .. } => ("quit", "Quit anyway"),
            Self::Switch(_) => ("switch project", "Switch anyway"),
        }
    }
}

pub struct Workspace {
    project: SharedProject,
    /// What the open panels were last told (see `on_access_changed`).
    read_only: bool,
    space: Space,
    dock: Entity<DockArea>,
    sidebar: Entity<SidebarPanel>,
    reference: Entity<ReferencePanel>,
    /// Fills the centre while no tab is open.
    empty: Entity<EmptyCenter>,
    home: Option<Entity<HomePanel>>,
    settings: Option<Entity<SettingsPanel>>,
    front: Fixed,
    sync: Entity<SyncManager>,
    editors: HashMap<TreeID, Entity<EditorPanel>>,
    /// Open editor tabs in opening order, for Ctrl-Tab cycling.
    tab_order: Vec<TreeID>,
    /// Where each scene was left. An open scene's entry is only as fresh as
    /// its last close; `scene_positions` has the current ones.
    positions: HashMap<TreeID, ScenePosition>,
    active: Option<TreeID>,
    /// Open documents, the one most recently in front last.
    recent: Vec<TreeID>,
    /// The writer left Home or Settings for a space with no page open, so
    /// the empty centre covers that tab.
    covered: bool,
    /// Focus mode: rail, status bar and both docks hidden; meta bars gone;
    /// paragraphs away from the caret dimmed.
    focus_mode: bool,
    panels: SidePanels,
    /// The docks' widths when the panels were last fitted.
    fitted_widths: (f32, f32),
    /// The side panels as they were when focus mode started, to restore on exit.
    panels_before_focus: Option<SidePanels>,
    tabs_hidden: Rc<Cell<bool>>,
    /// The right dock was open when Settings came to the front; it hides
    /// while the tab is in front and comes back when another tab is.
    right_parked: bool,
    pub window_handle: AnyWindowHandle,
    typewriter: bool,
    quick_open: Option<QuickOpenState>,
    /// The name box in the title bar while a new project is being named.
    new_project: Option<(Entity<InputState>, Subscription)>,
    last_backup: Option<Instant>,
    dirty: bool,
    /// Nodes edited since the last save; re-indexed on save.
    dirty_nodes: HashSet<TreeID>,
    last_saved: Option<String>,
    /// One-off message for the status bar (e.g. "history compacted at
    /// startup"). Cleared by the next save, so it is seen once per launch.
    notice: Option<String>,
    message: Option<Message>,
    arranging: Arranging,
    save_task: Option<Task<()>>,
    /// Set from a failed save until one works.
    save_problem: Option<SaveProblem>,
    /// The "can't save" dialog is up.
    asking_to_leave: bool,
    layout_task: Option<Task<()>>,
    /// Set once `restore_layout` has run; layout writes before that are noise.
    restoring: bool,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl Workspace {
    pub fn new(project: SharedProject, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let empty = cx.new(|cx| EmptyCenter::new(project.clone(), window, cx));
        let mut skin = None;
        let tabs_hidden = Rc::new(Cell::new(false));
        let dock = cx.new(|cx| {
            let this = DockSkin::new(cx);
            skin = Some(this.clone());
            DockArea::new("wordy-main", Some(1), window, cx).with_renderer(Rc::new(WordyDockRenderer::new(
                this,
                empty.clone(),
                cx.weak_entity(),
                tabs_hidden.clone(),
            )))
        });
        let skin = skin.expect("DockSkin::new ran inside the constructor");
        skin.set_panel_style(PanelStyle::TabBar, cx);
        skin.set_close_button_visible(true, cx);

        let sidebar = cx.new(|cx| SidebarPanel::new(project.clone(), Space::Manuscript, window, cx));
        let reference = cx.new(|cx| ReferencePanel::new(project.clone(), cx));

        dock.update(cx, |dock, cx| {
            dock.set_dock(
                DockPlacement::Left,
                DockLayout::tabs().panel_view(panel_handle(sidebar.clone()), cx),
                window,
                cx,
            );
            dock.set_dock_size(DockPlacement::Left, px(260.), window, cx);
            dock.set_center(DockLayout::tabs(), window, cx);
            dock.set_dock(
                DockPlacement::Right,
                DockLayout::tabs().panel_view(panel_handle(reference.clone()), cx),
                window,
                cx,
            );
            dock.set_dock_size(DockPlacement::Right, px(320.), window, cx);
            dock.toggle_dock(DockPlacement::Right, window, cx);
        });

        // The title-bar close button and the compositor's close request
        // bypass the `Quit` action, so flush here. The entity is gone by the
        // time `on_app_quit` runs after the last window closes.
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                this.commit_pending_fields(true, window, cx);
                let saved = this.save_with(true, cx);
                if !saved {
                    this.ask_to_leave(Leave::Close, window, cx);
                }
                saved
            })
            .unwrap_or(true)
        });
        // The `Quit` action saves before it gets here (`app::quit`). Shutdown
        // and the Dock's Quit only land here, too late to cancel.
        let quit_sub = cx.on_app_quit(|this, cx| {
            if !this.save_on_the_way_out(cx) {
                unsaved::keep(&this.project.project);
            }
            async {}
        });

        let sub = cx.subscribe_in(&sidebar, window, |this, _, ev: &SidebarEvent, window, cx| match ev {
            SidebarEvent::Open(id) => {
                this.show_node(*id, window, cx);
                this.reveal_sheet(*id, SidePanels::offer, window, cx);
            }
            SidebarEvent::Changed => this.on_tree_changed(cx),
            SidebarEvent::Did(step) => this.did(step.clone(), cx),
            SidebarEvent::Removed(id) => {
                this.close_inside(*id, window, cx);
                this.on_edited(cx);
            }
            SidebarEvent::FocusEditor => this.focus_active(window, cx),
            SidebarEvent::LayoutChanged => this.layout_changed(cx),
            SidebarEvent::Renamed { id, from, to } => {
                let p = &this.project.project;
                let change = Change::Renamed {
                    from: from.clone(),
                    to: to.clone(),
                    known: p.node(*id).is_ok_and(|n| n.aliases().contains(from)),
                };
                this.did(Step::new(p, *id, change), cx);
                this.on_renamed(*id, from.clone(), to.clone(), window, cx);
            }
        });
        let ref_sub = cx.subscribe_in(
            &reference,
            window,
            |this, _, ev: &ReferenceEvent, window, cx| match ev {
                ReferenceEvent::Open(id) => this.open_node(*id, window, cx),
                ReferenceEvent::RestoreVersion(v) => this.restore_version(v.clone(), window, cx),
                ReferenceEvent::Notice(text) => {
                    this.set_notice(Some(text.clone()));
                    cx.notify();
                }
            },
        );
        let empty_sub = cx.subscribe_in(&empty, window, |this, _, ev: &EmptyCenterEvent, window, cx| match ev {
            EmptyCenterEvent::Open { id, space, has_body } => this.jump_to(*id, *space, *has_body, window, cx),
            EmptyCenterEvent::StartWriting => this.start_writing(window, cx),
            EmptyCenterEvent::Uncover => {
                this.covered = false;
                this.layout_changed(cx);
                this.focus_active(window, cx);
                cx.notify();
            }
            EmptyCenterEvent::TogglePanel(side) => this.toggle_panel(*side, window, cx),
        });
        let sheet_sub = cx.subscribe_in(&reference, window, |this, _, ev: &SheetEvent, window, cx| match ev {
            SheetEvent::Changed(id) => {
                this.dirty_nodes.insert(*id);
                this.on_edited(cx);
            }
            SheetEvent::NamesChanged => this.on_tree_changed(cx),
            SheetEvent::Open(id) => this.open_node(*id, window, cx),
            SheetEvent::Pin(id) => this.pin_reference(*id, window, cx),
            SheetEvent::Close => {}
            SheetEvent::FilterMentions(id) => this.filter_mentions(*id, cx),
        });

        let sync = cx.new(|cx| SyncManager::new(project.clone(), cx));
        let sync_sub = cx.subscribe(&sync, |this, _, ev: &SyncEvent, cx| match ev {
            SyncEvent::RemoteReady => this.apply_cloud(cx),
            SyncEvent::CloudWords => this.on_cloud_words(cx),
            SyncEvent::CloudAssets { kept } => this.on_cloud_assets(kept, cx),
        });

        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let read_only = project.read_only();
        let access_sub = cx.observe(&sync, |this, _, cx| this.on_access_changed(cx));

        let dock_sub = cx.observe(&dock, |this, _, cx| this.layout_changed(cx));
        let dock_resize_sub = cx.subscribe_in(&dock, window, |this, _, ev: &DockEvent, window, cx| {
            if matches!(ev, DockEvent::LayoutChanged) {
                this.on_dock_resized(window, cx);
            }
        });
        let resize_sub = cx.observe_window_bounds(window, Self::fit_panels);
        menus::show_for(read_only, cx);
        let front_sub = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                menus::show_for(this.read_only, cx);
            }
        });
        let closed_sub = cx.on_release(|_, cx| {
            if cx.windows().is_empty() {
                menus::show_for(false, cx);
            }
        });
        let updates_sub = updates::register(cx);
        // With the focus nowhere, no shortcut or menu command reaches the workspace.
        let focus_lost_sub = cx.on_focus_lost(window, Self::focus_active);

        let mut this = Self {
            project,
            read_only,
            space: Space::Manuscript,
            dock,
            sidebar,
            reference,
            empty,
            home: None,
            settings: None,
            front: Fixed::Home,
            sync,
            editors: HashMap::new(),
            tab_order: Vec::new(),
            positions: HashMap::new(),
            active: None,
            recent: Vec::new(),
            covered: false,
            focus_mode: false,
            fitted_widths: Default::default(),
            panels: SidePanels::new(Open {
                left: true,
                right: false,
            }),
            panels_before_focus: None,
            tabs_hidden,
            right_parked: false,
            window_handle: window.window_handle(),
            typewriter: false,
            quick_open: None,
            new_project: None,
            last_backup: None,
            dirty: false,
            dirty_nodes: HashSet::new(),
            last_saved: None,
            notice: None,
            message: None,
            arranging: Arranging::default(),
            save_task: None,
            save_problem: None,
            asking_to_leave: false,
            layout_task: None,
            restoring: true,
            focus,
            _subs: vec![
                sub,
                ref_sub,
                sheet_sub,
                empty_sub,
                sync_sub,
                access_sub,
                dock_sub,
                dock_resize_sub,
                resize_sub,
                quit_sub,
                front_sub,
                closed_sub,
                updates_sub,
                focus_lost_sub,
            ],
        };
        this.restore_layout(window, cx);
        this.fit_panels(window, cx);
        this.restoring = false;
        // A fresh or tab-less layout starts on the empty centre.
        this.layout_changed(cx);
        this
    }

    // ----- layout persistence ---------------------------------------------

    /// Everything about the window worth putting back on the next launch.
    fn capture_layout(&self, cx: &App) -> Layout {
        let dock = self.dock.read(cx);
        let sidebar = self.sidebar.read(cx);
        let panels = self.panels_before_focus.as_ref().unwrap_or(&self.panels).wanted();
        Layout {
            space: self.space.as_str().to_string(),
            tabs: self.tab_order.iter().map(|id| id.to_string()).collect(),
            active: self.active.map(|id| id.to_string()),
            home_open: self.home.is_some(),
            settings_open: self.settings.is_some(),
            settings_section: self
                .settings
                .as_ref()
                .map(|s| s.read(cx).section_shown().label().to_lowercase()),
            settings_front: self.front == Fixed::Settings,
            reference_open: panels.right || self.right_parked,
            reference_pinned: self.reference.read(cx).pinned_id().map(|id| id.to_string()),
            sidebar_open: panels.left,
            sidebar_width: dock.dock_size(DockPlacement::Left).map(f32::from),
            reference_width: dock.dock_size(DockPlacement::Right).map(f32::from),
            typewriter: self.typewriter,
            focus_mode: self.focus_mode,
            collapsed: sidebar.collapsed_ids().iter().map(|id| id.to_string()).collect(),
            positions: Layout::store_positions(&self.scene_positions(cx), &self.project.project),
        }
    }

    fn scene_positions(&self, cx: &App) -> HashMap<TreeID, ScenePosition> {
        let mut positions = self.positions.clone();
        positions.extend(
            self.editors
                .iter()
                .filter_map(|(id, panel)| Some((*id, panel.read(cx).position(cx)?))),
        );
        positions
    }

    /// Drop a tab's editor, remembering where the writer was in it.
    fn take_editor(&mut self, id: TreeID, cx: &App) -> Option<Entity<EditorPanel>> {
        let panel = self.editors.remove(&id)?;
        self.tab_order.retain(|t| *t != id);
        self.recent.retain(|t| *t != id);
        if let Some(position) = panel.read(cx).position(cx) {
            self.positions.insert(id, position);
        }
        Some(panel)
    }

    /// Something layout-ish changed: write `layout.json` after a short pause.
    fn layout_changed(&mut self, cx: &mut Context<Self>) {
        // Every change of the active tab lands here; the reference pane follows it,
        // the sidebar swaps to the Settings sections while that tab is in
        // front, and the empty-centre view appears once the last tab is gone.
        if !self.restoring {
            let active = self.active;
            self.reference.update(cx, |r, cx| r.follow(active, cx));
        }
        let settings = (self.current_tab() == Some(Tab::Settings))
            .then(|| self.settings.clone())
            .flatten();
        let was = self.sidebar.read(cx).showing_settings();
        self.sidebar.update(cx, |s, cx| s.set_settings(settings, cx));
        let now = self.sidebar.read(cx).showing_settings();
        if was != now {
            // The tab title lives in the dock's own tab bar.
            self.dock.update(cx, |_, cx| cx.notify());
            // The right dock is about the document: park it while Settings is
            // in front and bring it back after. Fitting needs the window,
            // which not every caller has, so it runs deferred.
            let panels = self.panels_before_focus.as_mut().unwrap_or(&mut self.panels);
            if now {
                self.right_parked = panels.wanted().right;
                panels.want(Side::Right, false);
            } else if std::mem::take(&mut self.right_parked) {
                panels.want(Side::Right, true);
            }
            let (this, handle) = (cx.entity(), self.window_handle);
            cx.defer(move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| this.fit_panels(window, cx))
                    })
                    .ok();
            });
        }
        let shown = match self.fixed_in_front() {
            _ if self.tab_items().is_empty() => Shown::Alone,
            Some((_, page)) if self.covered => Shown::Over(page),
            _ => Shown::No,
        };
        self.empty.update(cx, |e, cx| e.set_shown(shown, cx));
        let sole = self.tab_items().len() == 1;
        for panel in self.editors.values() {
            panel.update(cx, |p, cx| p.set_sole_tab(sole, cx));
        }
        if let Some(home) = &self.home {
            home.update(cx, |h, cx| h.set_sole_tab(sole, cx));
        }
        if let Some(settings) = &self.settings {
            settings.update(cx, |s, cx| s.set_sole_tab(sole, cx));
        }
        if self.restoring {
            return;
        }
        self.layout_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LAYOUT_DELAY).await;
            this.update(cx, |ws, cx| ws.save_layout(cx)).ok();
        }));
    }

    fn save_layout(&mut self, cx: &mut Context<Self>) {
        self.layout_task = None;
        let Some(dir) = self.project.dir().cloned() else {
            return;
        };
        if let Err(e) = self.capture_layout(cx).save(&dir) {
            tracing::warn!("layout save failed: {e:#}");
        }
    }

    /// Put the window back the way it was when the project was last open.
    fn restore_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layout) = self.project.dir().and_then(|d| Layout::load(d)) else {
            return;
        };
        let p = self.project.clone();
        let p = &p.project;
        let space = match layout.space.as_str() {
            "world" => Space::World,
            "notes" => Space::Notes,
            _ => Space::Manuscript,
        };
        self.set_space(space, cx);
        self.dock.update(cx, |dock, cx| {
            if let Some(w) = layout.sidebar_width.filter(|w| *w >= 120.) {
                dock.set_dock_size(DockPlacement::Left, px(w), window, cx);
            }
            if let Some(w) = layout.reference_width.filter(|w| *w >= 160.) {
                dock.set_dock_size(DockPlacement::Right, px(w), window, cx);
            }
        });
        self.panels = SidePanels::new(Open {
            left: layout.sidebar_open,
            right: layout.reference_open,
        });
        if let Some(id) = layout
            .reference_pinned
            .as_deref()
            .and_then(|s| TreeID::try_from(s).ok())
        {
            if p.is_live(id) {
                self.reference.update(cx, |r, cx| r.pin(id, cx));
            }
        }
        let collapsed: Vec<TreeID> = Layout::ids(&layout.collapsed)
            .into_iter()
            .filter(|id| p.is_live(*id))
            .collect();
        self.sidebar.update(cx, |s, cx| s.set_collapsed(collapsed, cx));
        self.typewriter = layout.typewriter;
        self.positions = layout.load_positions();
        if layout.home_open {
            self.show_home(window, cx);
        }
        if layout.settings_open {
            let section = layout
                .settings_section
                .as_deref()
                .and_then(|s| Section::ALL.into_iter().find(|x| x.label().eq_ignore_ascii_case(s)));
            self.show_settings(section, window, cx);
        }
        let active = layout.active.as_deref().and_then(|s| TreeID::try_from(s).ok());
        for id in Layout::ids(&layout.tabs) {
            if self.project.project.is_live(id) {
                self.show_node(id, window, cx);
            }
        }
        match active {
            Some(id) if self.editors.contains_key(&id) => self.show_node(id, window, cx),
            _ if layout.settings_open && layout.settings_front => self.show_settings(None, window, cx),
            _ if layout.home_open => self.show_home(window, cx),
            _ if layout.settings_open => self.show_settings(None, window, cx),
            _ => {}
        }
        if layout.focus_mode {
            self.set_focus_mode(true, window, cx);
        }
        self.sidebar.update(cx, |s, cx| s.select(self.active, cx));
        let active = self.active;
        self.reference.update(cx, |r, cx| r.follow_from(active, cx));
        cx.notify();
    }

    /// Show `id` in the reference pane, opening the pane if it is hidden.
    fn pin_reference(&mut self, id: TreeID, window: &mut Window, cx: &mut Context<Self>) {
        self.reference.update(cx, |r, cx| r.pin(id, cx));
        self.reveal_reference(window, cx);
    }

    /// Bring the reference pane forward in the right dock, opening the dock
    /// if it is hidden. Focus mode keeps it closed.
    fn reveal_reference(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pid = PanelId::from(self.reference.entity_id());
        if !self.focus_mode {
            self.open_panel(Side::Right, window, cx);
        }
        self.dock.update(cx, |dock, cx| dock.select_panel(pid, window, cx));
        self.layout_changed(cx);
        cx.notify();
    }

    /// Show only the Manuscript scenes that mention `entity` in the sidebar.
    fn filter_mentions(&mut self, entity: TreeID, cx: &mut Context<Self>) {
        self.set_space(Space::Manuscript, cx);
        self.sidebar.update(cx, |s, cx| s.set_mention_filter(Some(entity), cx));
        cx.notify();
    }

    /// An entity was renamed and the text still has its old name: ask once
    /// whether to change it there.
    fn on_renamed(&mut self, id: TreeID, from: String, to: String, window: &mut Window, cx: &mut Context<Self>) {
        let p = &self.project.project;
        let is_entity = p.node(id).map(|n| n.kind() == NodeKind::Entity).unwrap_or(false);
        if !is_entity || from.trim().is_empty() || to.trim().is_empty() {
            return;
        }
        let rename = p.rename(id, &from, &to);
        let uses = p.uses_of_old_name(&rename);
        if uses.is_empty() {
            return;
        }
        let total = uses.iter().map(|(_, n)| n).sum();
        let is_scene = |id: TreeID| p.node(id).is_ok_and(|n| n.kind() == NodeKind::Scene);
        let found = places(total, uses.iter().any(|(id, _)| !is_scene(*id)));
        let (from, to) = (&rename.from, &rename.to);
        let rx = window.prompt(
            PromptLevel::Info,
            &format!("Change {from} to {to} in your book?"),
            Some(&format!(
                "{from} is in {found}. If you change it, Wordy saves a version first. \
                 If you keep it, Wordy still knows {from} means {to}."
            )),
            &[PromptButton::ok("Change"), PromptButton::cancel(format!("Keep {from}"))],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let change = rx.await == Ok(0);
            this.update_in(cx, |ws, window, cx| {
                if change {
                    ws.change_old_name(&rename, cx);
                } else {
                    ws.keep_old_name(&rename, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn keep_old_name(&mut self, rename: &Rename, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Err(e) = self.project.project.keep_old_name(rename) {
            tracing::error!("keep the old name: {e:#}");
            return;
        }
        self.reference
            .update(cx, |r, cx| r.names_changed(rename.entity, window, cx));
        self.on_tree_changed(cx);
    }

    /// Change the old name page by page: through the open editor where there
    /// is one (so it lands on that tab's undo stack), directly on the document
    /// otherwise.
    fn change_old_name(&mut self, rename: &Rename, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let project = self.project.clone();
        let p = &project.project;
        let mut changed = 0;
        for (node, _) in p.uses_of_old_name(rename) {
            let label = format!("Before {} became {}", rename.from, rename.to);
            if let Err(e) = p.save_version(node, &label) {
                tracing::error!("version before a rename: {e:#}");
                continue;
            }
            let editor = self.editors.get(&node).and_then(|p| p.read(cx).editor().cloned());
            match editor {
                Some(editor) => changed += editor.update(cx, |e, cx| e.apply_rename(rename, cx)),
                None => match p.apply_rename(node, rename, BULK_ORIGIN) {
                    Ok(n) => {
                        changed += n;
                        self.dirty_nodes.insert(node);
                    }
                    Err(e) => tracing::error!("change an old name: {e:#}"),
                },
            }
            self.reference.update(cx, |r, cx| r.refresh_if(node, cx));
        }
        tracing::info!("changed {changed} use(s) of the old name of {}", rename.entity);
        self.on_edited(cx);
    }

    /// Show a saved version in the reference pane.
    fn view_version(&mut self, v: Version, window: &mut Window, cx: &mut Context<Self>) {
        self.reference.update(cx, |r, cx| r.pin_version(v, cx));
        self.reveal_reference(window, cx);
    }

    /// Restore a version into its node, opening the node's tab first so the
    /// restore lands on that editor's undo stack.
    fn restore_version(&mut self, v: Version, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.open_node(v.node, window, cx);
        if let Some(panel) = self.editors.get(&v.node).cloned() {
            panel.update(cx, |p, cx| p.restore_version(&v, cx));
        }
        self.reference.update(cx, |r, cx| r.unpin(cx));
    }

    /// Open (or focus) the Home tab.
    fn show_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(home) = self.home.clone() {
            let pid = PanelId::from(home.entity_id());
            self.dock.update(cx, |dock, cx| dock.select_panel(pid, window, cx));
            self.bring_fixed_to_front(Fixed::Home, window, cx);
            home.update(cx, |_, cx| cx.notify());
            self.layout_changed(cx);
            return;
        }
        let home = cx.new(|cx| HomePanel::new(self.project.clone(), cx));
        let sub = cx.subscribe_in(&home, window, |this, _, ev: &HomeEvent, window, cx| match ev {
            HomeEvent::Write => this.write(window, cx),
            HomeEvent::AddCharacter => this.add_character(window, cx),
            HomeEvent::Activated => {
                this.bring_to_front(None);
                this.front = Fixed::Home;
                this.layout_changed(cx);
                this.focus_active(window, cx);
                cx.notify();
            }
            HomeEvent::Closed => {
                this.home = None;
                this.layout_changed(cx);
                cx.notify();
            }
        });
        self._subs.push(sub);
        let pid = PanelId::from(home.entity_id());
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(panel_handle(home.clone()), DockPlacement::Center, None, window, cx);
            dock.select_panel(pid, window, cx);
        });
        self.home = Some(home);
        self.layout_changed(cx);
        cx.notify();
    }

    fn on_show_home(&mut self, _: &ShowHome, window: &mut Window, cx: &mut Context<Self>) {
        self.show_home(window, cx);
    }

    /// Open (or focus) the Settings tab, on `section` when given.
    pub fn show_settings(&mut self, section: Option<Section>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings.clone() {
            let pid = PanelId::from(settings.entity_id());
            self.dock.update(cx, |dock, cx| dock.select_panel(pid, window, cx));
            self.bring_fixed_to_front(Fixed::Settings, window, cx);
            settings.update(cx, |s, cx| {
                if let Some(section) = section {
                    s.show_section(section, cx);
                }
                cx.notify();
            });
            self.layout_changed(cx);
            return;
        }
        let settings = cx.new(|cx| SettingsPanel::new(self.project.clone(), self.sync.clone(), window, cx));
        if let Some(section) = section {
            settings.update(cx, |s, cx| s.show_section(section, cx));
        }
        let sub = cx.subscribe_in(&settings, window, |this, _, ev: &SettingsEvent, window, cx| match ev {
            SettingsEvent::Changed => this.on_edited(cx),
            SettingsEvent::ToggleSpellcheck => this.toggle_spellcheck(&ToggleSpellcheck, window, cx),
            SettingsEvent::Activated => {
                this.bring_to_front(None);
                this.front = Fixed::Settings;
                this.layout_changed(cx);
                this.focus_active(window, cx);
                cx.notify();
            }
            SettingsEvent::Closed => {
                this.settings = None;
                this.layout_changed(cx);
                cx.notify();
            }
            SettingsEvent::SwitchProject(dir) => this.switch_project(dir.clone(), window, cx),
            SettingsEvent::NewProject => this.begin_new_project(window, cx),
            SettingsEvent::OpenProjectFolder => this.pick_project_folder(window, cx),
        });
        self._subs.push(sub);
        let pid = PanelId::from(settings.entity_id());
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(panel_handle(settings.clone()), DockPlacement::Center, None, window, cx);
            dock.select_panel(pid, window, cx);
        });
        self.settings = Some(settings);
        self.layout_changed(cx);
        cx.notify();
    }

    fn on_show_settings(&mut self, _: &ShowSettings, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(None, window, cx);
    }

    fn on_export_book(&mut self, _: &ExportBook, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(Some(Section::Export), window, cx);
    }

    /// Home and Settings read the project on render; poke them after a change.
    fn refresh_fixed_tabs(&self, cx: &mut Context<Self>) {
        if let Some(home) = &self.home {
            home.update(cx, |_, cx| cx.notify());
        }
        if let Some(settings) = &self.settings {
            settings.update(cx, |_, cx| cx.notify());
        }
    }

    /// A word was added to the custom dictionary: persist it and re-check
    /// every open editor.
    fn on_dictionary_changed(&mut self, word: &str, cx: &mut Context<Self>) {
        self.project.append_dictionary_word(word);
        let _ = SpellState::custom_words(cx);
        for panel in self.editors.values() {
            panel.update(cx, |p, cx| p.rescan_spelling(cx));
        }
        self.sync.update(cx, |m, _| m.cloud_add_words(vec![word.to_string()]));
    }

    /// Edits from the cloud are waiting and typing has paused: note where
    /// every caret is, import, then reload each editor at the same text.
    fn apply_cloud(&mut self, cx: &mut Context<Self>) {
        let marks: Vec<_> = self
            .editors
            .iter()
            .map(|(id, p)| (*id, p.read(cx).cursor_marks(cx)))
            .collect();
        let is_live = |id: &TreeID| self.project.project.is_live(*id);
        let live: Vec<TreeID> = self.editors.keys().copied().filter(is_live).collect();
        let Some(saved) = self.sync.update(cx, |m, _| m.apply_cloud()) else {
            return;
        };
        let gone: Vec<TreeID> = live.into_iter().filter(|id| !is_live(id)).collect();
        self.project.refresh_matcher();
        self.project.rebuild_index();
        let targets = self.project.link_targets();
        for (id, marks) in marks {
            if let Some(panel) = self.editors.get(&id) {
                panel.update(cx, |p, cx| {
                    p.reload_keeping(marks.as_ref(), cx);
                    p.set_link_targets(targets.clone(), cx);
                    p.rescan_spelling(cx);
                });
            }
        }
        self.reference.update(cx, |r, cx| {
            r.reload(cx);
            r.set_link_targets(targets, cx);
        });
        self.sidebar.update(cx, |s, cx| {
            s.refresh_filter();
            cx.notify();
        });
        self.dock.update(cx, |_, cx| cx.notify());
        if !gone.is_empty() {
            let (this, handle) = (cx.entity(), self.window_handle);
            cx.defer(move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| this.close_nodes(gone, window, cx))
                    })
                    .ok();
            });
        }
        self.dirty_nodes.clear();
        match saved {
            Ok(()) => self.mark_saved(),
            Err(e) => self.save_failed(&e, cx),
        }
        self.refresh_fixed_tabs(cx);
        cx.notify();
    }

    /// The server may have changed what this user can do with the project.
    fn on_access_changed(&mut self, cx: &mut Context<Self>) {
        let read_only = self.project.read_only();
        if self.read_only == read_only {
            return;
        }
        self.read_only = read_only;
        for panel in self.editors.values() {
            panel.update(cx, |p, cx| p.set_read_only(read_only, cx));
        }
        self.sidebar.update(cx, |_, cx| cx.notify());
        self.reference.update(cx, |r, cx| r.redraw(cx));
        self.refresh_fixed_tabs(cx);
        if cx.active_window() == Some(self.window_handle) {
            menus::show_for(read_only, cx);
        }
        cx.notify();
    }

    /// Words from other machines landed in the dictionary file.
    fn on_cloud_words(&mut self, cx: &mut Context<Self>) {
        SpellState::set_custom_words(cx, self.project.load_dictionary());
        for panel in self.editors.values() {
            panel.update(cx, |p, cx| p.rescan_spelling(cx));
        }
    }

    /// Attachments came down from the cloud: images may now resolve.
    fn on_cloud_assets(&mut self, kept: &[(String, String)], cx: &mut Context<Self>) {
        for (path, copy) in kept {
            let attached = if self.project.read_only() {
                Vec::new()
            } else {
                let attached = self.project.project.attach_kept_copy(path, copy);
                self.save_with(false, cx);
                attached.unwrap_or_else(|e| {
                    tracing::error!("attach {copy}: {e:#}");
                    Vec::new()
                })
            };
            let name = attached.first().unwrap_or(copy);
            self.notice = Some(format!(
                "An attached file was changed on two computers. Both were kept; this computer's is “{name}”"
            ));
        }
        for panel in self.editors.values() {
            panel.update(cx, |_, cx| cx.notify());
        }
        self.reference.update(cx, |_, cx| cx.notify());
    }

    fn toggle_reference(&mut self, _: &ToggleReference, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Side::Right, window, cx);
    }

    fn toggle_panel(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        if self.panels.shown().has(side) {
            self.panels.close(side);
        } else {
            self.panels.open(side);
        }
        self.fit_panels(window, cx);
    }

    fn open_panel(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.panels.open(side);
        self.fit_panels(window, cx);
    }

    fn dock_widths(&self, cx: &App) -> (f32, f32) {
        let dock = self.dock.read(cx);
        let width = |placement| dock.dock_size(placement).map_or(0., f32::from);
        (width(DockPlacement::Left), width(DockPlacement::Right))
    }

    /// The dock says so once, when a drag of a panel's edge ends.
    fn on_dock_resized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (was, now) = (self.fitted_widths, self.dock_widths(cx));
        if was == now {
            return;
        }
        let side = if was.0 != now.0 { Side::Left } else { Side::Right };
        self.panels.resized(side);
        self.fit_panels(window, cx);
    }

    fn fit_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rail = if self.focus_mode { px(0.) } else { RAIL_WIDTH };
        let (left, right) = self.dock_widths(cx);
        self.fitted_widths = (left, right);
        let open = self.panels.fit(Widths {
            room: f32::from(window.viewport_size().width - rail),
            left,
            right,
        });
        self.dock.update(cx, |dock, cx| {
            for (placement, open) in [(DockPlacement::Left, open.left), (DockPlacement::Right, open.right)] {
                if dock.is_dock_open(placement) != open {
                    dock.toggle_dock(placement, window, cx);
                }
            }
        });
    }

    fn search_project(&mut self, _: &SearchProject, window: &mut Window, cx: &mut Context<Self>) {
        self.open_panel(Side::Left, window, cx);
        self.sidebar.update(cx, |s, cx| s.focus_search(window, cx));
    }

    fn set_space(&mut self, space: Space, cx: &mut Context<Self>) {
        if self.space == space {
            return;
        }
        self.space = space;
        self.sidebar.update(cx, |s, cx| s.set_space(space, cx));
        self.layout_changed(cx);
        cx.notify();
    }

    /// Select `id` in the sidebar of its space, expanding its ancestors.
    fn reveal_in_sidebar(&mut self, id: TreeID, space: Space, window: &mut Window, cx: &mut Context<Self>) {
        self.open_panel(Side::Left, window, cx);
        self.set_space(space, cx);
        self.sidebar.update(cx, |s, cx| s.reveal(id, cx));
    }

    /// Show the sheet of an entry that was just opened. In a narrow window `ask`
    /// settles whether it may cover the sidebar.
    /// Layout restore skips this so a closed dock stays closed.
    fn reveal_sheet(
        &mut self,
        id: TreeID,
        ask: fn(&mut SidePanels, Side),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_entity = self
            .project
            .project
            .node(id)
            .map(|n| n.kind() == NodeKind::Entity)
            .unwrap_or(false);
        if self.restoring || !is_entity {
            return;
        }
        let pid = PanelId::from(self.reference.entity_id());
        self.reference.update(cx, |r, cx| r.pin(id, cx));
        if !self.focus_mode {
            ask(&mut self.panels, Side::Right);
            self.fit_panels(window, cx);
        }
        self.dock.update(cx, |dock, cx| dock.select_panel(pid, window, cx));
    }

    /// Open something the writer picked, with its sheet beside it if it has one.
    fn open_node(&mut self, id: TreeID, window: &mut Window, cx: &mut Context<Self>) {
        self.show_node(id, window, cx);
        self.reveal_sheet(id, SidePanels::open, window, cx);
    }

    /// Show the editor tab for `id`, creating it on first open.
    fn show_node(&mut self, id: TreeID, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.project.project.text_node(id).unwrap_or(id);
        if let Some(panel) = self.editors.get(&id).cloned() {
            let pid = PanelId::from(panel.entity_id());
            self.dock.update(cx, |dock, cx| dock.select_panel(pid, window, cx));
            panel.update(cx, |p, cx| p.focus_editor(window, cx));
            self.bring_to_front(Some(id));
            if !self.restoring {
                self.sidebar.update(cx, |s, cx| s.follow(id, cx));
            }
            self.layout_changed(cx);
            cx.notify();
            return;
        }
        let node = match self.project.project.node(id) {
            Ok(n) => n,
            Err(e) => {
                tracing::error!("open node: {e:#}");
                return;
            }
        };
        if !node.kind().has_body() {
            // A container (chapter): show it where it lives instead of
            // creating an editor for a body it does not have.
            self.reveal_in_sidebar(id, node.space(), window, cx);
            return;
        }
        let body = match node.body() {
            Ok(b) => b,
            Err(e) => {
                tracing::error!("open node: {e:#}");
                return;
            }
        };
        let panel = cx.new(|cx| EditorPanel::open(self.project.clone(), id, body, window, cx));
        // Keep each editor's undo stack to its own body: exclude every other
        // open editor's commit origin, in both directions.
        if let Some(new_editor) = panel.read(cx).editor().cloned() {
            let new_origin = new_editor.read(cx).origin().to_string();
            let others: Vec<Entity<wordy_editor::ProseEditor>> = self
                .editors
                .values()
                .filter_map(|p| p.read(cx).editor().cloned())
                .collect();
            for other in others {
                let other_origin = other.read(cx).origin().to_string();
                new_editor.update(cx, |e, _| e.exclude_origin(&other_origin));
                other.update(cx, |e, _| e.exclude_origin(&new_origin));
            }
        }
        let sub = cx.subscribe_in(
            &panel,
            window,
            move |this, _, ev: &EditorPanelEvent, window, cx| match ev {
                EditorPanelEvent::Edited => {
                    this.dirty_nodes.insert(id);
                    this.reference.update(cx, |r, cx| r.refresh_if(id, cx));
                    this.on_edited(cx);
                }
                EditorPanelEvent::NewUndoStep => this.arranging.edited(),
                EditorPanelEvent::OpenLink(id) => this.open_node(*id, window, cx),
                EditorPanelEvent::KeepOpen(id) => this.pin_reference(*id, window, cx),
                EditorPanelEvent::DictionaryChanged(w) => this.on_dictionary_changed(w, cx),
                EditorPanelEvent::MetaChanged => {
                    this.dirty_nodes.insert(id);
                    this.sidebar.update(cx, |_, cx| cx.notify());
                    this.on_edited(cx);
                }
                EditorPanelEvent::ViewVersion(v) => this.view_version(v.clone(), window, cx),
                EditorPanelEvent::Activated => {
                    this.bring_to_front(Some(id));
                    this.sidebar.update(cx, |s, cx| {
                        s.follow(id, cx);
                        s.name_if_new(id, window, cx);
                    });
                    this.layout_changed(cx);
                    cx.notify();
                }
                EditorPanelEvent::Closed => {
                    this.take_editor(id, cx);
                    if this.active == Some(id) {
                        this.active = None;
                    }
                    this.layout_changed(cx);
                    if this.tab_items().is_empty() {
                        this.empty.update(cx, |e, cx| e.focus(window, cx));
                    }
                    cx.notify();
                }
            },
        );
        self._subs.push(sub);
        self.editors.insert(id, panel.clone());
        self.tab_order.push(id);
        let (focus_mode, typewriter) = (self.focus_mode, self.typewriter);
        let position = self.positions.get(&id).copied();
        panel.update(cx, |p, cx| {
            p.set_focus_mode(focus_mode, cx);
            p.set_typewriter(typewriter, cx);
            if let Some(position) = position {
                p.set_position(position, cx);
            }
        });

        let pid = PanelId::from(panel.entity_id());
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(panel_handle(panel.clone()), DockPlacement::Center, None, window, cx);
            dock.select_panel(pid, window, cx);
        });
        panel.update(cx, |p, cx| p.focus_editor(window, cx));
        self.bring_to_front(Some(id));
        self.layout_changed(cx);
        cx.notify();
    }

    /// Home's button: back to the page last worked on, or a new book's first.
    fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match page_to_write(&self.project.project, &self.recent) {
            Some(id) => {
                self.set_space(Space::Manuscript, cx);
                self.open_node(id, window, cx);
            }
            None => self.start_writing(window, cx),
        }
    }

    fn start_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.set_space(Space::Manuscript, cx);
        self.open_panel(Side::Left, window, cx);
        self.sidebar.update(cx, |s, cx| s.start_writing(window, cx));
    }

    fn add_character(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        self.set_space(Space::World, cx);
        self.open_panel(Side::Left, window, cx);
        self.sidebar
            .update(cx, |s, cx| s.new_of_type(templates::DEFAULT, window, cx));
    }

    fn close_nodes(&mut self, ids: Vec<TreeID>, window: &mut Window, cx: &mut Context<Self>) {
        for id in ids {
            if let Some(panel) = self.take_editor(id, cx) {
                self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
            }
            if self.active == Some(id) {
                self.active = None;
            }
        }
        self.layout_changed(cx);
    }

    fn close_inside(&mut self, id: TreeID, window: &mut Window, cx: &mut Context<Self>) {
        let p = &self.project.project;
        let gone: Vec<TreeID> = self
            .editors
            .keys()
            .copied()
            .filter(|t| p.is_descendant(*t, id))
            .collect();
        let was_in_front = self.active.is_some_and(|t| gone.contains(&t));
        self.close_nodes(gone, window, cx);
        if was_in_front && !self.editors.is_empty() {
            self.sidebar.update(cx, |s, _| s.hold_still());
        }
    }

    // ----- undo -------------------------------------------------------------

    fn did(&mut self, mut step: Step, cx: &mut Context<Self>) {
        if step.change == Change::Trashed {
            let p = &self.project.project;
            step.open = self.active.filter(|open| p.is_descendant(*open, step.id));
        }
        if step.offers_undo() {
            self.tell(step.said(Way::Forward), true, cx);
        } else if self.message.as_ref().is_some_and(|m| m.can_undo) {
            // Its button would now take back this step instead.
            self.message = None;
        }
        self.arranging.add(step);
        cx.notify();
    }

    fn tell(&mut self, text: String, can_undo: bool, cx: &mut Context<Self>) {
        let time = if can_undo { OFFER_TIME } else { MESSAGE_TIME };
        let gone = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            this.update(cx, |ws, cx| {
                ws.message = None;
                cx.notify();
            })
            .ok();
        });
        self.message = Some(Message {
            text,
            can_undo,
            _gone: gone,
        });
        cx.notify();
    }

    /// Undo or redo, from the keyboard or a menu. With the cursor in the text
    /// that is whichever came last, an edit there or a change to the book.
    fn travel(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        let text = self
            .active
            .and_then(|id| self.editors.get(&id)?.read(cx).editor().cloned())
            .filter(|e| e.read(cx).focus.is_focused(window));
        match text {
            Some(editor) if !self.arranging.comes_next(way) => {
                let done = editor.update(cx, |e, cx| match way {
                    Way::Back => e.undo(cx),
                    Way::Forward => e.redo(cx),
                });
                if done {
                    self.arranging.text_travelled(way);
                }
            }
            _ => self.travel_the_book(way, window, cx),
        }
    }

    fn travel_the_book(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let Some(Travelled { step, said }) = self.arranging.travel(&self.project.project, way) else {
            return;
        };
        self.tell(said, false, cx);
        let Some(step) = step else { return };
        self.project.project.commit_meta();
        if let Change::Renamed { from, to, .. } = step.change {
            let (from, to) = match way {
                Way::Back => (to, from),
                Way::Forward => (from, to),
            };
            self.on_renamed(step.id, from, to, window, cx);
            self.reference.update(cx, |r, cx| r.names_changed(step.id, window, cx));
        } else if self.project.project.is_trashed(step.id) {
            self.sidebar.update(cx, |s, _| s.deselect(step.id));
            self.close_inside(step.id, window, cx);
        }
        self.on_tree_changed(cx);
        let p = &self.project.project;
        let open = step.open.filter(|id| p.is_live(*id) && p.text_node(*id).is_some());
        if let Some(id) = open {
            self.show_node(id, window, cx);
        }
    }

    fn render_message(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let Message { text, can_undo, .. } = self.message.as_ref()?;
        let theme = cx.theme();
        Some(
            h_flex()
                .absolute()
                .bottom_6()
                .left_0()
                .right_0()
                .justify_center()
                .child(
                    h_flex()
                        .id("message")
                        .occlude()
                        .max_w(relative(0.8))
                        .gap_3()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .shadow_md()
                        .bg(theme.popover)
                        .border_1()
                        .border_color(theme.border)
                        .text_sm()
                        .text_color(theme.popover_foreground)
                        .child(div().min_w_0().truncate().child(text.clone()))
                        .when(*can_undo, |d| {
                            d.child(
                                Button::new("message-undo")
                                    .outline()
                                    .xsmall()
                                    .label("Undo")
                                    .tab_stop(false)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.travel_the_book(Way::Back, window, cx)),
                                    ),
                            )
                        }),
                ),
        )
    }

    // ----- focus mode, typewriter ------------------------------------------

    fn toggle_focus_mode(&mut self, _: &ToggleFocusMode, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.focus_mode;
        self.set_focus_mode(on, window, cx);
    }

    /// Esc, once nothing nearer the text wanted it.
    fn leave_focus_mode(&mut self, _: &LeaveFocusMode, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_mode {
            cx.propagate();
            return;
        }
        let editors: Vec<_> = self.editors.values().cloned().collect();
        let closed_card = editors
            .iter()
            .any(|panel| panel.update(cx, |p, cx| p.dismiss_name_card(cx)));
        if !closed_card {
            self.set_focus_mode(false, window, cx);
        }
    }

    fn set_focus_mode(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_mode == on {
            return;
        }
        self.focus_mode = on;
        self.tabs_hidden.set(on);
        if on {
            self.panels_before_focus = Some(std::mem::take(&mut self.panels));
        } else if let Some(panels) = self.panels_before_focus.take() {
            self.panels = panels;
        }
        self.fit_panels(window, cx);
        for panel in self.editors.values() {
            panel.update(cx, |p, cx| p.set_focus_mode(on, cx));
        }
        self.focus_active(window, cx);
        self.layout_changed(cx);
        cx.notify();
    }

    /// Flip the project's spellcheck setting and apply it to every open editor.
    fn toggle_spellcheck(&mut self, _: &ToggleSpellcheck, _: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let on = !self.project.project.spellcheck();
        if let Err(e) = self.project.project.set_spellcheck(on) {
            tracing::error!("spellcheck setting: {e:#}");
        }
        for panel in self.editors.values() {
            panel.update(cx, |p, cx| p.set_spellcheck(on, cx));
        }
        self.refresh_fixed_tabs(cx);
        self.on_edited(cx);
        cx.notify();
    }

    fn toggle_typewriter(&mut self, _: &ToggleTypewriter, _: &mut Window, cx: &mut Context<Self>) {
        self.typewriter = !self.typewriter;
        let on = self.typewriter;
        for panel in self.editors.values() {
            panel.update(cx, |p, cx| p.set_typewriter(on, cx));
        }
        self.layout_changed(cx);
        cx.notify();
    }

    /// Put keyboard focus back where writing happens: the active editor, else
    /// the Home tab, else the workspace itself.
    fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.active.and_then(|id| self.editors.get(&id)).cloned() {
            panel.update(cx, |p, cx| p.focus_editor(window, cx));
        } else if self.covered {
            self.empty.update(cx, |e, cx| e.focus(window, cx));
        } else if let Some(Tab::Settings) = self.current_tab() {
            if let Some(settings) = &self.settings {
                let f = settings.read(cx).focus_handle(cx);
                window.focus(&f, cx);
            }
        } else if let Some(home) = &self.home {
            let f = home.read(cx).focus_handle(cx);
            window.focus(&f, cx);
        } else {
            self.empty.update(cx, |e, cx| e.focus(window, cx));
        }
    }

    // ----- tabs and documents ----------------------------------------------

    /// Tabs in bar order: Home, then Settings, when open; then editors by
    /// opening order.
    fn tab_items(&self) -> Vec<Tab> {
        let mut items = Vec::with_capacity(self.tab_order.len() + 2);
        if self.home.is_some() {
            items.push(Tab::Home);
        }
        if self.settings.is_some() {
            items.push(Tab::Settings);
        }
        items.extend(self.tab_order.iter().copied().map(Tab::Node));
        items
    }

    fn current_tab(&self) -> Option<Tab> {
        if let Some(id) = self.active {
            return Some(Tab::Node(id));
        }
        if self.covered {
            return None;
        }
        self.fixed_in_front().map(|(tab, _)| tab)
    }

    /// Home or Settings, whichever the centre shows when no document is active.
    fn fixed_in_front(&self) -> Option<(Tab, PanelId)> {
        let home = self.home.as_ref().map(|h| (Tab::Home, PanelId::from(h.entity_id())));
        let settings = self
            .settings
            .as_ref()
            .map(|s| (Tab::Settings, PanelId::from(s.entity_id())));
        match self.front {
            _ if self.active.is_some() => None,
            Fixed::Home => home.or(settings),
            Fixed::Settings => settings.or(home),
        }
    }

    /// A document came to the front, or with `None` Home or Settings did.
    fn bring_to_front(&mut self, document: Option<TreeID>) {
        self.active = document;
        self.covered = false;
        if let Some(id) = document {
            self.recent.retain(|t| *t != id);
            self.recent.push(id);
        }
    }

    /// Selecting a tab that already shows in its own split sends no event, so
    /// this cannot wait for one.
    fn bring_fixed_to_front(&mut self, page: Fixed, window: &mut Window, cx: &mut Context<Self>) {
        self.bring_to_front(None);
        self.front = page;
        self.focus_active(window, cx);
    }

    fn show_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        match tab {
            Tab::Home => self.show_home(window, cx),
            Tab::Settings => self.show_settings(None, window, cx),
            Tab::Node(id) => self.show_node(id, window, cx),
        }
    }

    fn cycle_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.tab_items();
        if items.is_empty() {
            return;
        }
        let cur = self.current_tab().and_then(|c| items.iter().position(|i| *i == c));
        let next = match cur {
            Some(ix) => (ix as isize + delta).rem_euclid(items.len() as isize) as usize,
            None => 0,
        };
        self.show_tab(items[next], window, cx);
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle_tab(1, window, cx);
    }

    fn prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle_tab(-1, window, cx);
    }

    /// Close the displayed tab and show its neighbour.
    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cur) = self.current_tab() else {
            return;
        };
        let items = self.tab_items();
        let ix = items.iter().position(|i| *i == cur).unwrap_or(0);
        match cur {
            Tab::Node(id) => {
                if let Some(panel) = self.take_editor(id, cx) {
                    self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
                }
                self.active = None;
            }
            Tab::Home => {
                if let Some(home) = self.home.take() {
                    self.dock.update(cx, |dock, cx| dock.remove_panel(home, window, cx));
                }
            }
            Tab::Settings => {
                if let Some(settings) = self.settings.take() {
                    self.dock.update(cx, |dock, cx| dock.remove_panel(settings, window, cx));
                }
            }
        }
        let items = self.tab_items();
        if items.is_empty() {
            self.layout_changed(cx);
            self.empty.update(cx, |e, cx| e.focus(window, cx));
        } else {
            let next = items[ix.min(items.len() - 1)];
            self.show_tab(next, window, cx);
        }
        cx.notify();
    }

    /// Open the next (or previous) document with a body in the active
    /// document's space, in tree order.
    fn step_document(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let docs = {
            let p = &self.project.project;
            let space = self
                .active
                .and_then(|a| p.node(a).ok())
                .map(|n| n.space())
                .unwrap_or(self.space);
            let mut docs = Vec::new();
            p.walk(p.root(space), &mut |id, n| {
                if n.kind().has_body() {
                    docs.push(id);
                }
            });
            docs
        };
        let cur = self.active.and_then(|a| docs.iter().position(|d| *d == a));
        let Some(next) = step(cur, delta, docs.len()) else {
            return;
        };
        let id = docs[next];
        self.open_node(id, window, cx);
        self.sidebar.update(cx, |s, cx| s.follow(id, cx));
    }

    fn next_document(&mut self, _: &NextDocument, window: &mut Window, cx: &mut Context<Self>) {
        self.step_document(1, window, cx);
    }

    fn prev_document(&mut self, _: &PrevDocument, window: &mut Window, cx: &mut Context<Self>) {
        self.step_document(-1, window, cx);
    }

    fn focus_sidebar(&mut self, _: &FocusSidebar, window: &mut Window, cx: &mut Context<Self>) {
        self.open_panel(Side::Left, window, cx);
        self.sidebar.update(cx, |s, cx| s.focus_tree(window, cx));
    }

    fn space_shortcut(&mut self, space: Space, window: &mut Window, cx: &mut Context<Self>) {
        self.open_panel(Side::Left, window, cx);
        self.go_to_space(space, window, cx);
    }

    /// Show `space` in the sidebar and, from Home or Settings, its last open
    /// page in the centre.
    fn go_to_space(&mut self, space: Space, window: &mut Window, cx: &mut Context<Self>) {
        self.set_space(space, cx);
        self.sidebar.update(cx, |s, cx| s.clear_search(window, cx));
        if self.active.is_some() {
            return;
        }
        if let Some(id) = last_page(&self.project.project, &self.recent, space) {
            self.show_node(id, window, cx);
            return;
        }
        self.covered = self.fixed_in_front().is_some();
        self.layout_changed(cx);
        self.empty.update(cx, |e, cx| e.focus(window, cx));
        cx.notify();
    }

    // ----- quick open --------------------------------------------------------

    fn quick_open(&mut self, _: &QuickOpen, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(q) = &self.quick_open {
            q.input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Jump to a chapter, character or note…"));
        input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => {
                if let Some(q) = &mut this.quick_open {
                    q.selected = 0;
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.quick_open_confirm(window, cx),
            _ => {}
        });
        let current = self.project.dir();
        let projects = projects::known_projects(cx)
            .into_iter()
            .filter(|k| Some(&k.dir) != current)
            .collect();
        self.quick_open = Some(QuickOpenState {
            input,
            selected: 0,
            projects,
            _sub: sub,
        });
        cx.notify();
    }

    fn close_quick_open(&mut self, _: &CloseQuickOpen, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_open.take().is_some() {
            self.focus_active(window, cx);
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    /// Nodes and commands matching the query. Nodes whose title starts with
    /// the first word come first, then other matches in tree order, then a
    /// few matching commands. A `>` prefix lists commands only.
    fn quick_open_hits(&self, cx: &App) -> Vec<QuickOpenHit> {
        let raw = self
            .quick_open
            .as_ref()
            .map(|q| q.input.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let (actions_only, query) = match raw.strip_prefix('>') {
            Some(rest) => (true, rest.trim().to_string()),
            None => (false, raw),
        };
        let terms: Vec<&str> = query.split_whitespace().collect();

        let has_editor = self.active.is_some_and(|id| self.editors.contains_key(&id));
        let mut actions: Vec<(u8, QuickOpenHit)> = Vec::new();
        if actions_only || !terms.is_empty() {
            for (group, label, action) in palette_actions(has_editor, self.project.read_only()) {
                if let Some(rank) = match_rank(label, &query, &terms) {
                    actions.push((rank, QuickOpenHit::Action { group, label, action }));
                }
            }
            // Other projects match on their name, so "dune" switches to Dune.
            for known in self.quick_open.iter().flat_map(|q| q.projects.iter()) {
                if let Some(rank) = match_rank(&known.name, &query, &terms) {
                    actions.push((rank, QuickOpenHit::Project(known.clone())));
                }
            }
            actions.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
        }
        if actions_only {
            let mut out: Vec<QuickOpenHit> = actions.into_iter().map(|(_, h)| h).collect();
            out.truncate(QUICK_OPEN_LIMIT);
            return out;
        }

        let p = &self.project.project;
        let mut ranked: Vec<(u8, usize, QuickOpenHit)> = Vec::new();
        for (order, id) in p.items().into_iter().enumerate() {
            let Ok(n) = p.node(id) else { continue };
            let title = p.display_title(id);
            let kind = n.kind();
            let other_names = || {
                if kind == NodeKind::Entity {
                    n.aliases()
                } else {
                    Vec::new()
                }
            };
            let Some((rank, also_called)) = best_name(&title, other_names, &query, &terms) else {
                continue;
            };
            ranked.push((
                rank,
                order,
                QuickOpenHit::Node {
                    id,
                    title,
                    also_called,
                    space: n.space(),
                    has_body: p.text_node(id).is_some(),
                },
            ));
        }
        ranked.sort_by_key(|(rank, order, _)| (std::cmp::Reverse(*rank), *order));
        let n_actions = actions.len().min(QUICK_OPEN_MIXED_ACTIONS);
        let mut out: Vec<QuickOpenHit> = ranked.into_iter().map(|(_, _, h)| h).collect();
        out.truncate(QUICK_OPEN_LIMIT - n_actions);
        out.extend(actions.into_iter().take(n_actions).map(|(_, h)| h));
        out
    }

    fn quick_open_move(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.quick_open_hits(cx).len();
        if let Some(q) = &mut self.quick_open {
            if n > 0 {
                q.selected = (q.selected as isize + delta).rem_euclid(n as isize) as usize;
            }
        }
        cx.notify();
    }

    fn quick_open_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.quick_open.as_ref().map(|q| q.selected) else {
            return;
        };
        let mut hits = self.quick_open_hits(cx);
        if sel >= hits.len() {
            return;
        }
        let (id, space, has_body) = match hits.swap_remove(sel) {
            QuickOpenHit::Action { action, .. } => {
                self.quick_open = None;
                self.focus_active(window, cx);
                window.dispatch_action(action, cx);
                cx.notify();
                return;
            }
            QuickOpenHit::Project(known) => {
                self.quick_open = None;
                self.switch_project(known.dir, window, cx);
                return;
            }
            QuickOpenHit::Node {
                id, space, has_body, ..
            } => (id, space, has_body),
        };
        self.quick_open = None;
        self.jump_to(id, space, has_body, window, cx);
    }

    /// Go to a node chosen by title: open its body, or for a container show
    /// it in the sidebar.
    fn jump_to(&mut self, id: TreeID, space: Space, has_body: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.set_space(space, cx);
        self.sidebar.update(cx, |s, cx| s.reveal(id, cx));
        if has_body {
            self.open_node(id, window, cx);
        } else {
            self.open_panel(Side::Left, window, cx);
            self.sidebar.update(cx, |s, cx| s.focus_tree(window, cx));
        }
        cx.notify();
    }

    fn render_quick_open(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let q = self.quick_open.as_ref()?;
        let hits = self.quick_open_hits(cx);
        let selected = q.selected.min(hits.len().saturating_sub(1));
        let (accent, secondary, muted, border, popover) = {
            let t = cx.theme();
            (t.accent, t.secondary, t.muted_foreground, t.border, t.popover)
        };
        let empty = hits.is_empty();
        let rows: Vec<AnyElement> = hits
            .into_iter()
            .enumerate()
            .map(|(ix, hit)| {
                let (title, detail) = match &hit {
                    QuickOpenHit::Node {
                        id, title, also_called, ..
                    } => {
                        let what = describe::place_and_type(&self.project.project, *id);
                        let detail = match also_called {
                            Some(name) => format!("also called {name} · {what}"),
                            None => what,
                        };
                        (title.clone(), detail)
                    }
                    QuickOpenHit::Action { group, label, action } => {
                        let keys = shortcut(action.as_ref(), cx);
                        (format!("› {label}"), format!("{group}  {keys}").trim_end().to_string())
                    }
                    QuickOpenHit::Project(known) => (format!("› Switch to {}", known.name), "Project".to_string()),
                };
                h_flex()
                    .id(ElementId::Name(format!("qo-{ix}").into()))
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
                            .child(title),
                    )
                    .child(
                        div()
                            .max_w(relative(0.5))
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .flex_shrink_0()
                            .child(detail),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(q) = &mut this.quick_open {
                            q.selected = ix;
                        }
                        this.quick_open_confirm(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        Some(
            div()
                .id("quick-open-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .key_context(QUICK_OPEN_CONTEXT)
                .on_action(cx.listener(Self::close_quick_open))
                .on_action(cx.listener(|this, _: &QuickOpenUp, _, cx| this.quick_open_move(-1, cx)))
                .on_action(cx.listener(|this, _: &QuickOpenDown, _, cx| this.quick_open_move(1, cx)))
                // The input swallows plain up/down, so steer the list from the
                // raw key event before bindings are consulted.
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                    let k = &ev.keystroke;
                    let delta = match (k.key.as_str(), k.modifiers.control) {
                        ("up", _) | ("p", true) => -1,
                        ("down", _) | ("n", true) => 1,
                        _ => return,
                    };
                    this.quick_open_move(delta, cx);
                    cx.stop_propagation();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_quick_open(&CloseQuickOpen, window, cx)),
                )
                .child(
                    v_flex()
                        .id("quick-open")
                        .w(px(560.))
                        .max_w_full()
                        .mx_auto()
                        .mt(px(72.))
                        .p_2()
                        .gap_1()
                        .rounded_md()
                        .border_1()
                        .border_color(border)
                        .bg(popover)
                        .shadow_lg()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(Input::new(&q.input).small())
                        .children(rows)
                        .when(empty, |d| {
                            d.child(div().px_2().py_1().text_sm().text_color(muted).child("No matches."))
                        })
                        .child(
                            div()
                                .px_2()
                                .pt_1()
                                .text_xs()
                                .text_color(muted)
                                .child("Type a title to jump to it, or > for commands."),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Titles, aliases, or structure changed: refresh names everywhere and
    /// rebuild the index so backlinks and search see the new titles.
    fn on_tree_changed(&mut self, cx: &mut Context<Self>) {
        self.project.refresh_matcher();
        self.project.rebuild_index();
        let targets = self.project.link_targets();
        for panel in self.editors.values() {
            panel.update(cx, |p, cx| p.set_link_targets(targets.clone(), cx));
        }
        self.reference.update(cx, |r, cx| r.set_link_targets(targets, cx));
        self.sidebar.update(cx, |s, cx| {
            s.refresh_filter();
            cx.notify();
        });
        self.dock.update(cx, |_, cx| cx.notify());
        self.on_edited(cx);
    }

    /// Mark dirty and (re)start the autosave timer.
    fn on_edited(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        self.sync.update(cx, |m, _| m.note_edit());
        self.save_after(AUTOSAVE_DELAY, cx);
        cx.notify();
    }

    fn save_after(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |ws, cx| ws.save_now(cx)).ok();
        }));
    }

    /// Something worth telling the user once, shown in the status bar until
    /// the next save.
    pub fn set_notice(&mut self, notice: Option<String>) {
        self.notice = notice;
    }

    /// Autosave: the snapshot now, the JSON mirror at most every 30 s.
    fn save_now(&mut self, cx: &mut Context<Self>) {
        self.save_with(false, cx);
    }

    /// Save before the app restarts itself; `false` when that did not work.
    pub fn save_for_restart(&mut self, cx: &mut Context<Self>) -> bool {
        let saved = self.save_on_the_way_out(cx);
        if !saved {
            self.notice = Some("Could not save, so Wordy did not restart".into());
        }
        saved
    }

    /// Save for the last time, from outside the window's own events.
    fn save_on_the_way_out(&mut self, cx: &mut Context<Self>) -> bool {
        let handle = self.window_handle;
        handle
            .update(cx, |_, window, cx| self.commit_pending_fields(true, window, cx))
            .ok();
        self.save_with(true, cx)
    }

    /// Keep what is typed in a field that otherwise saves when it is left. Only
    /// for saves the writer asked for: an autosave would end their typing.
    fn commit_pending_fields(&self, leaving: bool, window: &mut Window, cx: &mut App) {
        self.sidebar.update(cx, |s, cx| {
            if leaving {
                // A question here would be a dialog in the way of the window closing.
                s.finish_rename(false, cx);
            } else {
                s.commit_rename(window, cx);
            }
        });
        self.reference.update(cx, |r, cx| r.flush(cx));
    }

    /// Save this window's project before quitting. When that fails, ask, and
    /// return `false`: the answer picks the quit up again.
    pub fn save_for_quit(this: &Entity<Self>, skip: &[EntityId], cx: &mut App) -> bool {
        if skip.contains(&this.entity_id()) || this.update(cx, |ws, cx| ws.save_on_the_way_out(cx)) {
            return true;
        }
        let leave = Leave::Quit { skip: skip.to_vec() };
        this.read(cx)
            .window_handle
            .update(cx, |_, window, cx| {
                window.activate_window();
                this.update(cx, |ws, cx| ws.ask_to_leave(leave, window, cx));
            })
            .is_err()
    }

    fn leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_pending_fields(true, window, cx);
        if self.save_with(true, cx) {
            self.finish_leaving(leave, window, cx);
        } else {
            self.ask_to_leave(leave, window, cx);
        }
    }

    fn finish_leaving(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        match leave {
            Leave::Close => window.remove_window(),
            Leave::Quit { skip } => app::quit(skip, cx),
            Leave::Switch(open) => self.open_project(open(), window, cx),
        }
    }

    fn ask_to_leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.asking_to_leave, true) {
            return;
        }
        let (verb, anyway) = leave.wording();
        let reason = self.save_problem.unwrap_or(SaveProblem::Unknown).reason();
        // macOS puts the space bar on the last button, so that one is harmless.
        let rx = window.prompt(
            PromptLevel::Warning,
            "Wordy can't save your latest changes.",
            Some(&format!(
                "{reason} If you {verb} now, Wordy will try to keep a copy of them and put them back when you next open this project."
            )),
            &["Try again", anyway, "Keep window open"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = rx.await;
            this.update_in(cx, |ws, window, cx| {
                ws.asking_to_leave = false;
                if answer == Ok(1) {
                    unsaved::keep(&ws.project.project);
                }
                match (answer, leave) {
                    (Ok(0), leave) => ws.leave(leave, window, cx),
                    (Ok(1), Leave::Quit { mut skip }) => {
                        skip.push(cx.entity_id());
                        ws.finish_leaving(Leave::Quit { skip }, window, cx);
                    }
                    (Ok(1), leave) => ws.finish_leaving(leave, window, cx),
                    _ => {}
                }
            })
            .ok();
        })
        .detach();
    }

    fn save_with(&mut self, mirror: bool, cx: &mut Context<Self>) -> bool {
        self.save_task = None;
        let p = &self.project.project;
        let result = if mirror { p.save_and_mirror() } else { p.save() };
        let saved = result.is_ok();
        match result {
            Ok(()) => {
                self.mark_saved();
                self.notice = None;
                for id in std::mem::take(&mut self.dirty_nodes) {
                    self.project.update_index_node(id);
                }
                self.sidebar.update(cx, |s, cx| {
                    s.refresh_filter();
                    cx.notify();
                });
                self.reference.update(cx, |_, cx| cx.notify());
                for panel in self.editors.values() {
                    panel.update(cx, |_, cx| cx.notify());
                }
                tracing::info!("saved");
                self.sync.update(cx, |m, _| {
                    m.project_saved();
                    m.cloud_rescan_assets();
                });
                if self.last_backup.map(|t| t.elapsed() >= BACKUP_INTERVAL).unwrap_or(true) {
                    self.backup_now();
                }
            }
            Err(e) => self.save_failed(&e, cx),
        }
        self.refresh_fixed_tabs(cx);
        self.save_layout(cx);
        cx.notify();
        saved
    }

    fn mark_saved(&mut self) {
        self.dirty = false;
        self.save_problem = None;
        self.last_saved = Some(chrono_time());
    }

    fn save_failed(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        tracing::error!("save failed: {e:#}");
        self.dirty = true;
        self.save_problem = Some(SaveProblem::of(e));
        self.save_after(SAVE_RETRY_DELAY, cx);
    }

    /// Copy the saved snapshot into `snapshots/` (pruned there).
    fn backup_now(&mut self) {
        let Some(dir) = self.project.dir().cloned() else {
            return;
        };
        match storage::backup(&dir) {
            Ok(Some(p)) => tracing::info!("backup written: {}", p.display()),
            Ok(None) => {}
            Err(e) => tracing::error!("backup failed: {e:#}"),
        }
        self.last_backup = Some(Instant::now());
    }

    /// Explicit save: everything on disk is current, mirror included.
    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_pending_fields(false, window, cx);
        self.save_with(true, cx);
        self.backup_now();
    }

    fn new_item(&mut self, _: &NewItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if !self.sidebar.read(cx).showing_settings() {
            self.open_panel(Side::Left, window, cx);
        }
        self.sidebar.update(cx, |s, cx| s.new_leaf(window, cx));
    }

    // ---- projects ---------------------------------------------------------

    /// Save this project, open `dir` in a window where this one is, and
    /// close this one. A folder that will not open leaves this window up
    /// with the reason in the status bar.
    fn switch_project(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_if_open(&dir, cx) {
            return;
        }
        if !storage::holds_project(&dir) {
            Prefs::forget_project(&dir, cx);
            self.notice = Some(format!(
                "{} is no longer a project folder; removed from the list",
                dir.display()
            ));
            cx.notify();
            return;
        }
        self.leave(Leave::Switch(Box::new(move || projects::open(&dir))), window, cx);
    }

    /// Bring the window that has `dir` open to the front, if one does.
    fn show_if_open(&self, dir: &Path, cx: &mut Context<Self>) -> bool {
        let has_it = |ws: &Self| ws.project.dir().is_some_and(|d| lock::same_folder(d, dir));
        if has_it(self) {
            return true;
        }
        let this = cx.entity_id();
        let window = updates::workspaces(cx)
            .into_iter()
            .filter(|ws| ws.entity_id() != this)
            .find(|ws| has_it(ws.read(cx)))
            .map(|ws| ws.read(cx).window_handle);
        window.is_some_and(|w| w.update(cx, |_, window, _| window.activate_window()).is_ok())
    }

    /// Replace this window with one showing `project`. The caller has saved.
    fn open_project(&mut self, project: anyhow::Result<Opened>, window: &mut Window, cx: &mut Context<Self>) {
        let project = match project {
            Ok(p) => p,
            Err(e) => {
                tracing::error!("open project: {e:#}");
                self.notice = Some(format!("Could not open the project: {e:#}"));
                cx.notify();
                return;
            }
        };
        self.new_project = None;
        let bounds = window.window_bounds();
        match app::open_project_window_at(project, None, Some(bounds), cx) {
            Ok(()) => window.remove_window(),
            Err(e) => {
                tracing::error!("open window: {e:#}");
                self.notice = Some(format!("Could not open a window: {e:#}"));
                cx.notify();
            }
        }
    }

    /// Show the name box in the title bar; Enter creates the project.
    pub fn begin_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Name for the new project"));
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                let name = input.read(cx).value().trim().to_string();
                this.finish_new_project(&name, window, cx);
            }
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        self.new_project = Some((input, sub));
        cx.notify();
    }

    fn cancel_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_project = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn finish_new_project(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if name.is_empty() {
            return;
        }
        let name = name.to_string();
        let create = move || projects::create_project(&name);
        self.leave(Leave::Switch(Box::new(create)), window, cx);
    }

    /// Pick a folder: an existing project opens, an empty folder becomes one.
    pub fn pick_project_folder(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        let handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            let dir = match rx.await {
                Ok(Ok(Some(mut paths))) if !paths.is_empty() => paths.swap_remove(0),
                Ok(Err(e)) => {
                    this.update(cx, |t, cx| {
                        t.notice = Some(format!("Could not open a folder dialog: {e:#}"));
                        cx.notify();
                    })
                    .ok();
                    return;
                }
                _ => return,
            };
            handle
                .update(cx, |_, window, cx| {
                    this.update(cx, |t, cx| {
                        if t.show_if_open(&dir, cx) {
                            return;
                        }
                        let open = move || projects::open_or_create_in(&dir);
                        t.leave(Leave::Switch(Box::new(open)), window, cx)
                    })
                    .ok();
                })
                .ok();
        })
        .detach();
    }

    /// The project name in the title bar: a menu of every project on this
    /// machine, plus new and open.
    fn render_project_menu(&self, name: String, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let current = self.project.dir().cloned();
        Button::new("project-menu")
            .ghost()
            .xsmall()
            .label(name)
            .dropdown_caret(true)
            .tooltip("Switch project")
            .dropdown_menu(move |mut menu, _, cx| {
                for known in projects::known_projects(cx) {
                    let is_current = Some(&known.dir) == current.as_ref();
                    let this = this.clone();
                    let dir = known.dir.clone();
                    menu = menu.item(PopupMenuItem::new(known.name).checked(is_current).on_click(
                        move |_, window, cx| {
                            this.update(cx, |w, cx| w.switch_project(dir.clone(), window, cx)).ok();
                        },
                    ));
                }
                let (t1, t2) = (this.clone(), this.clone());
                let dir = current.clone();
                menu.separator()
                    .item(PopupMenuItem::new("New project…").on_click(move |_, window, cx| {
                        t1.update(cx, |w, cx| w.begin_new_project(window, cx)).ok();
                    }))
                    .item(PopupMenuItem::new("Open project…").on_click(move |_, window, cx| {
                        t2.update(cx, |w, cx| w.pick_project_folder(window, cx)).ok();
                    }))
                    .separator()
                    .item(PopupMenuItem::new(SHOW_IN_FILE_MANAGER).on_click(move |_, _, cx| {
                        if let Some(dir) = &dir {
                            cx.reveal_path(dir);
                        }
                    }))
            })
    }

    /// The name box for a new project, beside the project menu.
    fn render_new_project(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (input, _) = self.new_project.as_ref()?;
        Some(
            h_flex()
                .items_center()
                .gap_1()
                .ml_2()
                .child(div().w(px(240.)).child(Input::new(input).small()))
                .child(
                    Button::new("new-project-create")
                        .primary()
                        .xsmall()
                        .label("Create")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let name = this
                                .new_project
                                .as_ref()
                                .map(|(i, _)| i.read(cx).value().trim().to_string())
                                .unwrap_or_default();
                            this.finish_new_project(&name, window, cx);
                        })),
                )
                .child(
                    Button::new("new-project-cancel")
                        .ghost()
                        .xsmall()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, window, cx| this.cancel_new_project(window, cx))),
                ),
        )
    }

    /// One rail entry: an icon button with an accent bar on its left edge
    /// when it is the current space, so the active one reads at a glance.
    fn rail_item(active: bool, button: Button, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .w_full()
            .items_center()
            .child(div().w(px(3.)).h(px(22.)).rounded_r_sm().bg(if active {
                theme.primary
            } else {
                gpui::transparent_black()
            }))
            .child(div().flex_1().flex().justify_center().child(button))
            .child(div().w(px(3.)))
    }

    fn render_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let spaces = [
            (
                "rail-manuscript",
                with_shortcut("Manuscript", &SpaceManuscript, cx),
                IconName::BookOpen,
                Space::Manuscript,
            ),
            (
                "rail-world",
                with_shortcut("World", &SpaceWorld, cx),
                IconName::Globe,
                Space::World,
            ),
            (
                "rail-notes",
                with_shortcut("Notes", &SpaceNotes, cx),
                IconName::FileText,
                Space::Notes,
            ),
        ];
        let current = self.current_tab();
        let home_active = current == Some(Tab::Home);
        let settings_active = current == Some(Tab::Settings);
        let dark = cx.theme().mode.is_dark();
        v_flex()
            .w(RAIL_WIDTH)
            .h_full()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .py_2()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().border)
            .child(Self::rail_item(
                home_active,
                Button::new("rail-home")
                    .ghost()
                    .icon(IconName::LayoutDashboard)
                    .tooltip(with_shortcut("Home", &ShowHome, cx))
                    .toggled(home_active)
                    .on_click(cx.listener(|this, _, window, cx| this.show_home(window, cx))),
                cx,
            ))
            .child(div().h(px(8.)))
            .children(spaces.into_iter().map(|(id, label, icon, space)| {
                let active = self.space == space && !home_active && !settings_active;
                Self::rail_item(
                    active,
                    Button::new(id)
                        .ghost()
                        .icon(icon)
                        .tooltip(label)
                        .toggled(active)
                        .on_click(cx.listener(move |this, _, window, cx| this.go_to_space(space, window, cx))),
                    cx,
                )
            }))
            .child(div().flex_1())
            .child(Self::rail_item(
                settings_active,
                Button::new("rail-settings")
                    .ghost()
                    .icon(IconName::Settings)
                    .tooltip(with_shortcut(
                        "Settings: account, export and appearance",
                        &ShowSettings,
                        cx,
                    ))
                    .toggled(settings_active)
                    .on_click(cx.listener(|this, _, window, cx| this.show_settings(None, window, cx))),
                cx,
            ))
            .child(Self::rail_item(
                false,
                Button::new("rail-theme")
                    .ghost()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .tooltip(with_shortcut(
                        if dark {
                            "Switch to light theme"
                        } else {
                            "Switch to dark theme"
                        },
                        &app::ToggleTheme,
                        cx,
                    ))
                    .on_click(|_, window, cx| app::toggle_theme(window, cx)),
                cx,
            ))
    }

    fn status_words(&self, cx: &App) -> String {
        let page = self
            .active
            .and_then(|id| self.editors.get(&id))
            .map(|panel| words_label(panel.read(cx).word_count(cx)));
        let book = self.project.project.manuscript_word_count() as usize;
        let book = format!("{} in the book", words_label(book));
        page.into_iter().chain([book]).collect::<Vec<_>>().join("  ·  ")
    }
}

pub fn words_label(n: usize) -> String {
    count(n, "word")
}

fn chrono_time() -> String {
    wordy_doc::chrono::Local::now().format("%H:%M").to_string()
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.project.project.name();
        let save_state = if self.project.read_only() {
            "view only".to_string()
        } else if self.dirty {
            "unsaved".to_string()
        } else {
            match &self.last_saved {
                Some(t) => format!("saved {t}"),
                None => String::new(),
            }
        };
        let words = self.status_words(cx);
        let cloud = self.sync.read(cx).cloud_sync_short();
        let recovered = self
            .project
            .project
            .recovered_from()
            .and_then(|p| p.file_name())
            .map(|n| {
                format!(
                    "recovered from backup {}; the damaged file was kept next to it",
                    n.to_string_lossy()
                )
            });
        let notice = self.notice.clone();
        let update = updates::ready(cx);
        let sync_problem = self.sync.read(cx).sync_problem();
        let focus_mode = self.focus_mode;

        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::toggle_reference))
            .on_action(cx.listener(Self::search_project))
            .on_action(cx.listener(Self::on_show_home))
            .on_action(cx.listener(Self::on_show_settings))
            .on_action(cx.listener(Self::on_export_book))
            .on_action(cx.listener(|this, _: &ShowShortcuts, window, cx| {
                this.show_settings(Some(Section::Shortcuts), window, cx)
            }))
            .on_action(cx.listener(Self::toggle_focus_mode))
            .on_action(cx.listener(Self::leave_focus_mode))
            .on_action(cx.listener(Self::toggle_typewriter))
            .when(!self.project.read_only(), |d| {
                d.on_action(cx.listener(Self::new_item))
                    .on_action(cx.listener(Self::toggle_spellcheck))
                    .on_action(cx.listener(|this, _: &input::Undo, window, cx| this.travel(Way::Back, window, cx)))
                    .on_action(cx.listener(|this, _: &input::Redo, window, cx| this.travel(Way::Forward, window, cx)))
                    // Closing the last page leaves the cursor in this box, which has nothing to undo while empty.
                    .capture_action(cx.listener(|this, _: &input::Undo, window, cx| {
                        if this.empty.read(cx).is_untouched(window, cx) {
                            cx.stop_propagation();
                            this.travel(Way::Back, window, cx)
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &input::Redo, window, cx| {
                        if this.empty.read(cx).is_untouched(window, cx) {
                            cx.stop_propagation();
                            this.travel(Way::Forward, window, cx)
                        }
                    }))
                    // The page would take these itself, without regard to the rest of the book.
                    .capture_action(cx.listener(|this, _: &wordy_editor::Undo, window, cx| {
                        cx.stop_propagation();
                        this.travel(Way::Back, window, cx)
                    }))
                    .capture_action(cx.listener(|this, _: &wordy_editor::Redo, window, cx| {
                        cx.stop_propagation();
                        this.travel(Way::Forward, window, cx)
                    }))
            })
            .on_action(cx.listener(Self::quick_open))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::next_document))
            .on_action(cx.listener(Self::prev_document))
            .on_action(cx.listener(Self::focus_sidebar))
            .on_action(cx.listener(|this, _: &NewProject, window, cx| this.begin_new_project(window, cx)))
            .on_action(cx.listener(|this, _: &OpenProjectFolder, window, cx| this.pick_project_folder(window, cx)))
            .on_action(
                cx.listener(|this, _: &SpaceManuscript, window, cx| this.space_shortcut(Space::Manuscript, window, cx)),
            )
            .on_action(cx.listener(|this, _: &SpaceWorld, window, cx| this.space_shortcut(Space::World, window, cx)))
            .on_action(cx.listener(|this, _: &SpaceNotes, window, cx| this.space_shortcut(Space::Notes, window, cx)))
            .on_action(|_: &ToggleTheme, window, cx| app::toggle_theme(window, cx))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div().flex_shrink_0().group("top-edge").child(
                    TitleBar::new()
                        // Linux draws its own close button, which skips `on_window_should_close`.
                        .on_close_window(cx.listener(|this, _, window, cx| this.leave(Leave::Close, window, cx)))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap_1()
                                .px_2()
                                .child(div().text_sm().child("Wordy"))
                                .child(div().text_sm().text_color(cx.theme().muted_foreground).child("—"))
                                .child(self.render_project_menu(name, cx))
                                .children(self.render_new_project(cx))
                                .when(focus_mode, |d| {
                                    d.child(div().flex_1()).child(
                                        div()
                                            .flex_shrink_0()
                                            .invisible()
                                            .group_hover("top-edge", |s| s.visible())
                                            .child(
                                                Button::new("leave-focus")
                                                    .ghost()
                                                    .xsmall()
                                                    .label("Leave focus (Esc)")
                                                    .tab_stop(false)
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.set_focus_mode(false, window, cx)
                                                    })),
                                            ),
                                    )
                                }),
                        ),
                ),
            )
            .children(self.save_problem.map(|problem| {
                div()
                    .w_full()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .text_sm()
                    .bg(cx.theme().danger)
                    .text_color(cx.theme().danger_foreground)
                    .child(format!(
                        "Wordy can't save your latest changes. Keep this window open. {}",
                        problem.reason()
                    ))
            }))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .when(!focus_mode, |d| d.child(self.render_rail(cx)))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.dock.clone())
                            .children(self.render_message(cx))
                            .children(self.render_quick_open(cx)),
                    ),
            )
            .when(!focus_mode, |d| {
                d.child(
                    // One flex row rather than StatusBar's left/right regions so
                    // the messages are the only thing that ever gets truncated.
                    StatusBar::new().child(
                        h_flex()
                            .w_full()
                            .gap_3()
                            .text_xs()
                            .child(div().flex_shrink_0().whitespace_nowrap().child(words))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_3()
                                    .justify_end()
                                    .children(
                                        recovered.map(|r| div().truncate().text_color(cx.theme().danger).child(r)),
                                    )
                                    .children(notice.map(|n| div().truncate().text_color(cx.theme().primary).child(n))),
                            )
                            .children(update.map(|version| {
                                div()
                                    .id("status-update")
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .text_color(cx.theme().primary)
                                    .hover(|s| s.underline())
                                    .child(format!("Restart to update to {version}"))
                                    .on_click(|_, _, cx| updates::restart(cx))
                            }))
                            .children(sync_problem.map(|reason| {
                                div()
                                    .id("status-sync-problem")
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .text_color(cx.theme().danger)
                                    .hover(|s| s.underline())
                                    .child(reason)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show_settings(Some(Section::Account), window, cx)
                                    }))
                            }))
                            .children(
                                [cloud.map(String::from), Some(save_state)]
                                    .into_iter()
                                    .flatten()
                                    .map(|state| {
                                        div()
                                            .flex_shrink_0()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(state)
                                    }),
                            ),
                    ),
                )
            })
    }
}

/// Where an old name is used, for the question after a rename.
fn places(uses: usize, outside_book: bool) -> String {
    let also = if outside_book {
        ", counting your notes and World"
    } else {
        ""
    };
    format!("{}{also}", count(uses, "place"))
}

#[cfg(test)]
mod tests {
    use anyhow::Context as _;
    use std::io::{Error, ErrorKind};

    use super::{
        best_name, last_page, page_to_write, palette_actions, places, step, words_label, NodeKind, Project,
        SaveProblem, Space,
    };

    #[test]
    fn word_counts_agree_with_their_number() {
        assert_eq!(words_label(0), "0 words");
        assert_eq!(words_label(1), "1 word");
        assert_eq!(words_label(2), "2 words");
        assert_eq!(words_label(81_204), "81,204 words");
    }

    #[test]
    fn a_reader_is_offered_no_command_that_writes() {
        let kept: Vec<&str> = palette_actions(true, true)
            .into_iter()
            .filter(|(group, ..)| !matches!(*group, "Go" | "View"))
            .map(|(_, label, _)| label)
            .collect();
        assert_eq!(
            kept,
            [
                "Search the project",
                "Save now",
                "Export book…",
                "New project…",
                "Open project…",
                "Find",
                "Next match",
                "Previous match",
                "Select all",
                "Show or hide resolved comments",
                "Show the card for the name at the cursor",
            ]
        );
        assert_eq!(palette_actions(true, false).len(), 46);
    }

    #[test]
    fn a_space_remembers_its_own_last_page() {
        let p = Project::new_in_memory("t").unwrap();
        let scene = |title| {
            p.create_node(p.root(Space::Manuscript), NodeKind::Scene, title)
                .unwrap()
        };
        let (dawn, dusk) = (scene("Dawn"), scene("Dusk"));
        let ada = p.create_node(p.root(Space::World), NodeKind::Entity, "Ada").unwrap();

        let recent = [dusk, dawn, ada];
        assert_eq!(last_page(&p, &recent, Space::Manuscript), Some(dawn));
        assert_eq!(last_page(&p, &recent, Space::World), Some(ada));
        assert_eq!(last_page(&p, &recent, Space::Notes), None);
        assert_eq!(last_page(&p, &[], Space::Manuscript), None);
    }

    #[test]
    fn home_goes_back_to_the_writing() {
        let p = Project::new_in_memory("Book").unwrap();
        assert_eq!(page_to_write(&p, &[]), None);
        let root = p.root(Space::Manuscript);
        let [one, two, three] =
            ["One", "Two", "Three"].map(|title| p.create_node(root, NodeKind::Scene, title).unwrap());
        assert_eq!(page_to_write(&p, &[]), Some(one));
        p.node(two).unwrap().body().unwrap().insert(0, "Rain.").unwrap();
        assert_eq!(page_to_write(&p, &[]), Some(two));
        assert_eq!(page_to_write(&p, &[two, three]), Some(three));
    }

    #[test]
    fn a_book_of_empty_chapters_has_no_page_to_go_on_with() {
        let p = Project::new_in_memory("t").unwrap();
        let root = p.root(Space::Manuscript);
        p.create_node(root, NodeKind::Chapter, "One").unwrap();
        assert_eq!(page_to_write(&p, &[]), None);
        let page = p.create_chapter(root).unwrap();
        assert_eq!(page_to_write(&p, &[]), p.page_scene(page));
    }

    #[test]
    fn next_and_previous_stop_at_the_ends() {
        assert_eq!(step(Some(0), 1, 3), Some(1));
        assert_eq!(step(Some(2), 1, 3), None);
        assert_eq!(step(Some(0), -1, 3), None);
        assert_eq!(step(None, 1, 3), Some(0));
        assert_eq!(step(None, -1, 3), Some(2));
        assert_eq!(step(None, 1, 0), None);
        assert_eq!(step(None, -1, 0), None);
    }

    #[test]
    fn a_rename_says_how_much_would_change() {
        assert_eq!(places(1, false), "1 place");
        assert_eq!(places(12, false), "12 places");
        assert_eq!(places(5, true), "5 places, counting your notes and World");
    }

    #[test]
    fn a_failed_save_says_why_when_the_error_does() {
        let problem = |kind| {
            let e = Err::<(), _>(Error::from(kind))
                .context("writing project.tmp")
                .unwrap_err();
            SaveProblem::of(&e.context("save"))
        };
        assert_eq!(problem(ErrorKind::StorageFull), SaveProblem::DiskFull);
        assert_eq!(problem(ErrorKind::PermissionDenied), SaveProblem::NoPermission);
        assert_eq!(problem(ErrorKind::ReadOnlyFilesystem), SaveProblem::NoPermission);
        assert_eq!(problem(ErrorKind::NotFound), SaveProblem::Unknown);
        assert_eq!(SaveProblem::of(&anyhow::anyhow!("export failed")), SaveProblem::Unknown);
    }

    #[test]
    fn quick_open_matches_other_names_and_says_which() {
        let find = |query: &str| {
            let terms: Vec<&str> = query.split_whitespace().collect();
            let names = || vec!["Tom".to_string(), "The Ferryman".to_string()];
            best_name("Thomas Reed", names, query, &terms)
        };
        assert_eq!(find("tho"), Some((3, None)));
        assert_eq!(find("tom"), Some((3, Some("Tom".into()))));
        assert_eq!(find("ferry"), Some((2, Some("The Ferryman".into()))));
        assert_eq!(find("reed"), Some((2, None)));
        assert_eq!(find("thrd"), Some((1, None)), "the title still matches fuzzily");
        assert_eq!(find("frym"), None, "other names do not");
        assert_eq!(find(""), Some((1, None)));
    }
}
