import type { Cursor, LoroDoc, LoroEventBatch, LoroText, UndoManager } from "loro-crdt";
import type { Node } from "prosemirror-model";
import { type EditorState, TextSelection, type Transaction } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { type BodyDelta, bodyOrigin } from "../doc/project";
import { docFromDelta, flatText, fromFlat, MARK_NAMES, markValue, toFlat } from "./schema";

const FROM_LORO = "loro";
export const isFromLoro = (tr: Transaction) => tr.getMeta(FROM_LORO) === true;

/** Tells undo groups apart. Shared, because a history outlives the bindings that write to it. */
let pushes = 0;

type Saved = { anchor?: Cursor; head?: Cursor };

/** Keeps one ProseMirror view and one stored body equal, in both directions. */
export class BodyBinding {
  private view: EditorView | undefined;
  private writing = false;
  private beforeEdit: Saved = {};
  private restored: Cursor[] | undefined;
  private readonly unsubscribe: () => void;

  constructor(
    private readonly doc: LoroDoc,
    private readonly body: LoroText,
    private readonly history: UndoManager | undefined,
    private readonly onEdit?: () => void,
  ) {
    this.unsubscribe = body.subscribe((batch: LoroEventBatch) => this.pull(batch));
    history?.setOnPush((isUndo) => {
      const { anchor, head } = this.writing && isUndo ? this.beforeEdit : this.cursors();
      return { value: ++pushes, cursors: anchor && head ? [anchor, head] : [] };
    });
    history?.setOnPop((_, { cursors }) => {
      this.restored = cursors;
    });
  }

  read(): Node {
    return docFromDelta(this.body.toDelta());
  }

  attach(view: EditorView) {
    this.view = view;
  }

  destroy() {
    this.unsubscribe();
    this.history?.setOnPush(undefined);
    this.history?.setOnPop(undefined);
    this.view = undefined;
  }

  undo = () => this.travel("undo");
  redo = () => this.travel("redo");

  private travel(direction: "undo" | "redo"): boolean {
    if (!this.history || !this.view || this.view.composing) return false;
    this.restored = undefined;
    const more = () => (direction === "undo" ? this.history!.canUndo() : this.history!.canRedo());
    // A step that would change nothing is dropped and reported as `false`; carry on to the next.
    while (!this.history[direction]()) if (!more()) return false;
    const offsets = (this.restored as Cursor[] | undefined)?.map(
      (cursor) => this.doc.getCursorPos(cursor)?.offset,
    );
    if (offsets?.[0] !== undefined && offsets[1] !== undefined) {
      const { state } = this.view;
      const [anchor, head] = offsets.map((offset) => fromFlat(state.doc, offset!));
      this.view.dispatch(
        state.tr.setSelection(TextSelection.create(state.doc, anchor!, head)).scrollIntoView(),
      );
    }
    return true;
  }

  private cursors(state: EditorState | undefined = this.view?.state): Saved {
    if (!state) return {};
    const at = (pos: number) => this.body.getCursor(toFlat(state.doc, pos));
    return { anchor: at(state.selection.anchor), head: at(state.selection.head) };
  }

  /** Writes what the user's transactions changed. `before` is the state they started from. */
  push(transactions: readonly Transaction[], before: EditorState) {
    const own = transactions.filter((tr) => tr.docChanged && !isFromLoro(tr));
    if (!own.length) return;
    if (this.history) this.beforeEdit = this.cursors(before);
    const group = this.history?.topUndoValue();
    this.writing = true;
    try {
      const stored = this.body.toString();
      if (!stored.endsWith("\n")) this.body.insert(stored.length, "\n");
      for (const tr of own)
        tr.steps.forEach((_, index) => {
          let hint = Number.POSITIVE_INFINITY;
          tr.mapping.maps[index]!.forEach((from) => {
            hint = Math.min(hint, from);
          });
          writeChange(this.body, tr.docs[index]!, tr.docs[index + 1] ?? tr.doc, hint);
        });
      this.doc.commit({ origin: bodyOrigin(this.body) });
    } finally {
      this.writing = false;
    }
    // An edit merged into the group before it keeps that group's value.
    if (this.history && this.history.topUndoValue() !== group) this.onEdit?.();
    const { doc } = transactions.at(-1)!;
    if (this.body.length !== doc.content.size - doc.childCount) {
      console.error("The editor and the stored text disagreed; reloading the stored text");
      queueMicrotask(() => this.replace((offset) => offset));
    }
  }

  private pull(batch: LoroEventBatch) {
    if (this.writing || !this.view) return;
    const deltas = batch.events.flatMap(({ target, diff }) =>
      target === this.body.id && diff.type === "text" ? [diff.diff as BodyDelta] : [],
    );
    if (deltas.length)
      this.replace((offset) => deltas.reduce((at, delta) => mapOffset(at, delta), offset));
  }

  private replace(map: (offset: number) => number) {
    if (!this.view) return;
    const { state } = this.view;
    const next = this.read();
    const change = changedParagraphs(state.doc, next);
    if (!change) return;
    const { from, toBefore, toAfter } = change;
    const nodes = Array.from({ length: toAfter - from }, (_, index) => next.child(from + index));
    const tr = state.tr
      .replaceWith(startOf(state.doc, from), startOf(state.doc, toBefore), nodes)
      .setMeta(FROM_LORO, true);
    const place = (pos: number) => fromFlat(tr.doc, map(toFlat(state.doc, pos)));
    tr.setSelection(
      TextSelection.create(tr.doc, place(state.selection.anchor), place(state.selection.head)),
    );
    this.view.dispatch(tr);
  }
}

