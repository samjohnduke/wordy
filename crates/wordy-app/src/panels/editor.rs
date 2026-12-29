//! Editor tab: hosts one `ProseEditor` bound to a node's body, plus the
//! find/replace bar.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{
    h_flex, v_flex, ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::loro::LoroText;
use wordy_doc::momentum::parse_goal;
use wordy_doc::{storage, Block, Highlight, NodeKind, Project, Status, TreeID, Version};
use wordy_editor::CursorMarks;
use wordy_editor::{
    AddComment, ClearFormatting, EditorEvent, InsertLink, InsertSceneBreak, LinkTarget, ProseEditor, SetHeading1,
    SetHeading2, SetHeading3, SetParagraph, SetQuote, ShowNameCard, ToggleBold, ToggleHighlight, ToggleItalic,
    ToggleSmallCaps, ToggleStrike, ToggleUnderline,
};
use wordy_export::{SnippetOptions, SnippetSize};

use crate::app::{CloseFind, CloseTab, Find, FindNext, FindPrev, Replace, SharedProject, EDITOR_PANEL_CONTEXT};
use crate::describe::grouped;
use crate::layout::ScenePosition;
use crate::menus;
use crate::panels::bar::{bar, Part, BOX_CONTEXT};
use crate::panels::card::NameCard;
use crate::panels::fields;

pub enum EditorPanelEvent {
    /// The body changed.
    Edited,
    /// This tab became the displayed one in its group.
    Activated,
    /// The tab was closed.
    Closed,
    /// Open the sheet of a name in the text.
    OpenLink(TreeID),
    /// Keep a name's sheet in the reference pane.
    KeepOpen(TreeID),
    /// A word was added to the custom dictionary.
    DictionaryChanged(String),
    /// Status, goal, tags, or versions changed (metadata, not the body).
    MetaChanged,
    /// Show a saved version read-only in the reference pane.
    ViewVersion(Version),
}

struct FindBar {
    find: Entity<InputState>,
    replace: Entity<InputState>,
    show_replace: bool,
    _subs: Vec<Subscription>,
}

/// The inputs behind a scene or note's word goal, tags and versions.
struct MetaBar {
    goal: Entity<InputState>,
    /// Text as last loaded or saved, so leaving an untouched field cannot undo a synced change.
    goal_saved: String,
    goal_error: Option<&'static str>,
    tag: Entity<InputState>,
    /// Inline label input while saving a version.
    version_label: Option<(Entity<InputState>, Subscription)>,
    _subs: Vec<Subscription>,
}

