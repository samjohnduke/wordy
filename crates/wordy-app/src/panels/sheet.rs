//! Entity sheet: type, aliases, type-driven fields, relations, attachments
//! "Appears in" and the entry's own page, in tabs. `ReferencePanel` shows it.
//! Image attachments show inline at the top; the first one is the portrait.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, IconName, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::templates::{self, FieldSpec, Template};
use wordy_doc::{safe_to_open, storage, TreeID};
use wordy_editor::{EditorEvent, LinkTarget, ProseEditor};

use crate::app::SharedProject;
use crate::describe;
use crate::keys::shortcut;
use crate::menus;
use crate::panels::fields;

#[derive(Clone)]
pub enum SheetEvent {
    /// Metadata changed (fields, template, relations, attachments).
    Changed(TreeID),
    /// Names changed (aliases): the matcher and index need refreshing.
    NamesChanged,
    /// Open a node in the editor.
    Open(TreeID),
    /// Show a node in the reference pane.
    Pin(TreeID),
    /// Put the sheet away.
    Close,
    /// Filter the Manuscript sidebar to scenes mentioning this entity.
    FilterMentions(TreeID),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SheetTab {
    Fields,
    Relations,
    AppearsIn,
    Page,
}

impl SheetTab {
    const ALL: [SheetTab; 4] = [
        SheetTab::Fields,
        SheetTab::Relations,
        SheetTab::AppearsIn,
        SheetTab::Page,
    ];

    fn label(self) -> &'static str {
        match self {
            SheetTab::Fields => "About",
            SheetTab::Relations => "Relations",
            SheetTab::AppearsIn => "Appears in",
            SheetTab::Page => "Page",
        }
    }

    fn id(self) -> &'static str {
        match self {
            SheetTab::Fields => "tab-fields",
            SheetTab::Relations => "tab-relations",
            SheetTab::AppearsIn => "tab-appears",
            SheetTab::Page => "tab-page",
        }
    }
}

enum FieldInput {
    Single(Entity<InputState>),
    Multi(Entity<TextareaState>),
}

struct Field {
    spec: FieldSpec,
    input: FieldInput,
    /// Text as last read, to tell whether the writer has typed here since.
    seen: String,
    _sub: Subscription,
}

const NAMES_SHOWN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Title,
    OtherName,
    TitleStart,
    InTitle,
    InOtherName,
}

#[derive(Debug, PartialEq, Eq)]
struct NameMatch {
    id: TreeID,
    fit: Fit,
    title: String,
    /// The other name that matched, when the title did not.
    also_called: Option<String>,
}

/// Everything but `me` whose title or other names contain `typed`, best fit first.
fn matching_names(targets: Vec<LinkTarget>, me: TreeID, typed: &str) -> Vec<NameMatch> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<NameMatch> = targets
        .into_iter()
        .filter(|t| t.id != me)
        .filter_map(|t| {
            let title = t.title.to_lowercase();
            let other = |fits: &dyn Fn(&str) -> bool| t.aliases.iter().find(|a| fits(&a.to_lowercase())).cloned();
            let (fit, also_called) = if title == typed {
                (Fit::Title, None)
            } else if let Some(name) = other(&|a| a == typed) {
                (Fit::OtherName, Some(name))
            } else if title.starts_with(&typed) {
                (Fit::TitleStart, None)
            } else if title.contains(&typed) {
                (Fit::InTitle, None)
            } else {
                (Fit::InOtherName, Some(other(&|a| a.contains(&typed))?))
            };
            Some(NameMatch {
                id: t.id,
                fit,
                title: t.title,
                also_called,
            })
        })
        .collect();
    found.sort_by_key(|m| m.fit);
    found
}

/// The match Enter takes: the only one, or the only one that fits best.
/// `None` when two fit equally well, so the writer has to choose.
fn clear_match(found: &[NameMatch]) -> Option<TreeID> {
    let best = found.first()?;
    let rivals = found.iter().filter(|m| m.fit == best.fit).count();
    (found.len() == 1 || (rivals == 1 && best.fit <= Fit::TitleStart)).then_some(best.id)
}

