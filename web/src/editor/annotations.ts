import type { Mark, Node } from "prosemirror-model";
import {
  type EditorState,
  Plugin,
  PluginKey,
  TextSelection,
  type Transaction,
} from "prosemirror-state";
import { Decoration, DecorationSet, type EditorView } from "prosemirror-view";
import type { Matcher } from "../doc/mentions";
import type { NodeId } from "../doc/schema";
import { schema } from "./schema";
import { smarten } from "./typography";

interface Mentions {
  matcher: Matcher;
  own: NodeId;
  marks: DecorationSet;
}
const mentions = new PluginKey<Mentions>("mentions");

function mentionsIn(para: Node, pos: number, matcher: Matcher, own: NodeId): Decoration[] {
  return matcher.scan(para.textContent, own).map(({ from, to, candidates }) =>
    Decoration.inline(pos + 1 + from, pos + 1 + to, {
      class: candidates.length > 1 ? "mention ambiguous" : "mention",
      "data-entities": candidates.join(" "),
    }),
  );
}

function rescan(tr: Transaction, { matcher, own, marks }: Mentions): DecorationSet {
  let set = marks.map(tr.mapping, tr.doc);
  tr.mapping.maps.forEach((map, index) => {
    const later = tr.mapping.slice(index + 1);
    map.forEach((_, __, start, end) => {
      const [from, to] = [later.map(start, -1), later.map(end, 1)];
      tr.doc.nodesBetween(
        Math.max(from - 1, 0),
        Math.min(to + 1, tr.doc.content.size),
        (para, pos) => {
          set = set
            .remove(set.find(pos + 1, pos + para.nodeSize - 1))
            .add(tr.doc, mentionsIn(para, pos, matcher, own));
          return false;
        },
      );
    });
  });
  return set;
}

export function mentionPlugin(matcher: Matcher, own: NodeId): Plugin<Mentions> {
  const scanAll = (doc: Node, using: Matcher): Mentions => {
    const found: Decoration[] = [];
    doc.forEach((para, pos) => {
      found.push(...mentionsIn(para, pos, using, own));
    });
    return { matcher: using, own, marks: DecorationSet.create(doc, found) };
  };
  return new Plugin<Mentions>({
    key: mentions,
    state: {
      init: (_, { doc }) => scanAll(doc, matcher),
      apply(tr, value) {
        const next = tr.getMeta(mentions) as Matcher | undefined;
        if (next) return scanAll(tr.doc, next);
        return tr.docChanged ? { ...value, marks: rescan(tr, value) } : value;
      },
    },
    props: { decorations: (state) => mentions.getState(state)?.marks },
  });
}

export function setMatcher(view: EditorView, matcher: Matcher) {
  view.dispatch(view.state.tr.setMeta(mentions, matcher));
}

export interface NameInText {
  from: number;
  to: number;
  /** More than one when entities share the name. */
  entities: NodeId[];
}

function namesIn(state: EditorState, pos: number): NameInText[] {
  const { parent, depth } = state.doc.resolve(pos);
  if (!depth) return [];
  const start = state.doc.resolve(pos).start();
  const linked: NameInText[] = [];
  parent.forEach((node, offset) => {
    const link = node.marks.find((mark) => mark.type.name === "link")?.attrs.value as
      NodeId | undefined;
    if (!link) return;
    const from = start + offset;
    const last = linked.at(-1);
    if (last?.to === from && last.entities[0] === link) last.to = from + node.nodeSize;
    else linked.push({ from, to: from + node.nodeSize, entities: [link] });
  });
  const { matcher, own } = mentions.getState(state)!;
  const detected = matcher
    .scan(parent.textContent, own)
    .map(({ from, to, candidates }) => ({
      from: start + from,
      to: start + to,
      entities: candidates,
    }))
    .filter((name) => !linked.some((link) => link.from < name.to && name.from < link.to));
  return [...linked, ...detected];
}

/** The name whose text includes the character after `pos`. */
export const nameFrom = (state: EditorState, pos: number) =>
  namesIn(state, pos).find(({ from, to }) => from <= pos && pos < to);

/** The name the caret is in, or has just been typed after. */
export const nameBeside = (state: EditorState) => {
  const { head } = state.selection;
  return nameFrom(state, head) ?? namesIn(state, head).find(({ to }) => to === head);
};

/** Marks the paragraphs being worked on, which focus mode leaves at full strength. */
export const focusPlugin = () =>
  new Plugin({
    props: {
      decorations({ doc, selection: { from, to } }) {
        const active: Decoration[] = [];
        doc.nodesBetween(from, Math.max(to, from + 1), (para, pos) => {
          active.push(Decoration.node(pos, pos + para.nodeSize, { class: "active" }));
          return false;
        });
        return DecorationSet.create(doc, active);
      },
    },
  });

export interface Query {
  text: string;
  matchCase: boolean;
  /** Ask for this whenever replacing is on offer, so what is marked is what would be replaced. */
  wholeWords?: boolean;
}
export interface Match {
  from: number;
  to: number;
}
interface Found {
  query: Query | undefined;
  matches: Match[];
  /** The match that is selected, or -1. */
  current: number;
  /** How many the last "Replace all" changed, until something else happens. */
  replaced?: number;
}
const search = new PluginKey<Found>("search");
const NOTHING: Found = { query: undefined, matches: [], current: -1 };