pub struct EditorPanel {
    project: SharedProject,
    node: Option<TreeID>,
    editor: Option<Entity<ProseEditor>>,
    meta: Option<MetaBar>,
    find: Option<FindBar>,
    /// The card about the name the editor is pointing out.
    card: Option<NameCard>,
    /// Transient message over the page (e.g. "Snippet copied").
    notice: Option<String>,
    _notice_task: Option<Task<()>>,
    /// Focus mode hides the bar and dims paragraphs away from the caret.
    focus_mode: bool,
    /// The only tab in the centre, so the tab bar needs its own close button.
    sole_tab: bool,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EditorPanel {
    pub fn open(
        project: SharedProject,
        id: TreeID,
        body: LoroText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let doc = project.project.doc.clone();
        let editor = cx.new(|cx| ProseEditor::new(doc, body, cx));
        editor.update(cx, |e, cx| {
            e.spellcheck = project.project.spellcheck();
            e.set_comments(project.project.comments(), id.to_string());
            e.set_self_id(Some(id));
            e.set_read_only(project.read_only());
            e.set_link_targets(project.link_targets(), cx);
            e.name_cards = true;
        });
        let sub = cx.subscribe(&editor, |this, _, ev: &EditorEvent, cx| match ev {
            EditorEvent::Edited => cx.emit(EditorPanelEvent::Edited),
            EditorEvent::OpenLink(id) => cx.emit(EditorPanelEvent::OpenLink(*id)),
            EditorEvent::DictionaryChanged(w) => cx.emit(EditorPanelEvent::DictionaryChanged(w.clone())),
            // The toolbar reflects the style at the caret.
            EditorEvent::SelectionChanged => cx.notify(),
            EditorEvent::NameCardChanged => this.update_name_card(cx),
        });
        let subs = vec![
            sub,
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.dismiss_name_card(cx);
                }
            }),
            // Keys reach other views too (the palette, the find bar), and
            // each of them means the author has moved on.
            cx.observe_keystrokes(|this, ev, _, cx| {
                let toggled = ev.action.as_ref().is_some_and(|a| a.partial_eq(&ShowNameCard));
                if !toggled {
                    this.dismiss_name_card(cx);
                }
            }),
        ];
        let is_entity = project
            .project
            .node(id)
            .map(|n| n.kind() == NodeKind::Entity)
            .unwrap_or(false);
        let meta = (!is_entity).then(|| {
            let node = project.project.node(id).ok();
            let goal_seed = node
                .as_ref()
                .and_then(|n| n.word_goal())
                .map(|g| g.to_string())
                .unwrap_or_default();
            let goal = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(goal_seed.clone())
                    .placeholder("goal")
            });
            let tag = cx.new(|cx| InputState::new(window, cx).placeholder("+ tag"));
            let s1 = cx.subscribe_in(&goal, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.save_goal(window, cx);
                }
            });
            let s2 = cx.subscribe_in(&tag, window, move |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    let v = input.read(cx).value().trim().trim_start_matches('#').to_lowercase();
                    if !v.is_empty() && !this.project.read_only() {
                        if let Ok(node) = this.project.project.node(id) {
                            if let Err(e) = node.add_tag(&v) {
                                tracing::error!("add tag: {e:#}");
                            }
                        }
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                        this.meta_changed(cx);
                    }
                }
            });
            MetaBar {
                goal,
                goal_saved: goal_seed,
                goal_error: None,
                tag,
                version_label: None,
                _subs: vec![s1, s2],
            }
        });
        Self {
            project,
            node: Some(id),
            editor: Some(editor),
            meta,
            find: None,
            card: None,
            notice: None,
            _notice_task: None,
            focus_mode: false,
            sole_tab: false,
            focus: cx.focus_handle(),
            _subs: subs,
        }
    }

    pub fn set_spellcheck(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(e) = &self.editor {
            e.update(cx, |e, cx| e.set_spellcheck(on, cx));
        }
    }

    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| {
                e.set_read_only(read_only);
                e.rescan_spelling(cx);
                cx.notify();
            });
        }
        if let Some(meta) = self.meta.as_mut().filter(|_| read_only) {
            meta.version_label = None;
        }
        cx.notify();
    }

    /// Re-run the spellchecker (the custom dictionary changed).
    pub fn rescan_spelling(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.rescan_spelling(cx));
        }
    }

    /// Select `len` code points at `offset` and scroll them into view.
    pub fn reveal(&mut self, offset: usize, len: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.select_range(offset..offset + len, cx));
        }
        self.focus_editor(window, cx);
        cx.notify();
    }

    // ----- meta bar --------------------------------------------------------

    fn meta_changed(&mut self, cx: &mut Context<Self>) {
        self.project.project.commit_meta();
        cx.emit(EditorPanelEvent::MetaChanged);
        cx.notify();
    }

    fn refresh_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(meta), Some(id)) = (&mut self.meta, self.node) else {
            return;
        };
        let Ok(node) = self.project.project.node(id) else {
            return;
        };
        let now = node.word_goal().map(|g| g.to_string()).unwrap_or_default();
        let read_only = self.project.read_only();
        if fields::show_unless_edited(&meta.goal, &mut meta.goal_saved, now, read_only, window, cx) {
            meta.goal_error = None;
        }
    }

    /// Save the goal if it was typed but not yet left. One that makes no sense keeps its old value.
    pub fn save_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let (Some(meta), Some(id)) = (&mut self.meta, self.node) else {
            return;
        };
        let text = meta.goal.read(cx).value().trim().to_string();
        meta.goal_error = None;
        cx.notify();
        if text == meta.goal_saved {
            return;
        }
        let goal = match parse_goal(&text) {
            Ok(goal) => goal,
            Err(help) => {
                meta.goal_error = Some(help);
                return;
            }
        };
        let saved = goal.map(|g| g.to_string()).unwrap_or_default();
        meta.goal_saved = saved.clone();
        meta.goal.update(cx, |s, cx| s.set_value(saved, window, cx));
        if let Ok(node) = self.project.project.node(id) {
            if let Err(e) = node.set_word_goal(goal) {
                tracing::error!("word goal: {e:#}");
            }
        }
        self.meta_changed(cx);
    }

    fn set_status(&mut self, status: Status, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Some(node) = self.node.and_then(|id| self.project.project.node(id).ok()) {
            if let Err(e) = node.set_status(status) {
                tracing::error!("status: {e:#}");
            }
        }
        self.meta_changed(cx);
    }

    fn remove_tag(&mut self, tag: &str, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Some(node) = self.node.and_then(|id| self.project.project.node(id).ok()) {
            if let Err(e) = node.remove_tag(tag) {
                tracing::error!("remove tag: {e:#}");
            }
        }
        self.meta_changed(cx);
    }

    /// Show `text` over the page for a few seconds.
    fn notify_user(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.notice = Some(text.into());
        cx.notify();
        self._notice_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
            this.update(cx, |t, cx| {
                t.notice = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// The selection, or the paragraph under the caret when nothing is selected.
    fn snippet_text(&self, cx: &App) -> Option<String> {
        let editor = self.editor.as_ref()?.read(cx);
        let selected = editor.selected_text();
        if !selected.trim().is_empty() {
            return Some(selected);
        }
        let paras = editor.paragraphs();
        let pos = paras.locate(editor.selection().head);
        let text = paras.get(pos.para)?.text.clone();
        if text.trim().is_empty() {
            None
        } else {
            Some(text)
        }
    }

    /// Render the selection (or caret paragraph) as a PNG card, copy it to
    /// the clipboard and save it under the project's `exports/` folder.
    fn make_snippet(&mut self, size: SnippetSize, dark: bool, cx: &mut Context<Self>) {
        let Some(text) = self.snippet_text(cx) else {
            self.notify_user("Select some text first", cx);
            return;
        };
        let settings = self.project.project.settings_map();
        let get = |k: &str| match settings.get(k) {
            Some(wordy_doc::loro::ValueOrContainer::Value(wordy_doc::loro::LoroValue::String(s))) if !s.is_empty() => {
                Some(s.to_string())
            }
            _ => None,
        };
        let title = get("export.title").unwrap_or_else(|| self.project.project.name());
        let attribution = match get("export.author") {
            Some(a) => format!("{title} · {a}"),
            None => title,
        };
        let opts = SnippetOptions {
            size,
            dark,
            attribution,
        };
        let out_dir = self.project.dir().map(|d| d.join("exports"));
        let stamp = wordy_doc::chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        self.notify_user("Making the picture…", cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let png = wordy_export::snippet::render(&text, &opts)?;
                    let mut saved = None;
                    if let Some(dir) = out_dir {
                        std::fs::create_dir_all(&dir)?;
                        let path = dir.join(format!("snippet-{stamp}.png"));
                        storage::write_atomic(&path, &png)?;
                        saved = Some(path);
                    }
                    Ok::<_, anyhow::Error>((png, saved))
                })
                .await;
            this.update(cx, |t, cx| match result {
                Ok((png, saved)) => {
                    copy_png(png, cx);
                    let msg = match saved {
                        Some(p) => format!(
                            "Picture copied, and saved in the project's exports folder as {}",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        None => "Picture copied".to_string(),
                    };
                    t.notify_user(msg, cx);
                }
                Err(e) => t.notify_user(format!("Could not make the picture: {e:#}"), cx),
            })
            .ok();
        })
        .detach();
    }

    fn begin_save_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let Some(meta) = self.meta.as_mut() else {
            return;
        };
        let seed = format!("Version {}", wordy_doc::chrono::Local::now().format("%b %-d %H:%M"));
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(seed)
                .placeholder("Version name")
        });
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                let label = input.read(cx).value().trim().to_string();
                this.save_version(&label, cx);
            }
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        meta.version_label = Some((input, sub));
        cx.notify();
    }

    fn save_version(&mut self, label: &str, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let Some(id) = self.node else { return };
        let label = if label.is_empty() { "Version" } else { label };
        match self.project.project.save_version(id, label) {
            Ok(v) => tracing::info!("saved version {} ({})", v.label, v.id),
            Err(e) => tracing::error!("save version: {e:#}"),
        }
        if let Some(meta) = self.meta.as_mut() {
            meta.version_label = None;
        }
        self.meta_changed(cx);
    }

    fn cancel_save_version(&mut self, cx: &mut Context<Self>) {
        if let Some(meta) = self.meta.as_mut() {
            meta.version_label = None;
        }
        cx.notify();
    }

    /// The selection as Loro cursors, for `reload_keeping`.
    pub fn cursor_marks(&self, cx: &App) -> Option<CursorMarks> {
        self.editor.as_ref().map(|e| e.read(cx).cursor_marks())
    }

    /// Reload the body; with `marks`, the caret stays on the same text even
    /// when the change inserted or deleted before it.
    pub fn reload_keeping(&mut self, marks: Option<&CursorMarks>, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| match marks {
                Some(m) => e.reload_keeping(m, cx),
                None => e.reload(cx),
            });
        }
        cx.notify();
    }

    /// Replace the body with a saved version, as an undoable edit of this
    /// editor. What it replaces is kept as a version of its own.
    pub fn restore_version(&mut self, v: &Version, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let Some(editor) = self.editor.clone() else {
            return;
        };
        if let Err(e) = self.project.project.version_doc(v) {
            tracing::error!("version {}: {e:#}", v.id);
            self.notify_user(unreadable_version(v), cx);
            return;
        }
        if let Err(e) = keep_current_text(&self.project.project, v) {
            tracing::error!("save before restoring: {e:#}");
            self.notify_user("Nothing was restored: your current text could not be saved first", cx);
            return;
        }
        let origin = editor.read(cx).origin().to_string();
        if let Err(e) = self.project.project.restore_version(v, &origin) {
            tracing::error!("restore version: {e:#}");
            return;
        }
        editor.update(cx, |e, cx| e.reload(cx));
        cx.emit(EditorPanelEvent::Edited);
        cx.notify();
    }

    fn ask_to_delete_version(&mut self, v: &Version, window: &mut Window, cx: &mut Context<Self>) {
        let id = v.id.clone();
        super::confirm(
            &format!("Delete the version “{}”?", v.label),
            "Your current text stays as it is. You can't undo this.",
            "Delete version",
            window,
            cx,
            move |this, cx| this.delete_version(&id, cx),
        );
    }

    fn delete_version(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Err(e) = self.project.project.remove_version(id) {
            tracing::error!("remove version: {e:#}");
        }
        self.meta_changed(cx);
    }

    /// Formatting, then the page's word count, tags, status and versions, in
    /// one row. A sheet (no `meta`) has only the formatting.
    fn render_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.focus_mode {
            return None;
        }
        let editor = self.editor.as_ref()?;
        let (block, marks, highlight) = {
            let e = editor.read(cx);
            (e.current_block(), e.current_marks(), e.current_highlight())
        };
        let theme = cx.theme();
        let border = theme.border;
        let weak = cx.weak_entity();
        let ctx = Some(wordy_editor::KEY_CONTEXT);

        let mark_items: [MarkItem; 5] = [
            ("B", "Bold", &ToggleBold, marks.bold, "bold"),
            ("I", "Italic", &ToggleItalic, marks.italic, "italic"),
            ("U", "Underline", &ToggleUnderline, marks.underline, "underline"),
            ("S", "Strikethrough", &ToggleStrike, marks.strike, "strike"),
            ("Aa", "Small caps", &ToggleSmallCaps, marks.smallcaps, "smallcaps"),
        ];
        let mark_buttons = |items: &[MarkItem]| {
            h_flex()
                .gap_0p5()
                .children(items.iter().map(|&(label, tip, action, on, key)| {
                    Button::new(key)
                        .ghost()
                        .xsmall()
                        .compact()
                        .label(label)
                        .selected(on)
                        .tooltip_with_action(tip, action, ctx)
                        .on_click(run(&weak, move |e, _, cx| e.toggle_mark(key, cx)))
                }))
                .into_any_element()
        };

        let read_only = self.project.read_only();
        let block_weak = weak.clone();
        let hl_weak = weak.clone();
        let formatting = || {
            vec![
                (
                    Part::Block,
                    h_flex()
                        .gap_1()
                        .child(
                            // One width for every style, so the row holds still as the caret moves.
                            div().w(px(80.)).child(
                                Button::new("tb-block")
                                    .ghost()
                                    .xsmall()
                                    .label(block.label())
                                    .tooltip("Paragraph style")
                                    .dropdown_menu(move |menu, _, _| block_menu(menu, block, &block_weak)),
                            ),
                        )
                        .child(div().w(px(1.)).h(px(14.)).bg(border))
                        .into_any_element(),
                ),
                (Part::Marks, mark_buttons(&mark_items[..3])),
                (Part::MoreMarks, mark_buttons(&mark_items[3..])),
                (
                    Part::Highlight,
                    Button::new("tb-highlight")
                        .ghost()
                        .xsmall()
                        .label("Highlight")
                        .selected(highlight.is_some())
                        .tooltip_with_action(
                            "Highlight. The shortcut steps through the colours",
                            &ToggleHighlight,
                            ctx,
                        )
                        .dropdown_menu(move |menu, _, _| highlight_menu(menu, highlight, &hl_weak))
                        .into_any_element(),
                ),
                (
                    Part::Comment,
                    Button::new("tb-comment")
                        .ghost()
                        .xsmall()
                        .label("Comment")
                        .tooltip_with_action("Add a comment on the selection", &AddComment, ctx)
                        .on_click(run(&weak, |e, window, cx| e.add_comment(window, cx)))
                        .into_any_element(),
                ),
                (
                    Part::Link,
                    Button::new("tb-link")
                        .ghost()
                        .xsmall()
                        .label("Link")
                        .selected(marks.link.is_some())
                        .tooltip_with_action("Link to a scene, character, place or note", &InsertLink, ctx)
                        .on_click(run(&weak, |e, window, cx| e.open_link_picker(window, cx)))
                        .into_any_element(),
                ),
                (
                    Part::Clear,
                    Button::new("tb-clear")
                        .ghost()
                        .xsmall()
                        .label("Clear")
                        .tooltip_with_action("Clear formatting", &ClearFormatting, ctx)
                        .on_click(run(&weak, |e, _, cx| e.clear_formatting(cx)))
                        .into_any_element(),
                ),
            ]
        };
        let left = if read_only {
            let note = div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(super::VIEW_ONLY);
            vec![(Part::ViewOnly, note.into_any_element())]
        } else {
            formatting()
        };

        let details = self.page_details();
        let right = details.as_ref().map(|d| self.render_details(d, cx)).unwrap_or_default();

        let mark_items = mark_items.map(|(_, name, action, on, key)| (name, action.boxed_clone(), on, key));
        let link = marks.link.is_some();
        let menu = move |away: &[Part]| {
            if away.is_empty() && details.is_none() {
                return None;
            }
            let away = away.to_vec();
            let button = Button::new("tb-more")
                .ghost()
                .xsmall()
                .icon(IconName::Ellipsis)
                .tooltip("More")
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, window, cx| {
                    let has = |part| away.contains(&part);
                    if has(Part::Block) {
                        let weak = weak.clone();
                        menu = menu.submenu("Paragraph style", window, cx, move |menu, _, _| {
                            block_menu(menu, block, &weak)
                        });
                    }
                    for (ix, (name, action, on, key)) in mark_items.iter().enumerate() {
                        if has(if ix < 3 { Part::Marks } else { Part::MoreMarks }) {
                            let key = *key;
                            menu = menu.item(
                                PopupMenuItem::new(*name)
                                    .action(action.boxed_clone())
                                    .checked(*on)
                                    .on_click(run(&weak, move |e, _, cx| e.toggle_mark(key, cx))),
                            );
                        }
                    }
                    if has(Part::Highlight) {
                        let weak = weak.clone();
                        menu = menu.submenu("Highlight", window, cx, move |menu, _, _| {
                            highlight_menu(menu, highlight, &weak)
                        });
                    }
                    if has(Part::Comment) {
                        menu = menu.item(
                            PopupMenuItem::new("Comment")
                                .action(AddComment.boxed_clone())
                                .on_click(run(&weak, |e, window, cx| e.add_comment(window, cx))),
                        );
                    }
                    if has(Part::Link) {
                        menu = menu.item(
                            PopupMenuItem::new("Link")
                                .action(InsertLink.boxed_clone())
                                .checked(link)
                                .on_click(run(&weak, |e, window, cx| e.open_link_picker(window, cx))),
                        );
                    }
                    if has(Part::Clear) {
                        menu = menu.item(
                            PopupMenuItem::new("Clear formatting")
                                .action(ClearFormatting.boxed_clone())
                                .on_click(run(&weak, |e, _, cx| e.clear_formatting(cx))),
                        );
                    }
                    let Some(details) = &details else {
                        return menu;
                    };
                    if !menu.is_empty() {
                        menu = menu.separator();
                    }
                    if let (true, false, Some(status)) = (has(Part::Status), read_only, details.status) {
                        let weak = weak.clone();
                        menu = menu.submenu("Scene status", window, cx, move |menu, _, _| {
                            status_menu(menu, status, &weak)
                        });
                    }
                    if has(Part::Versions) {
                        let (weak, versions) = (weak.clone(), details.versions.clone());
                        menu = menu.submenu(versions_label(&versions), window, cx, move |menu, window, cx| {
                            versions_menu(menu, &versions, read_only, &weak, window, cx)
                        });
                    }
                    let weak = weak.clone();
                    menu.submenu("Snippet picture", window, cx, move |menu, _, _| {
                        snippet_menu(menu, &weak)
                    })
                });
            Some(button.into_any_element())
        };

        let row = div()
            .w_full()
            .border_b_1()
            .border_color(border)
            .child(bar(left, right, menu));
        Some(
            v_flex()
                .w_full()
                .child(row)
                .children(self.render_version_label(cx))
                .into_any_element(),
        )
    }

    fn page_details(&self) -> Option<PageDetails> {
        self.meta.as_ref()?;
        let id = self.node?;
        let node = self.project.project.node(id).ok()?;
        Some(PageDetails {
            status: (node.kind() == NodeKind::Scene).then(|| node.status()),
            goal: node.word_goal().filter(|g| *g > 0),
            tags: node.tags(),
            versions: self.project.project.versions_for(id),
        })
    }

    fn render_details(&self, details: &PageDetails, cx: &mut Context<Self>) -> Vec<(Part, AnyElement)> {
        let Some(meta) = &self.meta else {
            return Vec::new();
        };
        let read_only = self.project.read_only();
        let weak = cx.weak_entity();
        let mut right = Vec::new();

        let tag_box = {
            let (tags, input, weak) = (details.tags.clone(), meta.tag.clone(), weak.clone());
            move |cx: &App| render_tags(&tags, &input, read_only, &weak, cx)
        };
        let words = self.word_count(cx);
        let words_label = match details.goal {
            Some(g) => format!(
                "{} / {} · {}%",
                grouped(words as i64),
                grouped(g),
                (words as i64 * 100 / g).min(999)
            ),
            None => crate::workspace::words_label(words),
        };
        let tags_popover = Popover::new("meta-tags-box")
            .anchor(Anchor::TopRight)
            .track_focus(&meta.tag.focus_handle(cx))
            .trigger(
                Button::new("meta-tags")
                    .ghost()
                    .xsmall()
                    .label(tags_label(&details.tags))
                    .tooltip("Tags"),
            )
            .content(move |_, _, cx| tag_box(cx));
        right.push((Part::Tags, tags_popover.into_any_element()));

        let (goal, goal_error) = (meta.goal.clone(), meta.goal_error);
        let words_popover = Popover::new("meta-words-box")
            .anchor(Anchor::TopRight)
            .track_focus(&meta.goal.focus_handle(cx))
            .trigger(
                Button::new("meta-words")
                    .ghost()
                    .xsmall()
                    .label(words_label)
                    .tooltip("Word goal"),
            )
            .content(move |_, _, cx| {
                v_flex()
                    .key_context(BOX_CONTEXT)
                    .gap_2()
                    .text_xs()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().text_color(cx.theme().muted_foreground).child("Word goal"))
                            .child(div().w(px(80.)).child(Input::new(&goal).xsmall().readonly(read_only))),
                    )
                    .children(goal_error.map(|help| div().text_color(cx.theme().danger).child(help)))
            });
        right.push((Part::Words, words_popover.into_any_element()));

        if let Some(status) = details.status {
            let weak = weak.clone();
            right.push((
                Part::Status,
                Button::new("meta-status")
                    .ghost()
                    .xsmall()
                    .label(status.label())
                    .disabled(read_only)
                    .tooltip("Scene status")
                    .dropdown_menu(move |menu, _, _| status_menu(menu, status, &weak))
                    .into_any_element(),
            ));
        }

        let versions = details.versions.clone();
        right.push((
            Part::Versions,
            Button::new("meta-versions")
                .ghost()
                .xsmall()
                .label(versions_label(&versions))
                .tooltip(match details.status {
                    Some(_) => "Earlier versions of this scene",
                    None => "Earlier versions of this page",
                })
                .disabled(read_only && versions.is_empty())
                .dropdown_menu(move |menu, window, cx| versions_menu(menu, &versions, read_only, &weak, window, cx))
                .into_any_element(),
        ));
        right
    }

    fn render_version_label(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (input, _) = self.meta.as_ref()?.version_label.as_ref()?;
        let theme = cx.theme();
        Some(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .text_xs()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child("Save version as"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .max_w(px(260.))
                        .child(Input::new(input).small()),
                )
                .child(
                    Button::new("ver-save")
                        .primary()
                        .xsmall()
                        .label("Save")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let label = this
                                .meta
                                .as_ref()
                                .and_then(|m| m.version_label.as_ref())
                                .map(|(i, _)| i.read(cx).value().trim().to_string())
                                .unwrap_or_default();
                            this.save_version(&label, cx);
                        })),
                )
                .child(
                    Button::new("ver-cancel")
                        .ghost()
                        .xsmall()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_save_version(cx))),
                )
                .into_any_element(),
        )
    }

    fn render_notice(&self, cx: &App) -> Option<impl IntoElement> {
        let notice = self.notice.clone()?;
        let theme = cx.theme();
        Some(
            div()
                .absolute()
                .top_2()
                .right_5()
                .max_w(relative(0.8))
                .px_2()
                .py_1()
                .rounded_md()
                .bg(theme.popover)
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(notice),
        )
    }

    /// Push the current entity list into the editor (names changed somewhere).
    pub fn set_link_targets(&mut self, targets: Vec<LinkTarget>, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.set_link_targets(targets, cx));
        }
        cx.notify();
    }

    #[allow(dead_code)]
    pub fn node(&self) -> Option<TreeID> {
        self.node
    }

    pub fn editor(&self) -> Option<&Entity<ProseEditor>> {
        self.editor.as_ref()
    }

    /// Told by the workspace: this is the only tab in the centre.
    pub fn set_sole_tab(&mut self, sole: bool, cx: &mut Context<Self>) {
        if self.sole_tab != sole {
            self.sole_tab = sole;
            cx.notify();
        }
    }

    pub fn word_count(&self, cx: &App) -> usize {
        self.editor.as_ref().map(|e| e.read(cx).word_count()).unwrap_or(0)
    }

    pub fn title(&self) -> SharedString {
        match self.node.and_then(|id| self.project.project.node(id).ok()) {
            Some(n) => n.title().into(),
            None => "Untitled".into(),
        }
    }

    fn update_name_card(&mut self, cx: &mut Context<Self>) {
        let candidates = self
            .editor
            .as_ref()
            .and_then(|e| Some(e.read(cx).name_card()?.candidates.clone()));
        self.card = candidates.as_ref().and_then(|c| NameCard::new(&self.project, c));
        if candidates.is_some() && self.card.is_none() {
            self.dismiss_name_card(cx);
        }
        cx.notify();
    }

    /// Close the card about a name; false if none was open.
    pub fn dismiss_name_card(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.dismiss_name_card(cx));
        }
        self.card.take().is_some()
    }

    /// Two entries share the name: describe the one picked from the card.
    pub fn choose_name(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if let (Some(card), Some(editor)) = (&mut self.card, &self.editor) {
            card.show(id);
            editor.update(cx, |e, cx| e.name_card_replaced(cx));
            cx.notify();
        }
    }

    pub fn keep_open(&mut self, id: TreeID, cx: &mut Context<Self>) {
        self.dismiss_name_card(cx);
        cx.emit(EditorPanelEvent::KeepOpen(id));
    }

    /// Focus mode: no bar, inactive paragraphs dimmed.
    pub fn set_focus_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        self.focus_mode = on;
        self.dismiss_name_card(cx);
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.set_dim_inactive(on, cx));
        }
        cx.notify();
    }

    /// Typewriter scrolling keeps the caret line vertically centred.
    pub fn set_typewriter(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.set_typewriter(on, cx));
        }
    }

    pub fn position(&self, cx: &App) -> Option<ScenePosition> {
        let (caret, scroll) = self.editor.as_ref()?.read(cx).view_position();
        Some(ScenePosition {
            caret,
            scroll: scroll.into(),
        })
    }

    pub fn set_position(&self, position: ScenePosition, cx: &mut App) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.set_view_position(position.caret, px(position.scroll), cx));
        }
    }

    pub fn focus_editor(&self, window: &mut Window, cx: &mut App) {
        if let Some(editor) = &self.editor {
            let focus = editor.read(cx).focus.clone();
            window.focus(&focus, cx);
        }
    }

    // ----- find / replace --------------------------------------------------

    fn open_find(&mut self, with_replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let with_replace = with_replace && !self.project.read_only();
        let searched_with_replace = self.find.as_ref().map(|b| b.show_replace);
        if self.find.is_none() {
            let seed = {
                let e = editor.read(cx);
                let t = e.selected_text();
                if !t.is_empty() && !t.contains('\n') {
                    t
                } else {
                    String::new()
                }
            };
            let find = cx.new(|cx| InputState::new(window, cx).default_value(seed).placeholder("Find"));
            let replace = cx.new(|cx| InputState::new(window, cx).placeholder("Replace whole words"));
            let s1 = cx.subscribe_in(&find, window, move |this, _, ev: &InputEvent, _window, cx| match ev {
                InputEvent::Change => this.search(cx),
                InputEvent::PressEnter { shift, .. } => {
                    this.step(if *shift { -1 } else { 1 }, cx);
                }
                _ => {}
            });
            let s2 = cx.subscribe_in(&replace, window, move |this, _, ev: &InputEvent, _window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.replace_current(cx);
                }
            });
            self.find = Some(FindBar {
                find,
                replace,
                show_replace: with_replace,
                _subs: vec![s1, s2],
            });
        }
        let bar = self.find.as_mut().unwrap();
        bar.show_replace |= with_replace;
        let search_changed = searched_with_replace != Some(bar.show_replace);
        let target = if with_replace {
            bar.replace.clone()
        } else {
            bar.find.clone()
        };
        target.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        if search_changed {
            self.search(cx);
        }
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if let (Some(bar), Some(editor)) = (&self.find, &self.editor) {
            let query = bar.find.read(cx).value().to_string();
            let whole_words = bar.show_replace;
            editor.update(cx, |e, cx| e.set_search(Some(query), whole_words, cx));
        }
        cx.notify();
    }

    /// False if the find bar was not open.
    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.find.take().is_none() {
            return false;
        }
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.set_search(None, false, cx));
        }
        self.focus_editor(window, cx);
        cx.notify();
        true
    }

    fn step(&mut self, dir: i32, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.search_step(dir, false, cx));
        }
        cx.notify();
    }

    fn replacement(&self, cx: &App) -> String {
        self.find
            .as_ref()
            .map(|b| b.replace.read(cx).value().to_string())
            .unwrap_or_default()
    }

    fn replace_current(&mut self, cx: &mut Context<Self>) {
        let with = self.replacement(cx);
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.replace_current(&with, cx));
        }
        cx.notify();
    }

    fn replace_all(&mut self, cx: &mut Context<Self>) {
        let with = self.replacement(cx);
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.replace_all(&with, cx));
        }
        cx.notify();
    }

    fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let bar = self.find.as_ref()?;
        let editor = self.editor.as_ref()?;
        let (ix, n) = editor.read(cx).search_status();
        let replaced = editor.read(cx).replaced();
        let status = match (replaced, ix, n) {
            (Some(count), ..) => format!("Replaced {count}"),
            (_, _, 0) if editor.read(cx).search_query().is_none() => String::new(),
            (_, _, 0) => "No matches".to_string(),
            (_, Some(i), n) => format!("{} of {n}", i + 1),
            (_, None, n) => format!("{n} matches"),
        };
        let row = |children: Vec<AnyElement>| h_flex().gap_1().items_center().children(children);
        let mut rows = v_flex()
            .gap_1()
            .px_2()
            .py_1()
            .bg(cx.theme().secondary)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(row(vec![
                div()
                    .w(px(260.))
                    .child(Input::new(&bar.find).small())
                    .into_any_element(),
                div()
                    .w(px(90.))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(status)
                    .into_any_element(),
                Button::new("find-prev")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronUp)
                    .tooltip("Previous match")
                    .on_click(cx.listener(|this, _, _, cx| this.step(-1, cx)))
                    .into_any_element(),
                Button::new("find-next")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronDown)
                    .tooltip("Next match")
                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx)))
                    .into_any_element(),
                div().flex_1().into_any_element(),
                Button::new("find-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("Close")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_find(window, cx);
                    }))
                    .into_any_element(),
            ]));
        if bar.show_replace && !self.project.read_only() {
            rows = rows.child(row(vec![
                div()
                    .w(px(260.))
                    .child(Input::new(&bar.replace).small())
                    .into_any_element(),
                Button::new("replace-one")
                    .ghost()
                    .xsmall()
                    .label("Replace")
                    .on_click(cx.listener(|this, _, _, cx| this.replace_current(cx)))
                    .into_any_element(),
                Button::new("replace-all")
                    .ghost()
                    .xsmall()
                    .label("Replace all")
                    .on_click(cx.listener(|this, _, _, cx| this.replace_all(cx)))
                    .into_any_element(),
            ]));
        }
        Some(rows)
    }
}

