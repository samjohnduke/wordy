//! `ProseElement`: lays out, paints, and hit-tests a `ProseEditor`.
//!
//! Each paragraph is shaped as one wrapped line (gpui's text system caches
//! shaping and wrapping across frames, so unchanged paragraphs cost a hash
//! lookup). Prepaint logs at debug level when a frame takes over 8 ms. The resulting
//! geometry is published to the editor as a `FrameLayout` so keyboard
//! movement, mouse clicks, and the IME bridge can all hit-test against the
//! same numbers the painter used.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use wordy_doc::{Block, Diff, Highlight, Paragraph, Paragraphs};

use crate::editor::{MentionSpan, ProseEditor};
use crate::hover::Name;
use crate::style::EditorStyle;

pub(crate) struct ParaLayout {
    /// Top of the paragraph relative to the content origin.
    pub y: Pixels,
    pub height: Pixels,
    pub line_height: Pixels,
    pub indent: Pixels,
    pub line: WrappedLine,
    pub align: TextAlign,
}

impl ParaLayout {
    /// Byte offsets at which each wrapped row starts.
    pub fn row_starts(&self) -> Vec<usize> {
        let mut rows = vec![0usize];
        let layout = &self.line.unwrapped_layout;
        for b in self.line.wrap_boundaries.iter() {
            if let Some(glyph) = layout.runs.get(b.run_ix).and_then(|r| r.glyphs.get(b.glyph_ix)) {
                rows.push(glyph.index);
            }
        }
        rows
    }

    /// Window-space box of `bytes`, which lie on the wrapped row `row`.
    fn row_rect(&self, origin: Point<Pixels>, row: usize, row_start: usize, bytes: Range<usize>) -> Bounds<Pixels> {
        let layout = &self.line.unwrapped_layout;
        let row_x = layout.x_for_index(row_start);
        let x1 = layout.x_for_index(bytes.start) - row_x;
        let x2 = layout.x_for_index(bytes.end) - row_x;
        // Right-to-left text runs from its end to its start.
        Bounds {
            origin: point(
                origin.x + self.indent + x1.min(x2),
                origin.y + self.y + self.line_height * row as f32,
            ),
            size: size((x2 - x1).abs(), self.line_height),
        }
    }
}

/// The parts of `bytes` that show on each wrapped row, as (row, bytes). The
/// spaces a wrap swallows at the end of a row hang in the margin, so they are
/// left out.
fn visible_segments(text: &str, rows: &[usize], bytes: Range<usize>) -> Vec<(usize, Range<usize>)> {
    let mut out = Vec::new();
    for (row, start) in rows.iter().enumerate() {
        let end = rows.get(row + 1).copied().unwrap_or(text.len());
        let (a, b) = (bytes.start.max(*start), bytes.end.min(end));
        if a < b {
            let shown = text[a..b].trim_end().len();
            if shown > 0 {
                out.push((row, a..a + shown));
            }
        }
    }
    out
}

/// A comment laid out in the right margin.
pub(crate) struct CommentCard {
    pub id: String,
    /// Window-space bounds (already scrolled).
    pub bounds: Bounds<Pixels>,
    pub resolved: bool,
    /// `None` for a marker, drawn when there is no room for the text.
    line: Option<WrappedLine>,
    line_height: Pixels,
}

impl CommentCard {
    pub fn is_marker(&self) -> bool {
        self.line.is_none()
    }
}

pub(crate) struct FrameLayout {
    /// The text this was laid out from; the editor's may since have changed.
    pub text: Rc<Paragraphs>,
    /// Window-space origin of the element.
    pub bounds_origin: Point<Pixels>,
    /// Window-space origin of the text column (already scrolled).
    pub origin: Point<Pixels>,
    #[allow(dead_code)]
    pub wrap_width: Pixels,
    pub view_width: Pixels,
    /// Viewport height the frame was laid out for.
    pub view_height: Pixels,
    pub paras: Vec<ParaLayout>,
    pub max_scroll: Pixels,
    pub cards: Vec<CommentCard>,
}

impl FrameLayout {
    /// Window position and line height of the caret for a code-point offset.
    pub fn point_for_cp(&self, cp: usize, paras: &Paragraphs) -> Option<(Point<Pixels>, Pixels)> {
        let pos = paras.locate(cp);
        let pl = self.paras.get(pos.para)?;
        let p = pl.line.position_for_index(pos.byte, pl.line_height)?;
        Some((
            point(self.origin.x + pl.indent + p.x, self.origin.y + pl.y + p.y),
            pl.line_height,
        ))
    }

