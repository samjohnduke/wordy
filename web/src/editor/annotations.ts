import type { Node } from "prosemirror-model";
import { type EditorState, Plugin, PluginKey, type Transaction } from "prosemirror-state";
import { Decoration, DecorationSet, type EditorView } from "prosemirror-view";
import type { Matcher } from "../doc/mentions";
import type { NodeId } from "../doc/schema";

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
}
export interface Match {
  from: number;
  to: number;
}
interface Found {
  query: Query | undefined;
  matches: Match[];
  current: number;
}
const search = new PluginKey<Found>("search");
const NOTHING: Found = { query: undefined, matches: [], current: -1 };

export function queryPattern({ text, matchCase }: Query): RegExp | undefined {
  const escaped = text.replace(/[\\^$.*+?()[\]{}|/-]/g, "\\$&");
  return text ? new RegExp(escaped, matchCase ? "gu" : "giu") : undefined;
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
        const next = change ? { ...value, ...change } : value;
        if (!next.query) return change ? NOTHING : value;
        if (!change?.query && !tr.docChanged) return next;
        const matches = findAll(tr.doc, next.query);
        const near = matches.findIndex((match) => match.to > tr.selection.from);
        return { ...next, matches, current: near < 0 && matches.length ? 0 : near };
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
}

export function stepMatch(view: EditorView, by: 1 | -1) {
  const { matches, current } = searchState(view);
  if (!matches.length) return;
  const next = (current + by + matches.length) % matches.length;
  view.dispatch(view.state.tr.setMeta(search, { current: next }));
}

export function replaceMatch(view: EditorView, text: string) {
  const { matches, current } = searchState(view);
  const match = matches[current];
  if (match) view.dispatch(replaceIn(view.state.tr, match, text));
}

export function replaceAllMatches(view: EditorView, text: string): number {
  const { matches } = searchState(view);
  const { tr } = view.state;
  for (const match of matches.toReversed()) replaceIn(tr, match, text);
  if (matches.length) view.dispatch(tr);
  return matches.length;
}

function replaceIn(tr: Transaction, { from, to }: Match, text: string): Transaction {
  if (!text) return tr.delete(from, to);
  const marks = tr.doc.resolve(from).marksAcross(tr.doc.resolve(to)) ?? undefined;
  return tr.replaceWith(from, to, tr.doc.type.schema.text(text, marks));
}