impl BasePanel for EditorPanel {
    fn panel_name(&self) -> &'static str {
        "Editor"
    }
    fn closable(&self, _: &App) -> bool {
        true
    }
    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if active {
            self.focus_editor(window, cx);
            cx.emit(EditorPanelEvent::Activated);
        } else {
            self.dismiss_name_card(cx);
        }
    }
    fn on_removed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_goal(window, cx);
        cx.emit(EditorPanelEvent::Closed);
    }
}

impl EventEmitter<PanelEvent> for EditorPanel {}
impl EventEmitter<EditorPanelEvent> for EditorPanel {}

impl Focusable for EditorPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.editor {
            Some(e) => e.read(cx).focus.clone(),
            None => self.focus.clone(),
        }
    }
}

impl Panel for EditorPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.title())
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

impl Render for EditorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_goal(window, cx);
        let read_only = self.project.read_only();
        match self.editor.clone() {
            Some(editor) => menus::edit_commands(v_flex(), editor.read(cx).is_read_only())
                .id("editor-panel")
                .key_context(EDITOR_PANEL_CONTEXT)
                .size_full()
                .bg(cx.theme().background)
                .on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(false, window, cx)))
                .when(!read_only, |d| {
                    d.on_action(cx.listener(|this, _: &Replace, window, cx| this.open_find(true, window, cx)))
                })
                .on_action(cx.listener(|this, _: &FindNext, _, cx| this.step(1, cx)))
                .on_action(cx.listener(|this, _: &FindPrev, _, cx| this.step(-1, cx)))
                .on_action(cx.listener(|this, _: &CloseFind, window, cx| {
                    if !this.dismiss_name_card(cx) && !this.close_find(window, cx) {
                        cx.propagate();
                    }
                }))
                .children(self.render_find_bar(cx))
                .children(self.render_bar(cx))
                .children(
                    self.card
                        .as_ref()
                        .map(|card| card.render(&editor, !self.focus_mode, cx)),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(editor)
                        .children(self.render_notice(cx)),
                )
                .into_any_element(),
            None => div()
                .size_full()
                .child(
                    v_flex()
                        .size_full()
                        .track_focus(&self.focus)
                        .items_center()
                        .justify_center()
                        .text_color(cx.theme().muted_foreground)
                        .child("Open a scene from the sidebar to start writing."),
                )
                .into_any_element(),
        }
    }
}