    /// The offset in `text` nearest a window point.
    pub fn cp_for_point(&self, pt: Point<Pixels>) -> usize {
        if self.paras.is_empty() {
            return 0;
        }
        let y = pt.y - self.origin.y;
        if y < px(0.) {
            return 0;
        }
        let ix = self
            .paras
            .iter()
            .position(|pl| y < pl.y + pl.height)
            .unwrap_or(self.paras.len() - 1);
        let pl = &self.paras[ix];
        let local_y = (y - pl.y).max(px(0.)).min(pl.height - px(1.));
        let local = point(pt.x - self.origin.x - pl.indent, local_y);
        let byte = match pl.line.closest_index_for_position(local, pl.line_height) {
            Ok(b) | Err(b) => b,
        };
        self.text.cp_at(ix, byte)
    }

    /// Code-point range of the wrapped row containing `cp`.
    pub fn row_bounds_for_cp(&self, cp: usize, paras: &Rc<Paragraphs>) -> Option<(usize, usize)> {
        if !Rc::ptr_eq(&self.text, paras) {
            return None;
        }
        let pos = paras.locate(cp);
        let pl = self.paras.get(pos.para)?;
        let para = paras.get(pos.para)?;
        let rows = pl.row_starts();
        let mut start = 0;
        let mut end = para.text.len();
        for (i, rs) in rows.iter().enumerate() {
            if pos.byte >= *rs {
                start = *rs;
                end = rows.get(i + 1).copied().unwrap_or(para.text.len());
            }
        }
        // Row end excludes the trailing space that the wrap swallowed.
        let mut end_b = end;
        if end < para.text.len() {
            while end_b > start && para.text[..end_b].ends_with(' ') {
                end_b -= 1;
            }
        }
        Some((paras.cp_at(pos.para, start), paras.cp_at(pos.para, end_b)))
    }

    /// Where a name shows: its box on each wrapped row it touches.
    pub fn name_rects(&self, name: &Range<usize>, paras: &Rc<Paragraphs>) -> Vec<(usize, Bounds<Pixels>)> {
        if !Rc::ptr_eq(&self.text, paras) {
            return Vec::new();
        }
        let ix = paras.locate(name.start).para;
        let (Some(pl), Some(para)) = (self.paras.get(ix), paras.get(ix)) else {
            return Vec::new();
        };
        let bytes = para.cp_to_byte(name.start - para.start_cp)
            ..para.cp_to_byte(name.end.min(para.newline_cp()).max(name.start) - para.start_cp);
        let rows = pl.row_starts();
        visible_segments(&para.text, &rows, bytes)
            .into_iter()
            .map(|(row, seg)| (row, pl.row_rect(self.origin, row, rows[row], seg)))
            .collect()
    }

    /// The name drawn at a window point, unlike `cp_for_point`, which gives
    /// the nearest text to anywhere. `names` are in document order.
    pub fn name_at_point(&self, pt: Point<Pixels>, names: &[MentionSpan], paras: &Rc<Paragraphs>) -> Option<Name> {
        let y = pt.y - self.origin.y;
        let ix = self.paras.partition_point(|pl| pl.y + pl.height <= y);
        let para = paras.get(ix)?;
        let first = names.partition_point(|n| n.range.start < para.start_cp);
        names[first..]
            .iter()
            .take_while(|n| n.range.start < para.end_cp())
            .find_map(|n| {
                let (row, _) = self
                    .name_rects(&n.range, paras)
                    .into_iter()
                    .find(|(_, rect)| rect.contains(&pt))?;
                Some(Name {
                    range: n.range.clone(),
                    row,
                })
            })
    }
}

/// Why a span gets an extra underline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Underline {
    Mention,
    Ambiguous,
    Spelling,
}

struct Palette {
    fg: Hsla,
    muted: Hsla,
    link: Hsla,
    selection: Hsla,
    caret: Hsla,
    comment: Hsla,
    comment_active: Hsla,
    search: Hsla,
    search_active: Hsla,
    card_bg: Hsla,
    card_border: Hsla,
    accent: Hsla,
    mention: Hsla,
    ambiguous: Hsla,
    spelling: Hsla,
    /// Paragraphs outside the caret's in focus mode.
    dim: Hsla,
    /// Version compare: inserted and deleted words.
    diff_ins: Hsla,
    diff_del: Hsla,
}