struct RelationForm {
    kind: Entity<InputState>,
    target: Entity<InputState>,
    /// Enter was pressed on a name that fits more than one item.
    must_choose: bool,
    _subs: Vec<Subscription>,
}

pub struct EntitySheet {
    project: SharedProject,
    id: TreeID,
    tab: SheetTab,
    aliases: Entity<InputState>,
    /// What `aliases` held when last read or saved.
    aliases_seen: String,
    fields: Vec<Field>,
    relation_form: Option<RelationForm>,
    page: Option<Entity<ProseEditor>>,
    /// The project changed underneath; re-read the inputs on the next render.
    stale: bool,
    _subs: Vec<Subscription>,
}

impl EntitySheet {
    pub fn new(project: SharedProject, id: TreeID, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let aliases_now = project
            .project
            .node(id)
            .map(|n| n.aliases().join(", "))
            .unwrap_or_default();
        let aliases = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(aliases_now.clone())
                .placeholder("Other names, separated by commas")
        });
        let sub = cx.subscribe_in(&aliases, window, |this, input, ev: &InputEvent, _window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let value = input.read(cx).value().to_string();
                this.commit_aliases(&value, cx);
            }
            this.catch_up_after(ev, cx);
        });
        let mut subs = vec![sub];
        let page = super::reference::read_only_page(&project, id, cx);
        subs.extend(page.as_ref().map(|page| {
            cx.subscribe(page, |_, _, ev: &EditorEvent, cx| {
                if let EditorEvent::OpenLink(id) = ev {
                    cx.emit(SheetEvent::Open(*id));
                }
            })
        }));
        let mut this = Self {
            project,
            id,
            tab: SheetTab::Fields,
            aliases,
            aliases_seen: aliases_now,
            fields: Vec::new(),
            relation_form: None,
            page,
            stale: false,
            _subs: subs,
        };
        this.build_fields(window, cx);
        this
    }

    /// Save what is typed but not yet saved, before the sheet goes away.
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        let value = self.aliases.read(cx).value().to_string();
        self.commit_aliases(&value, cx);
    }

    /// The entry's page changed in another tab.
    pub fn reload_page(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = &self.page {
            page.update(cx, |e, cx| e.reload(cx));
        }
        cx.notify();
    }

    /// Anything about the entry may have changed: another device's edits.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        self.reload_page(cx);
    }

    pub fn set_link_targets(&mut self, targets: Vec<LinkTarget>, cx: &mut Context<Self>) {
        if let Some(page) = &self.page {
            page.update(cx, |e, cx| e.set_link_targets(targets, cx));
        }
        cx.notify();
    }

    /// A field left alone while its writer was in it can show what came in meanwhile.
    fn catch_up_after(&mut self, ev: &InputEvent, cx: &mut Context<Self>) {
        if matches!(ev, InputEvent::Blur) {
            self.stale = true;
            cx.notify();
        }
    }

    fn read_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(node) = self.project.project.node(self.id) else {
            return;
        };
        let aliases = node.aliases().join(", ");
        if self.aliases.read(cx).value() == self.aliases_seen {
            fields::show_around_caret(&self.aliases, &mut self.aliases_seen, aliases, window, cx);
        }
        if !self
            .fields
            .iter()
            .map(|f| f.spec.key)
            .eq(self.template().fields.iter().map(|s| s.key))
        {
            let typing = self.fields.iter().any(|f| match &f.input {
                FieldInput::Single(s) => fields::is_busy(s, &f.seen, window, cx),
                FieldInput::Multi(s) => fields::is_busy(s, &f.seen, window, cx),
            });
            if !typing {
                self.build_fields(window, cx);
            }
            return;
        }
        for f in &mut self.fields {
            let now = node.field(f.spec.key);
            match &f.input {
                FieldInput::Single(s) => fields::show_around_caret(s, &mut f.seen, now, window, cx),
                FieldInput::Multi(s) => fields::show_around_caret(s, &mut f.seen, now, window, cx),
            }
        }
    }

    pub fn template(&self) -> Template {
        let id = self.project.project.node(self.id).ok().and_then(|n| n.template());
        match id {
            Some(id) => templates::by_id(&id),
            None => templates::DEFAULT,
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.project.project.commit_meta();
        cx.emit(SheetEvent::Changed(self.id));
        cx.notify();
    }

    fn build_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fields.clear();
        let Ok(node) = self.project.project.node(self.id) else {
            return;
        };
        for spec in self.template().fields {
            let value = node.field(spec.key);
            let seen = value.clone();
            let key = spec.key;
            let (input, sub) = if spec.multiline {
                let state = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 12).default_value(value));
                let sub = cx.subscribe_in(&state, window, move |this, input, ev: &InputEvent, _window, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let v = input.read(cx).value().to_string();
                        this.set_field(key, &v, cx);
                    }
                    this.catch_up_after(ev, cx);
                });
                (FieldInput::Multi(state), sub)
            } else {
                let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
                let sub = cx.subscribe_in(&state, window, move |this, input, ev: &InputEvent, _window, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let v = input.read(cx).value().to_string();
                        this.set_field(key, &v, cx);
                    }
                    this.catch_up_after(ev, cx);
                });
                (FieldInput::Single(state), sub)
            };
            self.fields.push(Field {
                spec: *spec,
                input,
                seen,
                _sub: sub,
            });
        }
    }

    fn set_field(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Ok(node) = self.project.project.node(self.id) {
            if node.field(key) != value {
                if let Err(e) = node.set_field(key, value) {
                    tracing::error!("set field: {e:#}");
                }
                self.changed(cx);
            }
        }
    }

    fn set_template(&mut self, template: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Ok(node) = self.project.project.node(self.id) {
            if let Err(e) = node.set_template(template) {
                tracing::error!("set template: {e:#}");
            }
        }
        self.build_fields(window, cx);
        self.changed(cx);
    }

    /// Show the stored other names again after they changed outside the sheet.
    pub fn reload_aliases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(node) = self.project.project.node(self.id) {
            let names = node.aliases().join(", ");
            self.aliases_seen = names.clone();
            self.aliases.update(cx, |s, cx| s.set_value(names, window, cx));
        }
    }

    fn commit_aliases(&mut self, value: &str, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if value == self.aliases_seen {
            return;
        }
        self.aliases_seen = value.to_string();
        let Ok(node) = self.project.project.node(self.id) else {
            return;
        };
        let wanted: Vec<String> = value
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let current = node.aliases();
        if wanted == current {
            return;
        }
        for a in &current {
            if !wanted.contains(a) {
                let _ = node.remove_alias(a);
            }
        }
        for a in &wanted {
            if !current.contains(a) {
                let _ = node.add_alias(a);
            }
        }
        self.project.project.commit_meta();
        cx.emit(SheetEvent::NamesChanged);
        cx.emit(SheetEvent::Changed(self.id));
        cx.notify();
    }

    // ----- relations -------------------------------------------------------

    fn begin_relation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let kind = cx.new(|cx| InputState::new(window, cx).placeholder("Relation (e.g. sister)"));
        let target = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
        let s1 = cx.subscribe_in(&kind, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.commit_relation(cx);
            }
        });
        let s2 = cx.subscribe_in(&target, window, |this, _, ev: &InputEvent, _, cx| match ev {
            InputEvent::PressEnter { .. } => this.commit_relation(cx),
            InputEvent::Change => {
                if let Some(form) = &mut this.relation_form {
                    form.must_choose = false;
                }
                cx.notify();
            }
            _ => {}
        });
        kind.update(cx, |s, cx| s.focus(window, cx));
        self.relation_form = Some(RelationForm {
            kind,
            target,
            must_choose: false,
            _subs: vec![s1, s2],
        });
        cx.notify();
    }

    fn commit_relation(&mut self, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let Some(form) = self.relation_form.as_mut() else {
            return;
        };
        let typed = form.target.read(cx).value().to_string();
        let found = matching_names(self.project.link_targets(), self.id, &typed);
        if let Some(to) = clear_match(&found) {
            self.add_relation(to, cx);
        } else {
            form.must_choose = !found.is_empty();
            cx.notify();
        }
    }

    fn add_relation(&mut self, to: TreeID, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let Some(form) = self.relation_form.take() else {
            return;
        };
        let kind = form.kind.read(cx).value().trim().to_string();
        if let Ok(node) = self.project.project.node(self.id) {
            if let Err(e) = node.add_relation(to, &kind, "") {
                tracing::error!("add relation: {e:#}");
            }
        }
        self.changed(cx);
    }

    fn remove_relation(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Ok(node) = self.project.project.node(self.id) {
            if let Err(e) = node.remove_relation(ix) {
                tracing::error!("remove relation: {e:#}");
            }
        }
        self.changed(cx);
    }

    // ----- attachments -----------------------------------------------------

    fn assets_dir(&self) -> Option<PathBuf> {
        self.project.dir().map(|d| d.join(storage::ASSETS_DIR))
    }

    fn add_attachments(&mut self, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(paths))) => paths,
                _ => return,
            };
            this.update(cx, |sheet, cx| {
                if sheet.project.read_only() {
                    return;
                }
                for path in picked {
                    if let Err(e) = sheet.attach(&path) {
                        tracing::error!("attach {}: {e:#}", path.display());
                    }
                }
                sheet.changed(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Copy `src` into `assets/` under a content-hash name and record it.
    fn attach(&self, src: &Path) -> anyhow::Result<()> {
        let assets = self
            .assets_dir()
            .ok_or_else(|| anyhow::anyhow!("project has no folder"))?;
        std::fs::create_dir_all(&assets)?;
        let bytes = std::fs::read(src)?;
        let ext = src.extension().and_then(|e| e.to_str());
        let rel = store_attachment(&assets, &bytes, ext)?;
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("attachment")
            .to_string();
        let mime = mime_guess::from_path(src)
            .first_raw()
            .unwrap_or("application/octet-stream");
        self.project.project.node(self.id)?.add_attachment(&name, &rel, mime)?;
        Ok(())
    }

    fn open_attachment(&self, a: &wordy_doc::Attachment, cx: &mut App) {
        if let Some(file) = self.assets_dir().and_then(|assets| a.file_in(&assets)) {
            if safe_to_open(&file) {
                cx.open_with_system(&file);
            } else {
                cx.reveal_path(&file);
            }
        }
    }

    fn remove_attachment(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.project.read_only() {
            return;
        }
        if let Ok(node) = self.project.project.node(self.id) {
            if let Err(e) = node.remove_attachment(ix) {
                tracing::error!("remove attachment: {e:#}");
            }
        }
        self.changed(cx);
    }

    // ----- render ----------------------------------------------------------

    fn label(text: impl Into<SharedString>, cx: &App) -> Div {
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(text.into())
    }

    /// The entity's type, as a dropdown: picking another one swaps the
    /// field set below.
    fn render_type_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.template().id;
        let this = cx.entity().downgrade();
        Button::new("sheet-type")
            .ghost()
            .xsmall()
            .label(self.template().label)
            .disabled(self.project.read_only())
            .dropdown_caret(true)
            .tooltip("Type")
            .dropdown_menu(move |mut menu, _, _| {
                for t in templates::ALL.iter() {
                    let id = t.id;
                    let this = this.clone();
                    menu = menu.item(PopupMenuItem::new(t.label).checked(current == id).on_click(
                        move |_, window, cx| {
                            if let Some(this) = this.upgrade() {
                                this.update(cx, |sheet, cx| sheet.set_template(id, window, cx));
                            }
                        },
                    ));
                }
                menu
            })
    }

    fn render_fields(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let read_only = self.project.read_only();
        self.fields
            .iter()
            .map(|f| {
                let input: AnyElement = match &f.input {
                    FieldInput::Single(s) => Input::new(s).small().readonly(read_only).into_any_element(),
                    FieldInput::Multi(s) => Textarea::new(s).small().readonly(read_only).into_any_element(),
                };
                v_flex()
                    .gap_0p5()
                    .w_full()
                    .child(Self::label(f.spec.label, cx))
                    .child(input)
                    .into_any_element()
            })
            .collect()
    }

    fn render_relations(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Ok(node) = self.project.project.node(self.id) else {
            return v_flex();
        };
        let relations = node.relations();
        let read_only = self.project.read_only();
        let mut section = v_flex().gap_0p5().w_full().child(
            h_flex()
                .justify_between()
                .items_center()
                .child(Self::label("Relations", cx))
                .when(!read_only, |d| {
                    d.child(
                        Button::new("rel-add")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .tooltip("Add relation")
                            .on_click(cx.listener(|this, _, window, cx| this.begin_relation(window, cx))),
                    )
                }),
        );
        for (ix, r) in relations.iter().enumerate() {
            let to = r.to;
            let title = self
                .project
                .project
                .node(to)
                .map(|n| n.title())
                .unwrap_or_else(|_| "(missing)".into());
            section = section.child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .text_sm()
                    .child(div().text_color(cx.theme().muted_foreground).child(r.kind.clone()))
                    .child(
                        div()
                            .id(ElementId::Name(format!("rel-{ix}").into()))
                            .text_color(cx.theme().primary)
                            .cursor_pointer()
                            .child(title)
                            .on_click(cx.listener(move |_, ev: &ClickEvent, _, cx| {
                                if ev.modifiers().secondary() {
                                    cx.emit(SheetEvent::Open(to));
                                } else {
                                    cx.emit(SheetEvent::Pin(to));
                                }
                            })),
                    )
                    .child(div().flex_1())
                    .when(!read_only, |d| {
                        d.child(
                            Button::new(ElementId::Name(format!("rel-rm-{ix}").into()))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .on_click(cx.listener(move |this, _, _, cx| this.remove_relation(ix, cx))),
                        )
                    }),
            );
        }
        if let Some(form) = self.relation_form.as_ref().filter(|_| !read_only) {
            section = section.child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(div().w(px(140.)).child(Input::new(&form.kind).xsmall()))
                    .child(div().flex_1().child(Input::new(&form.target).xsmall()))
                    .child(
                        Button::new("rel-ok")
                            .ghost()
                            .xsmall()
                            .label("Add")
                            .on_click(cx.listener(|this, _, _, cx| this.commit_relation(cx))),
                    )
                    .child(
                        Button::new("rel-cancel")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.relation_form = None;
                                cx.notify();
                            })),
                    ),
            );
            section = section.child(self.render_name_matches(form, cx));
        }
        section
    }

    /// Names in World that fit what is typed in the relation form.
    fn render_name_matches(&self, form: &RelationForm, cx: &mut Context<Self>) -> Div {
        let typed = form.target.read(cx).value().trim().to_string();
        let found = matching_names(self.project.link_targets(), self.id, &typed);
        let muted = cx.theme().muted_foreground;
        let message = if typed.is_empty() {
            None
        } else if found.is_empty() {
            Some(format!("Nothing else in World is called “{typed}”."))
        } else {
            form.must_choose
                .then(|| format!("More than one thing fits “{typed}”. Choose one."))
        };
        v_flex()
            .w_full()
            .children(message.map(|m| div().px_2().py_1().text_xs().text_color(muted).child(m)))
            .children(found.into_iter().take(NAMES_SHOWN).enumerate().map(|(ix, m)| {
                let kind = self.project.project.node(m.id).map(|n| describe::type_label(&n));
                let detail = match (m.also_called, kind.unwrap_or_default()) {
                    (Some(name), kind) => format!("also called {name} · {kind}"),
                    (None, kind) => kind.to_string(),
                };
                let id = m.id;
                h_flex()
                    .id(ElementId::Name(format!("rel-name-{ix}").into()))
                    .w_full()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().secondary))
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(m.title))
                    .child(
                        div()
                            .max_w(relative(0.6))
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(detail),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.add_relation(id, cx)))
            }))
    }

    fn render_attachments(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Ok(node) = self.project.project.node(self.id) else {
            return v_flex();
        };
        let attachments = node.attachments();
        let read_only = self.project.read_only();
        let mut section = v_flex().gap_0p5().w_full().child(
            h_flex()
                .justify_between()
                .items_center()
                .child(Self::label("Attachments", cx))
                .when(!read_only, |d| {
                    d.child(
                        Button::new("att-add")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .tooltip("Add files…")
                            .on_click(cx.listener(|this, _, _, cx| this.add_attachments(cx))),
                    )
                }),
        );
        let assets = self.assets_dir();
        for (ix, a) in attachments.iter().enumerate() {
            let file = a.clone();
            let on_disk = assets.as_ref().and_then(|assets| a.file_in(assets));
            let name = on_disk.map_or_else(|| a.name.clone(), |f| a.shown_name(&f));
            section = section.child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .text_sm()
                    .child(
                        div()
                            .id(ElementId::Name(format!("att-{ix}").into()))
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_color(cx.theme().primary)
                            .cursor_pointer()
                            .child(name)
                            .on_click(cx.listener(move |this, _, _, cx| this.open_attachment(&file, cx))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(a.mime.clone()),
                    )
                    .when(!read_only, |d| {
                        d.child(
                            Button::new(ElementId::Name(format!("att-rm-{ix}").into()))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(ix, cx))),
                        )
                    }),
            );
        }
        section
    }

    fn render_appears_in(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let backlinks = self.project.appears_in_story_order(self.id);
        let me = self.id;
        let in_manuscript = backlinks
            .iter()
            .filter(|b| b.space == wordy_doc::Space::Manuscript.as_str())
            .count();
        let mut section = v_flex().gap_0p5().w_full().child(
            h_flex()
                .justify_between()
                .items_center()
                .child(Self::label("Appears in", cx))
                .when(in_manuscript > 0, |h| {
                    h.child(
                        Button::new("bl-filter")
                            .ghost()
                            .xsmall()
                            .label(format!(
                                "Show {} in Manuscript",
                                describe::count(in_manuscript, "scene")
                            ))
                            .tooltip("List only the scenes that mention this name")
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SheetEvent::FilterMentions(me)))),
                    )
                }),
        );
        if backlinks.is_empty() {
            section = section.child(div().text_sm().text_color(cx.theme().muted_foreground).child(format!(
                "Not mentioned anywhere yet. Type this name in a chapter, or link it with {}.",
                shortcut(&wordy_editor::InsertLink, cx)
            )));
        }
        for (ix, b) in backlinks.iter().enumerate() {
            let id = b.node;
            section = section.child(
                div()
                    .id(ElementId::Name(format!("bl-{ix}").into()))
                    .text_sm()
                    .text_color(cx.theme().primary)
                    .cursor_pointer()
                    .rounded_sm()
                    .px_1()
                    .hover(|s| s.bg(cx.theme().secondary))
                    .child(describe::appearance(&self.project.project, b))
                    .on_click(cx.listener(move |_, ev: &ClickEvent, _, cx| {
                        if ev.modifiers().secondary() {
                            cx.emit(SheetEvent::Pin(id));
                        } else {
                            cx.emit(SheetEvent::Open(id));
                        }
                    })),
            );
        }
        section
    }

    /// Image attachments, inline: the first is the portrait, the rest thumbnails.
    fn render_images(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let node = self.project.project.node(self.id).ok()?;
        let assets = self.assets_dir()?;
        let images: Vec<(usize, wordy_doc::Attachment)> = node
            .attachments()
            .into_iter()
            .enumerate()
            .filter(|(_, a)| a.mime.starts_with("image/"))
            .collect();
        if images.is_empty() {
            return None;
        }
        let mut row = h_flex().gap_2().items_end().w_full();
        for (n, (ix, a)) in images.into_iter().enumerate() {
            let path = a.file_in(&assets).unwrap_or_default();
            let name = a.shown_name(&path);
            let file = a.clone();
            let size = if n == 0 { px(160.) } else { px(64.) };
            row = row.child(
                div()
                    .id(ElementId::Name(format!("img-{ix}").into()))
                    .flex_shrink_0()
                    .h(size)
                    .max_w(if n == 0 { px(240.) } else { px(96.) })
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(cx.theme().border)
                    .cursor_pointer()
                    .child(img(path).h(size).object_fit(ObjectFit::Cover))
                    .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_attachment(&file, cx))),
            );
        }
        Some(row.into_any_element())
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.tab;
        let relations = self
            .project
            .project
            .node(self.id)
            .map(|n| n.relations().len())
            .unwrap_or(0);
        let appears = self.project.appears_in(self.id).len();
        let has_page = current == SheetTab::Page || self.page.as_ref().is_some_and(|p| p.read(cx).word_count() > 0);
        h_flex().gap_1().border_b_1().border_color(cx.theme().border).children(
            SheetTab::ALL
                .iter()
                .filter(|t| **t != SheetTab::Page || has_page)
                .map(|t| {
                    let t = *t;
                    let count = match t {
                        SheetTab::Fields | SheetTab::Page => None,
                        SheetTab::Relations => Some(relations),
                        SheetTab::AppearsIn => Some(appears),
                    };
                    let label = match count {
                        Some(n) if n > 0 => format!("{} · {n}", t.label()),
                        _ => t.label().to_string(),
                    };
                    let on = current == t;
                    div()
                        .id(t.id())
                        .px_2()
                        .py_1()
                        .text_xs()
                        .cursor_pointer()
                        .border_b_2()
                        .border_color(if on { cx.theme().primary } else { transparent_black() })
                        .text_color(if on {
                            cx.theme().foreground
                        } else {
                            cx.theme().muted_foreground
                        })
                        .hover(|s| s.text_color(cx.theme().foreground))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tab = t;
                            cx.notify();
                        }))
                }),
        )
    }
}