function startOf(doc: Node, index: number): number {
  let pos = 0;
  for (let at = 0; at < index; at++) pos += doc.child(at).nodeSize;
  return pos;
}

function mapOffset(offset: number, delta: BodyDelta): number {
  let at = 0;
  let mapped = offset;
  for (const part of delta) {
    if (at > mapped) break;
    if (part.insert !== undefined) {
      // Text arriving exactly at the caret goes after it, so a collaborator never pushes it along.
      if (at < mapped) mapped += part.insert.length;
      at += part.insert.length;
    } else if (part.delete !== undefined) {
      mapped -= Math.min(part.delete, mapped - at);
    } else at += part.retain ?? 0;
  }
  return mapped;
}

/** The smallest run of whole paragraphs that differs. */
function changedParagraphs(before: Node, after: Node) {
  let from = 0;
  const shorter = Math.min(before.childCount, after.childCount);
  while (from < shorter && same(before.child(from), after.child(from))) from++;
  if (from === before.childCount && from === after.childCount) return undefined;
  let tail = 0;
  while (
    tail < shorter - from &&
    same(before.child(before.childCount - 1 - tail), after.child(after.childCount - 1 - tail))
  )
    tail++;
  return { from, toBefore: before.childCount - tail, toAfter: after.childCount - tail };
}
const same = (a: Node, b: Node) => a === b || a.eq(b);

const isHighSurrogate = (text: string, index: number) =>
  (text.charCodeAt(index) & 0xfc00) === 0xd800;

function writeChange(body: LoroText, before: Node, after: Node, changedAt: number) {
  const change = changedParagraphs(before, after);
  if (!change) return;
  const { from, toBefore, toAfter } = change;
  const base = toFlat(before, startOf(before, from));
  const old = flatText(before, from, toBefore);
  const next = flatText(after, from, toAfter);

  // Repeated letters make the place of an edit ambiguous; the step says where it really was.
  const known = Number.isFinite(changedAt) ? toFlat(before, changedAt) - base : old.length;
  const limit = Math.min(old.length, next.length);
  let head = 0;
  while (head < Math.min(limit, Math.max(known, 0)) && old[head] === next[head]) head++;
  if (head && isHighSurrogate(old, head - 1)) head--;
  let tail = 0;
  while (tail < limit - head && old[old.length - 1 - tail] === next[next.length - 1 - tail]) tail++;
  if (tail && isHighSurrogate(old, old.length - tail - 1)) tail--;

  if (old.length - tail > head) body.delete(base + head, old.length - tail - head);
  if (next.length - tail > head) body.insert(base + head, next.slice(head, next.length - tail));
  if (next.length) writeMarks(body, after, from, toAfter, base, next.length);
}

interface Run {
  length: number;
  newline: boolean;
  marks: Record<string, unknown>;
}

function writeMarks(
  body: LoroText,
  doc: Node,
  from: number,
  to: number,
  base: number,
  length: number,
) {
  const wanted: Run[] = [];
  for (let index = from; index < to; index++) {
    const para = doc.child(index);
    para.forEach((text) => {
      const marks = Object.fromEntries(text.marks.map((mark) => [mark.type.name, markValue(mark)]));
      wanted.push({ length: text.nodeSize, newline: false, marks });
    });
    const block = para.attrs.block === "p" ? undefined : para.attrs.block;
    wanted.push({ length: 1, newline: true, marks: { block } });
  }
  const actual: Run[] = body.sliceDelta(base, base + length).map((run) => ({
    length: run.insert?.length ?? 0,
    newline: false,
    marks: run.attributes ?? {},
  }));

  const fixes: { key: string; from: number; to: number; value: unknown }[] = [];
  const open = new Map<string, (typeof fixes)[number]>();
  const fix = (key: string, at: number, end: number, value: unknown) => {
    const last = open.get(key);
    if (last?.to === at && last.value === value) last.to = end;
    else {
      const entry = { key, from: at, to: end, value };
      open.set(key, entry);
      fixes.push(entry);
    }
  };
  let [w, a, usedW, usedA] = [0, 0, 0, 0];
  for (let at = 0; at < length;) {
    const want = wanted[w]!;
    const have = actual[a]!;
    const step = Math.min(want.length - usedW, have.length - usedA);
    for (const key of want.newline ? ["block"] : MARK_NAMES) {
      const current = have.marks[key] ?? undefined;
      const settled = key === "block" && current === "p" ? undefined : current;
      if (settled !== want.marks[key]) fix(key, base + at, base + at + step, want.marks[key]);
    }
    at += step;
    usedW += step;
    usedA += step;
    if (usedW === want.length) [w, usedW] = [w + 1, 0];
    if (usedA === have.length) [a, usedA] = [a + 1, 0];
  }
  for (const { key, from: start, to: end, value } of fixes) {
    if (value === undefined) body.unmark({ start, end }, key);
    else body.mark({ start, end }, key, value);
  }
}