/// Translucent highlighter colour for a mark; reads on light and dark pages.
pub fn highlight_color(h: Highlight) -> Hsla {
    match h {
        Highlight::Yellow => hsla(0.14, 0.9, 0.6, 0.45),
        Highlight::Green => hsla(0.33, 0.7, 0.55, 0.4),
        Highlight::Blue => hsla(0.58, 0.9, 0.65, 0.4),
        Highlight::Pink => hsla(0.92, 0.9, 0.7, 0.45),
        Highlight::Grey => hsla(0.0, 0.0, 0.6, 0.4),
    }
}

impl Palette {
    fn from_theme(cx: &App) -> Self {
        let t = cx.theme();
        Palette {
            fg: t.foreground,
            muted: t.muted_foreground,
            link: t.link,
            selection: t.selection,
            caret: t.caret,
            comment: hsla(0.08, 0.9, 0.6, 0.22),
            comment_active: hsla(0.08, 0.9, 0.55, 0.5),
            search: hsla(0.14, 0.9, 0.55, 0.3),
            search_active: hsla(0.08, 0.95, 0.5, 0.6),
            card_bg: t.popover,
            card_border: t.border,
            accent: t.primary,
            mention: t.primary.opacity(0.75),
            ambiguous: hsla(0.08, 0.9, 0.5, 0.95),
            spelling: hsla(0.0, 0.85, 0.55, 0.95),
            dim: t.foreground.opacity(0.35),
            diff_ins: hsla(0.36, 0.7, 0.5, 0.35),
            diff_del: hsla(0.0, 0.8, 0.55, 0.3),
        }
    }
}

const CARD_MIN_MARGIN: Pixels = px(140.);
const CARD_MAX_WIDTH: Pixels = px(240.);
const CARD_PAD: Pixels = px(8.);
const CARD_GAP: Pixels = px(6.);
const CARD_FONT: Pixels = px(12.);
const MARKER_SIZE: Pixels = px(18.);
/// Kept clear for the scrollbar.
const EDGE_GAP: Pixels = px(16.);

/// How wide a note's card is, or `None` when the margin only fits a marker.
fn card_width(margin: Pixels) -> Option<Pixels> {
    let avail = margin - px(24.);
    (avail >= CARD_MIN_MARGIN).then(|| CARD_MAX_WIDTH.min(avail - px(8.)))
}

fn marker_left(column_right: Pixels, page_right: Pixels) -> Pixels {
    (column_right + px(8.)).min(page_right - EDGE_GAP - MARKER_SIZE)
}

/// A small sheet of paper with lines of writing on it.
fn paint_marker(window: &mut Window, b: Bounds<Pixels>, active: bool, resolved: bool, pal: &Palette) {
    let ink = match (active, resolved) {
        (true, _) => pal.accent,
        (_, true) => pal.muted,
        _ => pal.comment_active.alpha(1.),
    };
    window.paint_quad(
        fill(b, pal.card_bg)
            .corner_radii(px(4.))
            .border_widths(px(1.))
            .border_color(ink),
    );
    for (top, width) in [(5., 10.), (8.5, 10.), (12., 6.)] {
        let line = Bounds {
            origin: point(b.origin.x + px(4.), b.origin.y + px(top)),
            size: size(px(width), px(1.)),
        };
        window.paint_quad(fill(line, ink));
    }
}

