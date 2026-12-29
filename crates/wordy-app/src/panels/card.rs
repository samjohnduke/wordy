//! The card about a name in the text: who or what it is, at a glance. The
//! editor decides when it opens and closes; this is what it says and where
//! it sits.

use std::path::PathBuf;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use wordy_doc::templates::{self, Template};
use wordy_doc::{storage, Project, TreeID};
use wordy_editor::ProseEditor;

use super::editor::EditorPanel;
use crate::app::SharedProject;

const WIDTH: Pixels = px(300.);
const PORTRAIT: Pixels = px(56.);
const MAX_RELATIONS: usize = 3;
/// Between the card and its name, and between the card and the window's edge.
const GAP: Pixels = px(4.);
const MARGIN: Pixels = px(8.);

/// Fields that need no label to be understood on their own.
const PLAIN: [&str; 4] = ["physical", "description", "appearance", "notes"];

/// What the card says about one character, place or object.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Facts {
    name: String,
    said: String,
    /// Role and age, or type and region; the kind of thing it is when the
    /// first of those is blank.
    line: String,
    also: String,
    about: String,
    /// (kind, name)
    relations: Vec<(String, String)>,
    /// Nothing is filled in yet.
    blank: bool,
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The two short fields that place an entry of this template.
fn placing_fields(template: Template) -> &'static [&'static str] {
    match template.id {
        "character" => &["role", "age"],
        "location" => &["type", "region"],
        _ => &[],
    }
}

/// The filled field that best describes the entry. Backstory is never shown:
/// it is long, and often a secret the scene has not reached.
fn describing_field(template: Template, field: impl Fn(&str) -> String) -> String {
    let skip = placing_fields(template);
    let first = template.fields.iter().filter(|f| f.key == "description");
    first
        .chain(template.fields)
        .filter(|f| !skip.contains(&f.key) && !["pronunciation", "backstory"].contains(&f.key))
        .find_map(|f| {
            let value = field(f.key);
            (!value.is_empty()).then(|| match PLAIN.contains(&f.key) {
                true => value,
                false => format!("{}: {value}", f.label),
            })
        })
        .unwrap_or_default()
}

fn facts(project: &Project, id: TreeID) -> Option<Facts> {
    let node = project.node(id).ok().filter(|_| project.is_live(id))?;
    let template = node
        .template()
        .map(|t| templates::by_id(&t))
        .unwrap_or(templates::DEFAULT);
    let field = |key: &str| one_line(&node.field(key));
    let mut line: Vec<String> = placing_fields(template)
        .iter()
        .map(|k| match (*k, field(k)) {
            ("age", age) if age.starts_with(|c: char| c.is_ascii_digit()) => format!("age {age}"),
            (_, value) => value,
        })
        .collect();
    if line.first().is_none_or(|l| l.is_empty()) {
        line.splice(..line.len().min(1), [template.label.to_string()]);
    }
    line.retain(|l| !l.is_empty());
    let aliases = node.aliases();
    let relations: Vec<(String, String)> = node
        .relations()
        .into_iter()
        .filter(|r| project.is_live(r.to))
        .filter_map(|r| Some((one_line(&r.kind), project.node(r.to).ok()?.title())))
        .take(MAX_RELATIONS)
        .collect();
    let blank = aliases.is_empty() && relations.is_empty() && template.fields.iter().all(|f| field(f.key).is_empty());
    Some(Facts {
        name: node.title(),
        said: if template == templates::CHARACTER {
            field("pronunciation")
        } else {
            String::new()
        },
        line: line.join(" · "),
        also: aliases.join(", "),
        about: describing_field(template, field),
        relations,
        blank,
    })
}

struct Entry {
    id: TreeID,
    facts: Facts,
    portrait: Option<PathBuf>,
}

pub struct NameCard {
    entries: Vec<Entry>,
    /// Which entry to describe; `None` lists them to choose from.
    shown: Option<usize>,
}

impl NameCard {
    /// Read once when the card opens, so moving the pointer reads nothing.
    pub fn new(project: &SharedProject, candidates: &[TreeID]) -> Option<Self> {
        let assets = project.dir().map(|d| d.join(storage::ASSETS_DIR));
        let entries: Vec<Entry> = candidates
            .iter()
            .filter_map(|&id| {
                let facts = facts(&project.project, id)?;
                let images = project.project.node(id).ok()?.attachments();
                let portrait = images
                    .iter()
                    .find(|a| a.mime.starts_with("image/"))
                    .and_then(|a| a.file_in(assets.as_ref()?));
                Some(Entry { id, facts, portrait })
            })
            .collect();
        let shown = match entries.len() {
            0 => return None,
            1 => Some(0),
            _ => None,
        };
        Some(Self { entries, shown })
    }

    pub fn show(&mut self, id: TreeID) {
        self.shown = self.entries.iter().position(|e| e.id == id);
    }

