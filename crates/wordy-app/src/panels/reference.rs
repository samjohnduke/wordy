//! Reference pane: the sheet of a character, place or other entry, to read
//! and edit beside the page. A scene, a note or a saved version can lie over
//! it, read-only; closing that brings the sheet back.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::Panel;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::{diff, DiffStats, NodeKind, TreeID, Version};
use wordy_editor::{EditorEvent, ProseEditor};

use crate::app::SharedProject;
use crate::menus;
use crate::panels::sheet::{EntitySheet, SheetEvent};

pub enum ReferenceEvent {
    /// Open the pinned node (or a node it links to) in an editor tab.
    Open(TreeID),
    /// Replace the node's body with this saved version.
    RestoreVersion(Version),
    /// Something to tell the user.
    Notice(String),
}

struct Pinned {
    id: TreeID,
    /// Set when showing a saved version of `id` instead of its live body.
    version: Option<Version>,
    /// Version view: highlight word-level changes against the live body.
    compare: bool,
    stats: Option<DiffStats>,
    editor: Entity<ProseEditor>,
    _sub: Subscription,
}

pub struct ReferencePanel {
    project: SharedProject,
    /// The entry whose sheet is wanted. Its view needs a `Window`, so it is
    /// built on the next render.
    entry: Option<TreeID>,
    sheet: Option<(TreeID, Entity<EntitySheet>, Subscription)>,
    /// Lies over the sheet.
    pinned: Option<Pinned>,
    followed: Option<TreeID>,
    pub focus: FocusHandle,
}

impl ReferencePanel {
    pub fn new(project: SharedProject, cx: &mut Context<Self>) -> Self {
        Self {
            project,
            entry: None,
            sheet: None,
            pinned: None,
            followed: None,
            focus: cx.focus_handle(),
        }
    }

    pub fn pinned_id(&self) -> Option<TreeID> {
        self.pinned
            .as_ref()
            .filter(|p| p.version.is_none())
            .map(|p| p.id)
            .or(self.entry)
    }

    /// The active tab is `active`: an entry's tab brings its sheet here, any
    /// other leaves what is shown alone. Only a change of tab counts, so a
    /// sheet picked while an entry's tab is in front stays.
    pub fn follow(&mut self, active: Option<TreeID>, cx: &mut Context<Self>) {
        if self.followed == active {
            return;
        }
        self.followed = active;
        if let Some(id) = active.filter(|id| self.is_entry(*id)) {
            self.pin(id, cx);
        }
    }

    /// Start following from a restored window, where `active` is no news
    /// unless nothing was kept here.
    pub fn follow_from(&mut self, active: Option<TreeID>, cx: &mut Context<Self>) {
        if self.pinned_id().is_some() {
            self.followed = active;
        } else {
            self.follow(active, cx);
        }
    }

    fn is_entry(&self, id: TreeID) -> bool {
        self.project
            .project
            .node(id)
            .is_ok_and(|n| n.kind() == NodeKind::Entity)
    }

    fn set_entry(&mut self, id: Option<TreeID>, cx: &mut Context<Self>) {
        if self.entry != id {
            if let Some((_, sheet, _)) = &self.sheet {
                sheet.update(cx, |s, cx| s.flush(cx));
            }
            self.entry = id;
        }
        cx.notify();
    }