pub fn unreadable_version(v: &Version) -> String {
    format!(
        "“{}” can't be opened: the edit history it needs is no longer in this project. Your current text is unchanged",
        v.label
    )
}

/// Save the text `v` is about to replace as a version, unless it already
/// reads the same as `v`, formatting included.
fn keep_current_text(project: &Project, v: &Version) -> anyhow::Result<()> {
    let (_doc, old) = project.version_doc(v)?;
    if old.to_delta() != project.node(v.node)?.body()?.to_delta() {
        project.save_version(v.node, &format!("Before restoring {}", v.label))?;
    }
    Ok(())
}

/// Short label, full name, action, whether it is on at the caret, mark key.
type MarkItem<'a> = (&'static str, &'static str, &'a dyn Action, bool, &'static str);

/// What the bar shows about a scene or note, beside its formatting.
struct PageDetails {
    /// Scenes only.
    status: Option<Status>,
    goal: Option<i64>,
    tags: Vec<String>,
    versions: Vec<Version>,
}

fn block_menu(mut menu: PopupMenu, block: Block, weak: &WeakEntity<EditorPanel>) -> PopupMenu {
    for (b, action) in [
        (Block::Paragraph, &SetParagraph as &dyn Action),
        (Block::H1, &SetHeading1),
        (Block::H2, &SetHeading2),
        (Block::H3, &SetHeading3),
        (Block::Quote, &SetQuote),
    ] {
        menu = menu.item(
            PopupMenuItem::new(b.label())
                .action(action.boxed_clone())
                .checked(b == block)
                .on_click(run(weak, move |e, _, cx| {
                    // `set_block` toggles a repeated style back to a
                    // paragraph; picking the current one is a no-op.
                    if e.current_block() != b || b == Block::Paragraph {
                        e.set_block(b, cx);
                    }
                })),
        );
    }
    menu.separator().item(
        PopupMenuItem::new(Block::Break.label())
            .action(InsertSceneBreak.boxed_clone())
            .on_click(run(weak, |e, _, cx| e.insert_scene_break(cx))),
    )
}