impl EventEmitter<SheetEvent> for EntitySheet {}

impl Render for EntitySheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.stale) {
            self.read_inputs(window, cx);
        }
        let id = self.id;
        let title = self
            .project
            .project
            .node(self.id)
            .map(|n| n.title())
            .unwrap_or_default();
        let header = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_sm()
                    .font_semibold()
                    .child(title),
            )
            .child(self.render_type_menu(cx))
            .child(
                h_flex()
                    .gap_0p5()
                    .child(
                        Button::new("sheet-open")
                            .ghost()
                            .xsmall()
                            .label("Open")
                            .tooltip("Open in a tab")
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SheetEvent::Open(id)))),
                    )
                    .child(
                        Button::new("sheet-close")
                            .ghost()
                            .xsmall()
                            .label("×")
                            .tooltip("Close")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SheetEvent::Close))),
                    ),
            );

        let sheet = v_flex()
            .w_full()
            .px_3()
            .pt_2()
            .pb_3()
            .gap_2()
            .child(header)
            .children(self.render_images(cx))
            .child(self.render_tabs(cx));
        match self.tab {
            SheetTab::Fields => sheet
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(Self::label("Also called", cx))
                        .child(Input::new(&self.aliases).small().readonly(self.project.read_only())),
                )
                .children(self.render_fields(cx))
                .child(self.render_attachments(cx)),
            SheetTab::Relations => sheet.child(self.render_relations(cx)),
            SheetTab::AppearsIn => sheet.child(self.render_appears_in(cx)),
            SheetTab::Page => sheet.size_full().child(
                menus::edit_commands(div(), true)
                    .flex_1()
                    .min_h(px(200.))
                    .w_full()
                    .children(self.page.clone()),
            ),
        }
    }
}