    fn build_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.as_ref().map(|(id, ..)| *id) == self.entry {
            return;
        }
        self.sheet = self.entry.map(|id| {
            let sheet = cx.new(|cx| EntitySheet::new(self.project.clone(), id, window, cx));
            let sub = cx.subscribe(&sheet, |this, _, ev: &SheetEvent, cx| match ev {
                SheetEvent::Close => this.unpin(cx),
                ev => cx.emit(ev.clone()),
            });
            (id, sheet, sub)
        });
    }

    /// Show a saved version of a body, read-only, with a Restore button and
    /// word-level diff highlighting against the live body.
    pub fn pin_version(&mut self, v: Version, cx: &mut Context<Self>) {
        let compare = self
            .pinned
            .as_ref()
            .filter(|p| p.version.is_some())
            .map(|p| p.compare)
            .unwrap_or(true);
        self.show_version(v, compare, cx);
    }

    fn show_version(&mut self, v: Version, compare: bool, cx: &mut Context<Self>) {
        let mut stats = None;
        let built = if compare {
            self.project.project.version_diff(&v).map(|spans| {
                stats = Some(diff::stats(&spans));
                diff::diff_doc(&spans)
            })
        } else {
            self.project.project.version_doc(&v)
        };
        let (doc, text) = match built {
            Ok(x) => x,
            Err(e) => {
                tracing::error!("version view: {e:#}");
                cx.emit(ReferenceEvent::Notice(super::editor::unreadable_version(&v)));
                return;
            }
        };
        let editor = cx.new(|cx| ProseEditor::new(doc, text, cx));
        editor.update(cx, |e, cx| {
            e.spellcheck = false;
            e.set_read_only(true);
            e.set_link_targets(self.project.link_targets(), cx);
        });
        let sub = cx.subscribe(&editor, |_, _, ev: &EditorEvent, cx| {
            if let EditorEvent::OpenLink(id) = ev {
                cx.emit(ReferenceEvent::Open(*id));
            }
        });
        self.pinned = Some(Pinned {
            id: v.node,
            version: Some(v),
            compare,
            stats,
            editor,
            _sub: sub,
        });
        cx.notify();
    }

    fn toggle_compare(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.pinned.as_ref() else { return };
        let Some(v) = p.version.clone() else { return };
        let compare = !p.compare;
        self.show_version(v, compare, cx);
    }

    pub fn pin(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.is_entry(id) {
            self.pinned = None;
            self.set_entry(Some(id), cx);
            return;
        }
        if self.pinned_id() == Some(id) {
            self.refresh(cx);
            return;
        }
        let Some(editor) = read_only_page(&self.project, id, cx) else {
            return;
        };
        let sub = cx.subscribe(&editor, |_, _, ev: &EditorEvent, cx| {
            if let EditorEvent::OpenLink(id) = ev {
                cx.emit(ReferenceEvent::Open(*id));
            }
        });
        self.pinned = Some(Pinned {
            id,
            version: None,
            compare: false,
            stats: None,
            editor,
            _sub: sub,
        });
        cx.notify();
    }

    pub fn unpin(&mut self, cx: &mut Context<Self>) {
        if self.pinned.take().is_none() {
            self.set_entry(None, cx);
        }
        cx.notify();
    }

    /// Re-read the pinned body and metadata (edited in another tab).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.pinned.as_ref() else {
            cx.notify();
            return;
        };
        match p.version.clone() {
            None => p.editor.update(cx, |e, cx| e.reload(cx)),
            // The live side of the comparison moved: rebuild the diff.
            Some(v) if p.compare => self.show_version(v, true, cx),
            Some(_) => {}
        }
        cx.notify();
    }

    pub fn refresh_if(&mut self, id: TreeID, cx: &mut Context<Self>) {
        if self.pinned.as_ref().map(|p| p.id) == Some(id) {
            self.refresh(cx);
        }
        if let Some((_, sheet, _)) = self.sheet.as_ref().filter(|(shown, ..)| *shown == id) {
            sheet.update(cx, |s, cx| s.reload_page(cx));
        }
    }

    /// The other names of `id` changed outside its sheet.
    pub fn names_changed(&mut self, id: TreeID, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, sheet, _)) = self.sheet.as_ref().filter(|(shown, ..)| *shown == id) {
            sheet.update(cx, |s, cx| s.reload_aliases(window, cx));
        }
    }

    pub fn redraw(&mut self, cx: &mut Context<Self>) {
        if let Some((_, sheet, _)) = &self.sheet {
            sheet.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Another device's edits came in: re-read everything shown.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some((_, sheet, _)) = &self.sheet {
            sheet.update(cx, |s, cx| s.reload(cx));
        }
        self.refresh(cx);
    }

    pub fn set_link_targets(&mut self, targets: Vec<wordy_editor::LinkTarget>, cx: &mut Context<Self>) {
        if let Some((_, sheet, _)) = &self.sheet {
            sheet.update(cx, |s, cx| s.set_link_targets(targets.clone(), cx));
        }
        if let Some(p) = &self.pinned {
            p.editor.update(cx, |e, cx| e.set_link_targets(targets, cx));
        }
        cx.notify();
    }

    fn render_pinned(&self, pinned: &Pinned, cx: &mut Context<Self>) -> AnyElement {
        let Ok(node) = self.project.project.node(pinned.id) else {
            return div().p_2().child("This item no longer exists.").into_any_element();
        };
        let id = pinned.id;
        let muted = cx.theme().muted_foreground;

        if let Some(v) = &pinned.version {
            let when = wordy_doc::chrono::DateTime::from_timestamp_millis(v.created)
                .map(|d| {
                    d.with_timezone(&wordy_doc::chrono::Local)
                        .format("%b %-d, %Y %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let words = match pinned.stats {
                Some(_) => self.project.project.node(id).map(|n| n.word_count()).unwrap_or(0),
                None => pinned.editor.read(cx).word_count(),
            };
            let restore = v.clone();
            let compare = pinned.compare;
            let changes: Option<AnyElement> = pinned.stats.map(|s| {
                let chip = |label: String, color: Hsla| div().px_1().rounded_sm().bg(color).text_xs().child(label);
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .items_center()
                    .text_xs()
                    .text_color(muted)
                    .child(chip(format!("+{} added", s.inserted), hsla(0.36, 0.7, 0.5, 0.35)))
                    .child(chip(format!("−{} removed", s.deleted), hsla(0.0, 0.8, 0.55, 0.3)))
                    .child(if s.inserted == 0 && s.deleted == 0 {
                        "Live body matches this version."
                    } else {
                        "Green: live only. Red: version only."
                    })
                    .into_any_element()
            });
            let header = v_flex()
                .gap_1()
                .px_3()
                .pt_2()
                .pb_2()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .child(div().font_semibold().text_base().child(node.title()))
                        .child(
                            h_flex()
                                .gap_0p5()
                                .child(
                                    Button::new("ref-compare")
                                        .ghost()
                                        .xsmall()
                                        .label(if compare { "Hide changes" } else { "Compare" })
                                        .tooltip("Highlight word-level differences against the live body")
                                        .on_click(cx.listener(|this, _, _, cx| this.toggle_compare(cx))),
                                )
                                .when(!self.project.read_only(), |d| {
                                    d.child(
                                        Button::new("ref-restore")
                                            .primary()
                                            .xsmall()
                                            .label("Restore")
                                            .tooltip("Replace the current body with this version (undoable)")
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.emit(ReferenceEvent::RestoreVersion(restore.clone()))
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("ref-unpin")
                                        .ghost()
                                        .xsmall()
                                        .label("×")
                                        .tooltip("Close")
                                        .on_click(cx.listener(|this, _, _, cx| this.unpin(cx))),
                                ),
                        ),
                )
                .child(div().text_xs().text_color(muted).child(format!(
                    "Version · {} · {when} · {words} words{}",
                    v.label,
                    if compare { " live" } else { "" }
                )))
                .children(changes);
            return v_flex()
                .size_full()
                .child(header)
                .child(div().flex_1().min_h_0().w_full().child(pinned.editor.clone()))
                .into_any_element();
        }

        let header = v_flex()
            .gap_1()
            .px_3()
            .pt_2()
            .pb_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_semibold().text_base().child(node.title()))
                    .child(
                        h_flex()
                            .gap_0p5()
                            .child(
                                Button::new("ref-open")
                                    .ghost()
                                    .xsmall()
                                    .label("Open")
                                    .tooltip("Open in an editor tab")
                                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ReferenceEvent::Open(id)))),
                            )
                            .child(
                                Button::new("ref-unpin")
                                    .ghost()
                                    .xsmall()
                                    .label("×")
                                    .tooltip("Close")
                                    .on_click(cx.listener(|this, _, _, cx| this.unpin(cx))),
                            ),
                    ),
            );

        v_flex()
            .size_full()
            .child(header)
            .child(div().flex_1().min_h_0().w_full().child(pinned.editor.clone()))
            .into_any_element()
    }
}