fn highlight_menu(mut menu: PopupMenu, highlight: Option<Highlight>, weak: &WeakEntity<EditorPanel>) -> PopupMenu {
    for h in Highlight::ALL {
        menu = menu.item(
            PopupMenuItem::new(h.label())
                .checked(highlight == Some(h))
                .on_click(run(weak, move |e, _, cx| e.set_highlight(Some(h), cx))),
        );
    }
    menu.separator().item(
        PopupMenuItem::new("No highlight")
            .checked(highlight.is_none())
            .on_click(run(weak, |e, _, cx| e.set_highlight(None, cx))),
    )
}

fn status_menu(mut menu: PopupMenu, current: Status, weak: &WeakEntity<EditorPanel>) -> PopupMenu {
    for st in Status::ALL {
        let w = weak.clone();
        menu = menu.item(
            PopupMenuItem::new(st.label())
                .checked(st == current)
                .on_click(move |_, _, cx| w.update(cx, |p, cx| p.set_status(st, cx)).ok().unwrap_or(())),
        );
    }
    menu
}

fn snippet_menu(mut menu: PopupMenu, weak: &WeakEntity<EditorPanel>) -> PopupMenu {
    for (size, dark, label) in [
        (SnippetSize::Square, false, "Square · light"),
        (SnippetSize::Square, true, "Square · dark"),
        (SnippetSize::Wide, false, "Wide · light"),
        (SnippetSize::Wide, true, "Wide · dark"),
    ] {
        let w = weak.clone();
        menu = menu.item(
            PopupMenuItem::new(label)
                .on_click(move |_, _, cx| w.update(cx, |p, cx| p.make_snippet(size, dark, cx)).ok().unwrap_or(())),
        );
    }
    menu
}