/// Write `bytes` under a content-hash name in `assets`. A file already there
/// can hold something else: a copy cut short, or one edited since.
fn store_attachment(assets: &Path, bytes: &[u8], ext: Option<&str>) -> anyhow::Result<String> {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    let hash = h.finish();
    let ext = ext.map(|e| format!(".{e}")).unwrap_or_default();
    let mut rel = format!("{hash:016x}{ext}");
    let mut n = 1;
    while assets.join(&rel).exists() {
        if std::fs::read(assets.join(&rel)).is_ok_and(|have| have == bytes) {
            return Ok(rel);
        }
        n += 1;
        rel = format!("{hash:016x}-{n}{ext}");
    }
    storage::write_atomic(&assets.join(&rel), bytes)?;
    Ok(rel)
}

#[cfg(test)]
mod tests {
    use wordy_doc::{NodeKind, Project, Space};

    use super::{clear_match, matching_names, store_attachment, LinkTarget};

    #[test]
    fn a_typed_name_finds_titles_and_other_names_but_never_guesses() {
        let p = Project::new_in_memory("t").unwrap();
        let add = |title: &str, other_names: &[&str]| LinkTarget {
            id: p.create_node(p.root(Space::World), NodeKind::Entity, title).unwrap(),
            title: title.into(),
            aliases: other_names.iter().map(|a| a.to_string()).collect(),
        };
        let targets = [
            add("Mary", &[]),
            add("Thomas", &["Tom"]),
            add("Tomlin", &[]),
            add("Harbour", &["The Port"]),
            add("Harbour", &[]),
        ];
        let [mary, thomas, tomlin, harbour, other_harbour] = [0, 1, 2, 3, 4].map(|i: usize| targets[i].id);
        let find = |typed: &str| matching_names(targets.to_vec(), mary, typed);
        let ids = |typed: &str| find(typed).iter().map(|m| m.id).collect::<Vec<_>>();

        assert_eq!(ids("tom"), [thomas, tomlin]);
        assert_eq!(find("tom")[0].also_called.as_deref(), Some("Tom"));
        assert_eq!(clear_match(&find("tom")), Some(thomas));
        assert_eq!(clear_match(&find(" toml ")), Some(tomlin));
        assert_eq!(clear_match(&find("port")), Some(harbour));

        assert_eq!(ids("Harbour"), [harbour, other_harbour]);
        assert_eq!(clear_match(&find("Harbour")), None);

        assert!(ids("Mary").is_empty());
        assert!(ids("Zed").is_empty());
        assert!(ids(" ").is_empty());
    }

    #[test]
    fn attaching_again_after_a_copy_was_cut_short_makes_a_whole_one() {
        let tmp = tempfile::tempdir().unwrap();
        let assets = tmp.path();
        let first = store_attachment(assets, b"the whole map", Some("png")).unwrap();
        assert_eq!(store_attachment(assets, b"the whole map", Some("png")).unwrap(), first);
        std::fs::write(assets.join(&first), b"the wh").unwrap();

        let second = store_attachment(assets, b"the whole map", Some("png")).unwrap();
        assert_eq!(std::fs::read(assets.join(&second)).unwrap(), b"the whole map");
        assert_eq!(std::fs::read(assets.join(&first)).unwrap(), b"the wh");
    }
}