/// A page to look at, not to type in.
pub(super) fn read_only_page(project: &SharedProject, id: TreeID, cx: &mut App) -> Option<Entity<ProseEditor>> {
    let body = project.project.node(id).ok()?.body().ok()?;
    let doc = project.project.doc.clone();
    let editor = cx.new(|cx| ProseEditor::new(doc, body, cx));
    editor.update(cx, |e, cx| {
        e.set_read_only(true);
        e.set_comments(project.project.comments(), id.to_string());
        e.set_self_id(Some(id));
        e.set_link_targets(project.link_targets(), cx);
    });
    Some(editor)
}

super::impl_panel_boilerplate!(ReferencePanel, "Reference", closable = false);

impl Panel for ReferencePanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Reference".into())
    }

    /// The panel draws its own header, so the extra gap the tab group adds
    /// under the tab bar once a second tab opens would only shift the layout.
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<ReferenceEvent> for ReferencePanel {}

impl EventEmitter<SheetEvent> for ReferencePanel {}

impl Render for ReferencePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.build_sheet(window, cx);
        let live = |(id, ..): &&(TreeID, Entity<EntitySheet>, Subscription)| self.project.project.is_live(*id);
        match (&self.pinned, self.sheet.as_ref().filter(live)) {
            (Some(p), _) => menus::edit_commands(div(), true)
                .size_full()
                .track_focus(&self.focus)
                .child(self.render_pinned(p, cx)),
            (None, Some((id, sheet, _))) => div().size_full().track_focus(&self.focus).child(
                div()
                    .id(ElementId::Name(format!("sheet-{id}").into()))
                    .size_full()
                    .overflow_y_scroll()
                    .child(sheet.clone()),
            ),
            (None, None) => div().size_full().track_focus(&self.focus).child(
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .px_4()
                    .text_sm()
                    .text_align(TextAlign::Center)
                    .text_color(cx.theme().muted_foreground)
                    .child("Rest the pointer on a name in a scene and choose “Keep open”, or open a character or place, to see and edit its sheet here."),
            ),
        }
    }
}