fn versions_label(versions: &[Version]) -> String {
    match versions.len() {
        0 => "Versions".to_string(),
        n => format!("Versions ({n})"),
    }
}

fn versions_menu(
    menu: PopupMenu,
    versions: &[Version],
    read_only: bool,
    weak: &WeakEntity<EditorPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let w0 = weak.clone();
    let mut menu = menu.when(!read_only, |menu| {
        menu.item(PopupMenuItem::new("Save version…").on_click(move |_, window, cx| {
            w0.update(cx, |p, cx| p.begin_save_version(window, cx))
                .ok()
                .unwrap_or(())
        }))
    });
    if !read_only && !versions.is_empty() {
        menu = menu.separator();
    }
    for v in versions.iter().cloned() {
        let when = wordy_doc::chrono::DateTime::from_timestamp_millis(v.created)
            .map(|d| {
                d.with_timezone(&wordy_doc::chrono::Local)
                    .format("%b %-d, %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let label = format!("{} · {when}", v.label);
        let w = weak.clone();
        menu = menu.submenu(label, window, cx, move |menu, _, _| {
            let (v1, v2, v3) = (v.clone(), v.clone(), v.clone());
            let (w1, w2, w3) = (w.clone(), w.clone(), w.clone());
            let menu = menu.item(PopupMenuItem::new("View").on_click(move |_, _, cx| {
                w1.update(cx, |_, cx| cx.emit(EditorPanelEvent::ViewVersion(v1.clone())))
                    .ok()
                    .unwrap_or(())
            }));
            if read_only {
                return menu;
            }
            menu.item(
                PopupMenuItem::new("Restore")
                    .on_click(move |_, _, cx| w2.update(cx, |p, cx| p.restore_version(&v2, cx)).ok().unwrap_or(())),
            )
            .separator()
            .item(PopupMenuItem::new("Delete…").on_click(move |_, window, cx| {
                w3.update(cx, |p, cx| p.ask_to_delete_version(&v3, window, cx))
                    .ok()
                    .unwrap_or(())
            }))
        });
    }
    menu
}

/// The tags themselves while they are short, else how many there are.
fn tags_label(tags: &[String]) -> String {
    match tags.len() {
        0 => "Tags".to_string(),
        n => format!("Tags ({n})"),
    }
}

fn render_tags(
    tags: &[String],
    input: &Entity<InputState>,
    read_only: bool,
    weak: &WeakEntity<EditorPanel>,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    h_flex()
        .key_context(BOX_CONTEXT)
        .max_w(px(240.))
        .gap_1()
        .items_center()
        .flex_wrap()
        .text_xs()
        .children(tags.iter().enumerate().map(|(ix, tag)| {
            let (weak, t) = (weak.clone(), tag.clone());
            h_flex()
                .items_center()
                .pl_1p5()
                .when(read_only, |d| d.pr_1p5())
                .rounded_full()
                .bg(theme.accent)
                .text_color(theme.accent_foreground)
                .child(format!("#{tag}"))
                .when(!read_only, |d| {
                    d.child(
                        Button::new(ElementId::Name(format!("tag-rm-{ix}").into()))
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::Close)
                            .tooltip("Remove tag")
                            .on_click(move |_, _, cx| {
                                weak.update(cx, |p, cx| p.remove_tag(&t, cx)).ok();
                            }),
                    )
                })
        }))
        .when(!read_only, |d| {
            d.child(div().w(px(80.)).child(Input::new(input).xsmall()))
        })
}

/// A toolbar click handler: hand focus back to the page so typing continues
/// where it left off, then run `f`, which may move it on to a box it opens.
fn run(
    weak: &WeakEntity<EditorPanel>,
    f: impl Fn(&mut ProseEditor, &mut Window, &mut Context<ProseEditor>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let weak = weak.clone();
    move |_, window, cx| {
        weak.update(cx, |p, cx| {
            p.focus_editor(window, cx);
            if let Some(e) = p.editor.clone() {
                e.update(cx, |e, cx| f(e, window, cx));
            }
        })
        .ok();
    }
}

/// Put a PNG on the system clipboard. gpui's Wayland/X11 backends only offer
/// text MIME types, so on Linux we hand the bytes to `wl-copy` or `xclip`.
fn copy_png(png: Vec<u8>, cx: &mut App) {
    #[cfg(target_os = "linux")]
    {
        use std::io::Write as _;
        use std::process::{Command, Stdio};
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let candidates: &[(&str, &[&str])] = if wayland {
            &[
                ("wl-copy", &["--type", "image/png"]),
                ("xclip", &["-selection", "clipboard", "-t", "image/png"]),
            ]
        } else {
            &[
                ("xclip", &["-selection", "clipboard", "-t", "image/png"]),
                ("wl-copy", &["--type", "image/png"]),
            ]
        };
        for (bin, args) in candidates {
            let child = Command::new(bin)
                .args(*args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(mut child) = child {
                let ok = child
                    .stdin
                    .take()
                    .map(|mut stdin| stdin.write_all(&png).is_ok())
                    .unwrap_or(false);
                // wl-copy forks and serves the selection; xclip likewise stays alive.
                let _ = child.wait();
                if ok {
                    return;
                }
            }
        }
        tracing::warn!("no wl-copy or xclip found; image left in gpui clipboard only");
    }
    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png)));
}

#[cfg(test)]
mod tests {
    use wordy_doc::{NodeKind, Project, Space};

    use super::keep_current_text;

    #[test]
    fn restoring_keeps_the_current_text_once_and_only_if_it_differs() {
        let p = Project::new_in_memory("t").unwrap();
        let scene = p
            .create_node(p.root(Space::Manuscript), NodeKind::Scene, "Dawn")
            .unwrap();
        let body = p.node(scene).unwrap().body().unwrap();
        body.insert(0, "First draft").unwrap();
        let v = p.save_version(scene, "Draft 1").unwrap();

        keep_current_text(&p, &v).unwrap();
        assert_eq!(p.versions_for(scene).len(), 1, "same text, nothing to keep");

        body.mark(0..5, "bold", true).unwrap();
        body.insert(11, ", more").unwrap();
        let current = body.to_delta();
        keep_current_text(&p, &v).unwrap();
        p.restore_version(&v, "test").unwrap();
        assert_eq!(body.to_string(), "First draft\n");

        let kept = p.versions_for(scene);
        let kept = kept.iter().find(|k| k.id != v.id).unwrap();
        assert_eq!(kept.label, "Before restoring Draft 1");
        assert_eq!(p.version_doc(kept).unwrap().1.to_delta(), current);

        keep_current_text(&p, &v).unwrap();
        assert_eq!(p.versions_for(scene).len(), 2);
    }
}