    pub fn render(&self, editor: &Entity<ProseEditor>, can_keep: bool, cx: &mut Context<EditorPanel>) -> AnyElement {
        let theme = cx.theme();
        let card = v_flex()
            .id("name-card")
            .occlude()
            .w(WIDTH)
            .p_3()
            .gap_2()
            .rounded_md()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.dismiss_name_card(cx);
            }))
            .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                this.dismiss_name_card(cx);
            }));
        let card = match self.shown.and_then(|ix| self.entries.get(ix)) {
            Some(entry) => card
                .children(render_entry(entry, cx))
                .when(can_keep, |d| d.child(render_keep_open(entry.id, cx))),
            None => card
                .p_1()
                .gap_0()
                .children(self.entries.iter().map(|e| render_choice(e, cx))),
        };
        deferred(BesideName {
            editor: editor.clone(),
            card: card.into_any_element(),
            placed: false,
        })
        .into_any_element()
    }
}

fn render_entry(entry: &Entry, cx: &App) -> Vec<AnyElement> {
    let f = &entry.facts;
    let muted = cx.theme().muted_foreground;
    let quiet = |text: String| div().text_xs().text_color(muted).child(text);
    let head = h_flex()
        .w_full()
        .gap_3()
        .items_center()
        .children(entry.portrait.clone().map(|path| {
            div()
                .flex_shrink_0()
                .size(PORTRAIT)
                .rounded_md()
                .overflow_hidden()
                .child(img(path).size(PORTRAIT).object_fit(ObjectFit::Cover))
        }))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .font_semibold()
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(f.name.clone()),
                )
                .child(quiet(f.line.clone()).line_clamp(2).text_ellipsis())
                .when(!f.said.is_empty(), |d| {
                    d.child(quiet(format!("Say “{}”", f.said)).truncate())
                })
                .when(!f.also.is_empty(), |d| {
                    d.child(quiet(format!("Also called {}", f.also)).line_clamp(2).text_ellipsis())
                }),
        );
    let mut out = vec![head.into_any_element()];
    if !f.about.is_empty() {
        let about = div().w_full().text_sm().line_clamp(2).text_ellipsis();
        out.push(about.child(f.about.clone()).into_any_element());
    }
    if !f.relations.is_empty() {
        let rows = f.relations.iter().map(|(kind, name)| {
            h_flex()
                .w_full()
                .gap_1()
                .text_xs()
                .when(!kind.is_empty(), |d| {
                    d.child(div().max_w_1_2().truncate().text_color(muted).child(kind.clone()))
                })
                .child(div().flex_1().min_w_0().truncate().child(name.clone()))
        });
        out.push(v_flex().w_full().gap_0p5().children(rows).into_any_element());
    }
    if f.blank {
        out.push(quiet("No details yet".into()).into_any_element());
    }
    out
}

fn render_keep_open(id: TreeID, cx: &mut Context<EditorPanel>) -> impl IntoElement {
    h_flex().child(
        div()
            .id("name-card-keep")
            .text_xs()
            .text_color(cx.theme().primary)
            .cursor_pointer()
            .hover(|s| s.underline())
            .child("Keep open")
            .on_click(cx.listener(move |this, _, _, cx| this.keep_open(id, cx))),
    )
}

fn render_choice(entry: &Entry, cx: &mut Context<EditorPanel>) -> AnyElement {
    let id = entry.id;
    v_flex()
        .id(ElementId::Name(format!("name-card-{id}").into()))
        .w_full()
        .px_2()
        .py_1()
        .rounded_sm()
        .cursor_pointer()
        .hover(|d| d.bg(cx.theme().primary.opacity(0.1)))
        .child(div().text_sm().truncate().child(entry.facts.name.clone()))
        .child(
            div()
                .text_xs()
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(entry.facts.line.clone()),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.choose_name(id, cx)))
        .into_any_element()
}

/// Where the card goes: just below the name, above it when there is no room
/// below, and always inside the window.
fn place(name: Bounds<Pixels>, card: Size<Pixels>, window: Size<Pixels>) -> Point<Pixels> {
    let left = name.left().min(window.width - MARGIN - card.width).max(MARGIN);
    let below = name.bottom() + GAP;
    let above = name.top() - GAP - card.height;
    let lowest = window.height - MARGIN - card.height;
    let top = if below <= lowest {
        below
    } else if above >= MARGIN {
        above
    } else {
        lowest.max(MARGIN)
    };
    point(left, top)
}

/// Draws the card beside the name it is about, once its own size is known,
/// without taking part in the page's layout.
struct BesideName {
    editor: Entity<ProseEditor>,
    card: AnyElement,
    placed: bool,
}