/// Paint a code-point range as row-by-row quads.
fn paint_cp_range(
    window: &mut Window,
    frame: &FrameLayout,
    paras: &Paragraphs,
    r: std::ops::Range<usize>,
    color: Hsla,
    newline_width: Pixels,
    (top, bottom): (Pixels, Pixels),
) {
    if r.is_empty() {
        return;
    }
    for (ix, para) in paras.iter().enumerate() {
        if para.end_cp() <= r.start || para.start_cp >= r.end {
            continue;
        }
        let Some(pl) = frame.paras.get(ix) else {
            continue;
        };
        let para_top = frame.origin.y + pl.y;
        if para_top + pl.height < top || para_top > bottom {
            continue;
        }
        let sa = para.cp_to_byte(r.start.max(para.start_cp) - para.start_cp);
        let sb = para.cp_to_byte(r.end.min(para.newline_cp()) - para.start_cp);
        let includes_newline = r.end > para.newline_cp();
        let rows = pl.row_starts();
        for (ri, rs) in rows.iter().enumerate() {
            let re = rows.get(ri + 1).copied().unwrap_or(para.text.len());
            let seg_s = sa.max(*rs);
            let seg_e = sb.min(re);
            if seg_s > seg_e {
                continue;
            }
            let last_row = ri + 1 == rows.len();
            if seg_s == seg_e && !(includes_newline && last_row) {
                continue;
            }
            let mut rect = pl.row_rect(frame.origin, ri, *rs, seg_s..seg_e);
            if includes_newline && last_row {
                rect.size.width += newline_width;
            }
            window.paint_quad(fill(rect, color));
        }
    }
}

pub struct ProseElement {
    editor: Entity<ProseEditor>,
}

impl ProseElement {
    pub fn new(editor: Entity<ProseEditor>) -> Self {
        Self { editor }
    }

    fn runs_for(
        para: &Paragraph,
        style: &EditorStyle,
        pal: &Palette,
        active_comment: Option<&str>,
        show_resolved_comments: &dyn Fn(&str) -> bool,
        mentions: &[(Range<usize>, Underline)],
        dim: bool,
    ) -> (SharedString, Vec<TextRun>) {
        let family = style.font_family.clone();
        let base_weight = if para.block.is_heading() {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        let base_italic = para.block == Block::Quote;

        if para.block == Block::Break {
            let s: SharedString = "* * *".into();
            let run = TextRun {
                len: s.len(),
                font: Font {
                    family,
                    features: FontFeatures::default(),
                    fallbacks: None,
                    weight: FontWeight::NORMAL,
                    style: FontStyle::Normal,
                },
                color: pal.muted,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            return (s, vec![run]);
        }

        let mut runs = Vec::with_capacity(para.runs.len());
        for r in &para.runs {
            let m = &r.marks;
            let weight = if m.bold { FontWeight::BOLD } else { base_weight };
            let italic = m.italic ^ base_italic;
            let color = if dim {
                pal.dim
            } else if m.link.is_some() {
                pal.link
            } else if para.block == Block::Quote {
                pal.muted
            } else {
                pal.fg
            };
            let features = if m.smallcaps {
                FontFeatures(Arc::new(vec![("smcp".to_string(), 1)]))
            } else {
                FontFeatures::default()
            };
            let background_color = if let Some(d) = m.diff {
                Some(match d {
                    Diff::Ins => pal.diff_ins,
                    Diff::Del => pal.diff_del,
                })
            } else if let Some(h) = m.highlight {
                Some(highlight_color(h))
            } else {
                match &m.comment {
                    Some(id) if active_comment == Some(id.as_str()) => Some(pal.comment_active),
                    Some(id) if show_resolved_comments(id) => Some(pal.comment),
                    _ => None,
                }
            };
            runs.push(TextRun {
                len: r.text.len(),
                font: Font {
                    family: family.clone(),
                    features,
                    fallbacks: None,
                    weight,
                    style: if italic { FontStyle::Italic } else { FontStyle::Normal },
                },
                color,
                background_color,
                underline: (m.underline || m.link.is_some()).then_some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(color),
                    wavy: false,
                }),
                strikethrough: (m.strike || m.diff == Some(Diff::Del)).then_some(StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(color),
                }),
            });
        }
        if !mentions.is_empty() {
            runs = Self::decorate_mentions(runs, mentions, dim, pal);
        }
        (SharedString::from(para.text.clone()), runs)
    }

    /// Split runs at decoration boundaries and underline the decorated spans.
    fn decorate_mentions(
        runs: Vec<TextRun>,
        mentions: &[(Range<usize>, Underline)],
        dim: bool,
        pal: &Palette,
    ) -> Vec<TextRun> {
        let mut cuts: Vec<usize> = mentions.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut out = Vec::with_capacity(runs.len() + cuts.len());
        let mut start = 0usize;
        for run in runs {
            let end = start + run.len;
            let mut piece_start = start;
            for &c in cuts.iter().filter(|&&c| c > start && c < end) {
                let mut piece = run.clone();
                piece.len = c - piece_start;
                out.push(piece);
                piece_start = c;
            }
            let mut last = run.clone();
            last.len = end - piece_start;
            out.push(last);
            start = end;
        }
        let mut pos = 0usize;
        for run in &mut out {
            let r = pos..pos + run.len;
            if let Some((_, kind)) = mentions.iter().find(|(m, _)| m.start <= r.start && r.end <= m.end) {
                if run.underline.is_none() {
                    let (color, wavy) = match kind {
                        Underline::Mention => (if dim { pal.dim } else { pal.mention }, false),
                        Underline::Ambiguous => (if dim { pal.dim } else { pal.ambiguous }, true),
                        Underline::Spelling => (pal.spelling, true),
                    };
                    run.underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(color),
                        wavy,
                    });
                }
            }
            pos = r.end;
        }
        out
    }
}