const LETTER = "[\\p{Alphabetic}\\p{N}\\u0300-\\u036f]";
const isLetter = new RegExp(`^${LETTER}$`, "u");
// An apostrophe joins its letters into one word ("can't"), except before the `s` of "Will's".
const WORD_START = `(?<!${LETTER}['‘’]?)`;
const WORD_END = `(?!${LETTER}|['‘’](?![sS](?!${LETTER}))${LETTER})`;

/** Follows the same rules as the desktop app's `wordy-editor/src/search.rs`. */
export function queryPattern({ text, matchCase, wholeWords }: Query): RegExp | undefined {
  if (!text) return undefined;
  const letters = [...text];
  const pattern = text
    .replace(/[\\^$.*+?()[\]{}|/]/g, "\\$&")
    .replace(/['‘’]/g, "['‘’]")
    .replace(/["“”]/g, '["“”]');
  const start = wholeWords && isLetter.test(letters[0]!) ? WORD_START : "";
  const end = wholeWords && isLetter.test(letters.at(-1)!) ? WORD_END : "";
  return new RegExp(start + pattern + end, matchCase ? "gu" : "giu");
}

function findAll(doc: Node, query: Query): Match[] {
  const pattern = queryPattern(query);
  if (!pattern) return [];
  const matches: Match[] = [];
  doc.forEach((para, pos) => {
    for (const { index, 0: text } of para.textContent.matchAll(pattern))
      matches.push({ from: pos + 1 + index, to: pos + 1 + index + text.length });
  });
  return matches;
}

export const searchPlugin = () =>
  new Plugin<Found>({
    key: search,
    state: {
      init: () => NOTHING,
      apply(tr, value) {
        const change = tr.getMeta(search) as Partial<Found> | undefined;
        const query = change && "query" in change ? change.query : value.query;
        if (!query) return NOTHING;
        if (!change && !tr.docChanged && !tr.selectionSet) return value;
        const matches =
          tr.docChanged || query !== value.query ? findAll(tr.doc, query) : value.matches;
        const { from, to } = tr.selection;
        const current = matches.findIndex((match) => match.from === from && match.to === to);
        return { query, matches, current, replaced: change?.replaced };
      },
    },
    props: {
      decorations(state) {
        const { matches, current } = search.getState(state)!;
        return DecorationSet.create(
          state.doc,
          matches.map(({ from, to }, index) =>
            Decoration.inline(from, to, { class: index === current ? "found current" : "found" }),
          ),
        );
      },
    },
  });

export const searchState = (view: EditorView) => search.getState(view.state) ?? NOTHING;

export function setQuery(view: EditorView, query: Query | undefined) {
  view.dispatch(view.state.tr.setMeta(search, { query } satisfies Partial<Found>));
  if (searchState(view).current < 0) selectMatch(view, nextFrom(view, view.state.selection.from));
}

const nextFrom = (view: EditorView, pos: number) => {
  const { matches } = searchState(view);
  return matches.find(({ from }) => from >= pos) ?? matches[0];
};

function selectMatch(view: EditorView, match: Match | undefined) {
  if (!match) return;
  const { tr } = view.state;
  view.dispatch(tr.setSelection(TextSelection.create(tr.doc, match.from, match.to)));
  // ProseMirror only scrolls to a selection while the text has the focus.
  view.dom.querySelector(".found.current")?.scrollIntoView({ block: "center" });
}

export function stepMatch(view: EditorView, by: 1 | -1) {
  const { matches } = searchState(view);
  const { from } = view.state.selection;
  if (by > 0) return selectMatch(view, nextFrom(view, from + 1));
  selectMatch(view, matches.findLast((match) => match.from < from) ?? matches.at(-1));
}

/** Replaces the selected match, if there is one, and moves on to the next. */
export function replaceMatch(view: EditorView, text: string) {
  const { matches, current } = searchState(view);
  const match = matches[current];
  if (match) {
    const { tr } = view.state;
    const end = tr.doc.content.size - match.to;
    replaceIn(tr, match, text);
    view.dispatch(tr.setSelection(TextSelection.create(tr.doc, tr.doc.content.size - end)));
  }
  selectMatch(view, nextFrom(view, view.state.selection.from));
}

export function replaceAllMatches(view: EditorView, text: string) {
  const { matches } = searchState(view);
  if (!matches.length) return;
  const { tr } = view.state;
  for (const match of matches.toReversed()) replaceIn(tr, match, text);
  view.dispatch(tr.setMeta(search, { replaced: matches.length } satisfies Partial<Found>));
}

/** The new text takes the marks of the first character it replaces and every comment on the rest. */
function replaceIn(tr: Transaction, { from, to }: Match, text: string) {
  const $from = tr.doc.resolve(from);
  const letters = [...smarten($from.parent.textBetween(0, $from.parentOffset), text)];
  if (!letters.length) return tr.delete(from, to);
  const old: (readonly Mark[])[] = [];
  tr.doc.nodesBetween(from, to, (node) => {
    if (node.isText) old.push(node.marks);
  });
  const isComment = (mark: Mark) => mark.type === schema.marks.comment;
  const marks = old[0]!.filter((mark) => !isComment(mark));
  const comments = old
    .flatMap((one) => one.filter(isComment))
    .filter((comment, index, all) => !index || !comment.eq(all[index - 1]!))
    .slice(0, letters.length);
  if (!comments.length) return tr.replaceWith(from, to, schema.text(letters.join(""), marks));
  // A character holds one comment, so several share the new text out.
  const last = comments.length - 1;
  const parts = comments.map((comment, index) =>
    schema.text(
      letters.slice(index, index === last ? undefined : index + 1).join(""),
      comment.addToSet(marks),
    ),
  );
  return tr.replaceWith(from, to, parts);
}