impl IntoElement for BesideName {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for BesideName {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        let card = self.card.request_layout(window, cx);
        let style = Style {
            position: Position::Absolute,
            display: Display::Flex,
            ..Style::default()
        };
        (window.request_layout(style, [card], cx), card)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        card: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(name) = self.editor.read(cx).name_card_anchor() else {
            return;
        };
        let size = window.layout_bounds(*card).size;
        let origin = place(name, size, window.viewport_size());
        self.editor.read(cx).set_name_card_bounds(Bounds { origin, size });
        let offset = origin - bounds.origin;
        let offset = point(offset.x.round(), offset.y.round());
        window.with_element_offset(offset, |window| self.card.prepaint(window, cx));
        self.placed = true;
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.placed {
            self.card.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{point, px, size, Bounds};
    use wordy_doc::{NodeKind, Project, Space, TreeID};

    use super::{facts, place};

    fn world() -> Project {
        Project::new_in_memory("t").unwrap()
    }

    fn add(p: &Project, name: &str, template: &str, fields: &[(&str, &str)]) -> TreeID {
        let id = p.create_node(p.root(Space::World), NodeKind::Entity, name).unwrap();
        let node = p.node(id).unwrap();
        node.set_template(template).unwrap();
        for (key, value) in fields {
            node.set_field(key, value).unwrap();
        }
        id
    }

    #[test]
    fn a_character_shows_role_age_looks_and_three_relations() {
        let p = world();
        let mara = add(
            &p,
            "Mara",
            "character",
            &[
                ("role", "Smuggler"),
                ("age", "34"),
                ("pronunciation", "MAH-ra"),
                ("physical", "Tall,\n\nwith a burnt hand."),
                ("personality", "Wary"),
                ("backstory", "She set the fire"),
            ],
        );
        let node = p.node(mara).unwrap();
        node.add_alias("the Heron").unwrap();
        for n in ["Ana", "Bo", "Cy", "Di"] {
            node.add_relation(add(&p, n, "character", &[]), "friend of", "")
                .unwrap();
        }
        let f = facts(&p, mara).unwrap();
        assert_eq!(f.line, "Smuggler · age 34");
        assert_eq!(f.said, "MAH-ra");
        assert_eq!(f.also, "the Heron");
        assert_eq!(f.about, "Tall, with a burnt hand.");
        let names: Vec<&str> = f.relations.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(names, ["Ana", "Bo", "Cy"]);
        assert!(!f.blank);
    }

    #[test]
    fn a_sparse_character_still_says_what_it_is() {
        let p = world();
        let f = facts(&p, add(&p, "Tobias", "character", &[])).unwrap();
        assert_eq!((f.line.as_str(), f.blank), ("Character", true));

        let f = facts(&p, add(&p, "Ines", "character", &[("age", "9")])).unwrap();
        assert_eq!((f.line.as_str(), f.blank), ("Character · age 9", false));
    }

    #[test]
    fn a_place_shows_type_region_and_description() {
        let p = world();
        let fields = [
            ("type", "Harbour town"),
            ("region", "The Reach"),
            ("demographics", "Fishers"),
            ("description", "Salt and tar."),
            ("role", "left over from another kind"),
        ];
        let f = facts(&p, add(&p, "Port Sel", "location", &fields)).unwrap();
        assert_eq!(f.line, "Harbour town · The Reach");
        assert_eq!(f.about, "Salt and tar.");
    }

    #[test]
    fn another_field_stands_in_for_a_blank_description_but_never_backstory() {
        let p = world();
        let about = |template, fields: &[(&str, &str)]| facts(&p, add(&p, "X", template, fields)).unwrap().about;
        assert_eq!(
            about("character", &[("motivation", "Revenge"), ("backstory", "Orphaned")]),
            "Motivation: Revenge"
        );
        assert_eq!(about("character", &[("backstory", "Orphaned")]), "");
        assert_eq!(about("object", &[("owner", "Mara")]), "Owner: Mara");
        assert_eq!(
            about("culture", &[("customs", "Salt at the door")]),
            "Customs: Salt at the door"
        );
        assert_eq!(about("custom", &[("notes", "A rumour")]), "A rumour");
    }

    #[test]
    fn the_card_sits_below_the_name_or_above_near_the_bottom() {
        let window = size(px(1000.), px(700.));
        let card = size(px(300.), px(120.));
        let name = |x: f32, y: f32| Bounds {
            origin: point(px(x), px(y)),
            size: size(px(40.), px(30.)),
        };
        assert_eq!(place(name(200., 100.), card, window), point(px(200.), px(134.)));
        assert_eq!(place(name(200., 600.), card, window), point(px(200.), px(476.)));
        assert_eq!(place(name(900., 100.), card, window), point(px(692.), px(134.)));
        assert_eq!(place(name(-20., 100.), card, window), point(px(8.), px(134.)));
        let short = size(px(1000.), px(160.));
        assert_eq!(place(name(200., 60.), card, short), point(px(200.), px(32.)));
    }
}