impl IntoElement for ProseElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

pub struct ProsePrepaint {
    hitbox: Hitbox,
    markers: Vec<Hitbox>,
}

impl Element for ProseElement {
    type RequestLayoutState = ();
    type PrepaintState = ProsePrepaint;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("prose-element".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        style.flex_grow = 1.0;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> ProsePrepaint {
        let started = std::time::Instant::now();
        let pal = Palette::from_theme(cx);

        let (style, scroll_y, want_scroll, head, frame_cell, active_comment, anchors, typewriter, dim_inactive) = {
            let e = self.editor.read(cx);
            (
                e.style.clone(),
                e.scroll_y.get(),
                e.scroll_to_cursor,
                e.selection().head,
                e.frame.clone(),
                e.active_comment(),
                e.comment_anchors(),
                e.typewriter,
                e.dim_inactive,
            )
        };
        let paras = self.editor.read(cx).paragraphs_rc();
        // Typewriter mode needs half a view of slack above the text so the
        // first line can sit at the centre too.
        let padding_top = style.padding_top + if typewriter { bounds.size.height * 0.5 } else { px(0.) };
        let caret_para = paras.locate(head).para;
        let visible_comment = |id: &str| anchors.iter().any(|a| a.id == id);
        // Mentions and misspellings as byte ranges within their paragraph.
        let mut para_mentions: Vec<Vec<(Range<usize>, Underline)>> = vec![Vec::new(); paras.len()];
        {
            let e = self.editor.read(cx);
            let focused = e.focus.is_focused(window);
            let spans = e
                .mentions()
                .iter()
                .map(|m| {
                    (
                        m.range.clone(),
                        if m.is_ambiguous() {
                            Underline::Ambiguous
                        } else {
                            Underline::Mention
                        },
                    )
                })
                .chain(
                    e.misspellings
                        .iter()
                        // The word being typed is not flagged until the caret leaves it.
                        .filter(|r| !(focused && r.start < head && head <= r.end))
                        .map(|r| (r.clone(), Underline::Spelling)),
                );
            for (range, kind) in spans {
                let pos = paras.locate(range.start);
                if let Some(p) = paras.get(pos.para) {
                    let end_cp = range.end.min(p.end_cp()).max(range.start);
                    let a = p.cp_to_byte(range.start - p.start_cp);
                    let b = p.cp_to_byte(end_cp - p.start_cp);
                    if b > a {
                        para_mentions[pos.para].push((a..b, kind));
                    }
                }
            }
        }

        let wrap_width = (bounds.size.width - style.padding_x * 2.)
            .min(style.max_width)
            .max(px(120.));
        let column_x = bounds.origin.x + (bounds.size.width - wrap_width) * 0.5;

        let text_system = window.text_system().clone();
        let mut layouts: Vec<ParaLayout> = Vec::with_capacity(paras.len());
        let mut y = px(0.);
        let mut prev: Option<Block> = None;
        for (pix, para) in paras.iter().enumerate() {
            let font_size = style.font_size_for(para.block);
            let line_height = style.line_height_for(para.block);
            let dim = dim_inactive && pix != caret_para;
            let (text, runs) = Self::runs_for(
                para,
                &style,
                &pal,
                active_comment.as_deref(),
                &visible_comment,
                &para_mentions[pix],
                dim,
            );
            y += style.space_before(para.block, prev);
            let line = text_system
                .shape_text(text, font_size, &runs, Some(wrap_width), None)
                .ok()
                .and_then(|mut v| v.pop())
                .unwrap_or_default();
            let rows = line.wrap_boundaries.len() + 1;
            let height = line_height * rows as f32;
            let (indent, align) = match para.block {
                Block::Break => ((wrap_width - line.width()) * 0.5, TextAlign::Left),
                Block::Quote => (px(32.), TextAlign::Left),
                _ => (px(0.), TextAlign::Left),
            };
            layouts.push(ParaLayout {
                y,
                height,
                line_height,
                indent,
                line,
                align,
            });
            y += height;
            prev = Some(para.block);
        }
        let text_height = y;
        let content_height = padding_top + text_height + bounds.size.height * 0.5;
        let max_scroll = (content_height - bounds.size.height).max(px(0.));

        // A new wrap width or viewport height moves every line, so bring the
        // caret back into view (or back to centre) as if it had just moved.
        let relaid = frame_cell
            .borrow()
            .as_ref()
            .map(|f| f.wrap_width != wrap_width || f.view_height != bounds.size.height)
            .unwrap_or(false);
        let want_scroll = want_scroll || relaid;
        let mut scroll_y = scroll_y.max(px(0.)).min(max_scroll);
        if want_scroll {
            let pos = paras.locate(head);
            if let Some(pl) = layouts.get(pos.para) {
                if let Some(p) = pl.line.position_for_index(pos.byte, pl.line_height) {
                    let caret_top = padding_top + pl.y + p.y;
                    let caret_bottom = caret_top + pl.line_height;
                    let margin = pl.line_height * 1.5;
                    let view_h = bounds.size.height;
                    if typewriter {
                        scroll_y = (caret_top + pl.line_height * 0.5 - view_h * 0.5)
                            .max(px(0.))
                            .min(max_scroll);
                    } else if caret_top - scroll_y < margin {
                        scroll_y = (caret_top - margin).max(px(0.));
                    } else if caret_bottom - scroll_y > view_h - margin {
                        scroll_y = (caret_bottom - view_h + margin).min(max_scroll);
                    }
                }
            }
        }

        let origin = point(column_x, bounds.origin.y + padding_top - scroll_y);

        // Comment cards in the right margin, stacked so they never overlap.
        let mut cards = Vec::new();
        if !anchors.is_empty() {
            let column_right = column_x + wrap_width;
            let page_right = bounds.origin.x + bounds.size.width;
            let card_w = card_width(page_right - column_right);
            let card_x = match card_w {
                Some(_) => column_right + px(16.),
                None => marker_left(column_right, page_right),
            };
            let ui_font = window.text_style().font();
            let line_height = CARD_FONT * 1.4;
            let mut next_y = origin.y;
            let frame_tmp = FrameLayout {
                text: paras.clone(),
                bounds_origin: bounds.origin,
                origin,
                wrap_width,
                view_width: bounds.size.width,
                view_height: bounds.size.height,
                paras: layouts,
                max_scroll,
                cards: Vec::new(),
            };
            for a in &anchors {
                let anchor_y = frame_tmp
                    .point_for_cp(a.range.start, &paras)
                    .map(|(p, _)| p.y)
                    .unwrap_or(next_y);
                let y = anchor_y.max(next_y);
                let Some(card_w) = card_w else {
                    cards.push(CommentCard {
                        id: a.id.clone(),
                        bounds: Bounds {
                            origin: point(card_x, y),
                            size: size(MARKER_SIZE, MARKER_SIZE),
                        },
                        resolved: a.resolved,
                        line: None,
                        line_height,
                    });
                    next_y = y + MARKER_SIZE + CARD_GAP;
                    continue;
                };
                let empty = a.text.trim().is_empty();
                let text: SharedString = if empty {
                    "Add a note…".into()
                } else {
                    a.text.replace('\n', " ").into()
                };
                let run = TextRun {
                    len: text.len(),
                    font: ui_font.clone(),
                    color: if empty || a.resolved { pal.muted } else { pal.fg },
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = text_system
                    .shape_text(text, CARD_FONT, &[run], Some(card_w - CARD_PAD * 2.), None)
                    .ok()
                    .and_then(|mut v| v.pop())
                    .unwrap_or_default();
                let rows = line.wrap_boundaries.len() + 1;
                let h = line_height * rows as f32 + CARD_PAD * 2.;
                cards.push(CommentCard {
                    id: a.id.clone(),
                    bounds: Bounds {
                        origin: point(card_x, y),
                        size: size(card_w, h),
                    },
                    resolved: a.resolved,
                    line: Some(line),
                    line_height,
                });
                next_y = y + h + CARD_GAP;
            }
            layouts = frame_tmp.paras;
        }

        let frame = FrameLayout {
            text: paras.clone(),
            bounds_origin: bounds.origin,
            origin,
            wrap_width,
            view_width: bounds.size.width,
            view_height: bounds.size.height,
            paras: layouts,
            max_scroll,
            cards,
        };
        *frame_cell.borrow_mut() = Some(frame);
        self.editor.update(cx, |e, _| {
            e.scroll_y.set(scroll_y);
            e.scroll_to_cursor = false;
        });

        let took = started.elapsed();
        if took > std::time::Duration::from_millis(8) {
            tracing::debug!("slow prose prepaint: {took:?} for {} paragraphs", paras.len());
        }

        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let markers = frame_cell
            .borrow()
            .iter()
            .flat_map(|f| f.cards.iter().filter(|c| c.is_marker()))
            .map(|c| window.insert_hitbox(c.bounds, HitboxBehavior::Normal))
            .collect();
        ProsePrepaint { hitbox, markers }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut ProsePrepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let pal = Palette::from_theme(cx);

        let (focus, sel, blink_on, frame_cell, paras, font_size, matches, match_ix, active_comment, editing) = {
            let e = self.editor.read(cx);
            (
                e.focus.clone(),
                e.selection(),
                e.blink_on,
                e.frame.clone(),
                e.paragraphs_rc(),
                e.style.font_size,
                e.matches.clone(),
                e.match_ix,
                e.active_comment(),
                e.is_editing_comment(),
            )
        };
        let focused = focus.is_focused(window);

        window.handle_input(&focus, ElementInputHandler::new(bounds, self.editor.clone()), cx);
        window.set_cursor_style(CursorStyle::IBeam, &prepaint.hitbox);
        for marker in &prepaint.markers {
            window.set_cursor_style(CursorStyle::PointingHand, marker);
        }

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let frame = frame_cell.borrow();
            let Some(frame) = frame.as_ref() else { return };
            let top = bounds.origin.y;
            let bottom = bounds.origin.y + bounds.size.height;

            let nl_w = font_size * 0.35;

            // Search matches, then the selection on top.
            for (i, m) in matches.iter().enumerate() {
                let color = if Some(i) == match_ix {
                    pal.search_active
                } else {
                    pal.search
                };
                paint_cp_range(window, frame, &paras, m.clone(), color, nl_w, (top, bottom));
            }
            let on_current_match = match_ix.and_then(|i| matches.get(i)).is_some_and(|m| *m == sel.range());
            if !on_current_match {
                paint_cp_range(window, frame, &paras, sel.range(), pal.selection, nl_w, (top, bottom));
            }

            // Text.
            for pl in frame.paras.iter() {
                let para_top = frame.origin.y + pl.y;
                if para_top + pl.height < top || para_top > bottom {
                    continue;
                }
                let origin = point(frame.origin.x + pl.indent, para_top);
                let _ = pl
                    .line
                    .paint_background(origin, pl.line_height, pl.align, None, window, cx);
                let _ = pl.line.paint(origin, pl.line_height, pl.align, None, window, cx);
            }

            // Caret.
            if focused && blink_on && !editing {
                if let Some((pt, lh)) = frame.point_for_cp(sel.head, &paras) {
                    let rect = Bounds {
                        origin: point(pt.x - px(1.), pt.y),
                        size: size(px(2.), lh),
                    };
                    window.paint_quad(fill(rect, pal.caret));
                }
            }

            // Comment cards.
            for card in frame.cards.iter() {
                let b = card.bounds;
                if b.origin.y + b.size.height < top || b.origin.y > bottom {
                    continue;
                }
                let active = active_comment.as_deref() == Some(card.id.as_str());
                let Some(line) = &card.line else {
                    paint_marker(window, b, active, card.resolved, &pal);
                    continue;
                };
                if active && editing {
                    continue; // the overlay editor covers it
                }
                let border = if active { pal.accent } else { pal.card_border };
                window.paint_quad(
                    fill(b, pal.card_bg)
                        .corner_radii(px(6.))
                        .border_widths(px(1.))
                        .border_color(border),
                );
                let origin = point(b.origin.x + CARD_PAD, b.origin.y + CARD_PAD);
                let _ = line.paint(origin, card.line_height, TextAlign::Left, None, window, cx);
            }
        });

        // Mouse.
        let hitbox = prepaint.hitbox.clone();
        let editor = self.editor.clone();
        let focus_for_down = focus.clone();
        let frame_for_down = frame_cell.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if !phase.bubble() || !hitbox.is_hovered(window) {
                return;
            }
            if ev.button == MouseButton::Right {
                window.focus(&focus_for_down, cx);
                editor.update(cx, |e, cx| e.on_secondary_click(ev, cx));
                cx.stop_propagation();
                return;
            }
            if ev.button != MouseButton::Left {
                return;
            }
            let card = frame_for_down.borrow().as_ref().and_then(|f| {
                f.cards
                    .iter()
                    .find(|c| c.bounds.contains(&ev.position))
                    .map(|c| c.id.clone())
            });
            match card {
                Some(id) => editor.update(cx, |e, cx| e.toggle_comment(&id, window, cx)),
                None => {
                    window.focus(&focus_for_down, cx);
                    editor.update(cx, |e, cx| e.on_mouse_down(ev, window, cx));
                }
            }
            cx.stop_propagation();
        });
        let editor = self.editor.clone();
        let hitbox = prepaint.hitbox.clone();
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            let over_text = hitbox.is_hovered(window);
            let blocked = ev.pressed_button.is_some() || !window.is_window_active();
            editor.update(cx, |e, cx| {
                e.on_pointer(ev.position, over_text, blocked, cx);
                if ev.pressed_button == Some(MouseButton::Left) {
                    e.on_drag(ev.position, cx);
                }
            });
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _window, cx| {
            if phase.bubble() {
                editor.update(cx, |e, cx| e.on_pointer_left(cx));
            }
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _window, cx| {
            if !phase.bubble() {
                return;
            }
            editor.update(cx, |e, _| e.selecting = false);
        });
        let hitbox = prepaint.hitbox.clone();
        let editor = self.editor.clone();
        let line_height = self.editor.read(cx).style.body_line_height();
        window.on_mouse_event(move |ev: &ScrollWheelEvent, phase, window, cx| {
            if !phase.bubble() || !hitbox.is_hovered(window) {
                return;
            }
            let delta = ev.delta.pixel_delta(line_height);
            editor.update(cx, |e, cx| e.on_scroll(delta.y, cx));
            cx.stop_propagation();
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{card_width, marker_left, visible_segments, EDGE_GAP, MARKER_SIZE};

    #[test]
    fn a_name_that_wraps_shows_on_both_rows_without_the_swallowed_space() {
        let text = "It was Mara Voss who left";
        let rows = [0, 12];
        assert_eq!(visible_segments(text, &rows, 7..16), [(0, 7..11), (1, 12..16)]);
        assert_eq!(visible_segments(text, &rows, 7..11), [(0, 7..11)]);
        assert_eq!(visible_segments(text, &rows, 12..16), [(1, 12..16)]);
    }

    #[test]
    fn a_name_ends_with_its_letters_at_the_end_of_a_line() {
        assert_eq!(visible_segments("met Mara", &[0], 4..8), [(0, 4..8)]);
        assert_eq!(visible_segments("met Zoë", &[0], 4..8), [(0, 4..8)]);
        assert_eq!(visible_segments("", &[0], 0..0), []);
    }

    #[test]
    fn a_note_shrinks_to_a_marker_when_the_margin_is_too_narrow_for_a_card() {
        assert_eq!(card_width(px(48.)), None);
        assert_eq!(card_width(px(163.)), None);
        assert_eq!(card_width(px(164.)), Some(px(132.)));
        assert_eq!(card_width(px(600.)), Some(px(240.)));
    }

    #[test]
    fn a_marker_sits_beside_the_text_and_clear_of_the_page_edge() {
        assert_eq!(marker_left(px(552.), px(600.)), px(560.));
        let squeezed = marker_left(px(590.), px(600.));
        assert_eq!(squeezed + MARKER_SIZE + EDGE_GAP, px(600.));
    }
}
