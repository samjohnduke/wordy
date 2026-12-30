import {
  chainCommands,
  deleteSelection,
  joinBackward,
  joinForward,
  selectAll,
  toggleMark,
} from "prosemirror-commands";
import { keymap } from "prosemirror-keymap";
import type { Mark, MarkType, Node, ResolvedPos } from "prosemirror-model";
import {
  type Command,
  type EditorState,
  Plugin,
  TextSelection,
  type Transaction,
} from "prosemirror-state";
import { type Block, HIGHLIGHTS } from "../doc/schema";
import { wordAt } from "../doc/words";
import { isFromLoro } from "./binding";
import { paragraph, schema } from "./schema";
import { smartReplacement, wrongOpeningQuote } from "./typography";

type MarkName =
  "bold" | "italic" | "underline" | "strike" | "smallcaps" | "highlight" | "link" | "comment";
const { bold, italic, underline, strike, smallcaps, highlight, link, comment } =
  schema.marks as Record<MarkName, MarkType>;

export const FORMATS = { bold, italic, underline, strike, smallcaps };
export type Format = keyof typeof FORMATS;

const isHeading = (block: Block) => block === "h1" || block === "h2" || block === "h3";
const blockOf = ($pos: ResolvedPos): Block => $pos.parent.attrs.block;

export const toggleFormat = (format: Format): Command =>
  toggleMark(FORMATS[format], null, { removeWhenPresent: false });

export function selectedParagraphs({ doc, selection }: EditorState) {
  const found: { node: Node; pos: number }[] = [];
  doc.nodesBetween(selection.from, selection.to, (node, pos) => {
    if (node.type === schema.nodes.para) found.push({ node, pos });
    return false;
  });
  return found;
}

export const setBlock =
  (block: Block): Command =>
  (state, dispatch) => {
    const paragraphs = selectedParagraphs(state);
    const next = paragraphs.every(({ node }) => node.attrs.block === block) ? "p" : block;
    const { tr } = state;
    for (const { pos } of paragraphs) tr.setNodeAttribute(pos, "block", next);
    dispatch?.(tr.scrollIntoView());
    return true;
  };

const isEmptyQuote = ($pos: ResolvedPos) => blockOf($pos) === "quote" && !$pos.parent.content.size;

const enter: Command = (state, dispatch) => {
  if (state.selection.empty && isEmptyQuote(state.selection.$from)) return demote(state, dispatch);
  const tr = state.tr.deleteSelection();
  const { $from } = tr.selection;
  const block = blockOf($from);
  const atEnd = $from.parentOffset === $from.parent.content.size;
  if (block === "break") {
    const after = $from.after(1);
    tr.insert(after, paragraph()).setSelection(TextSelection.create(tr.doc, after + 1));
  } else {
    tr.split($from.pos);
    if (isHeading(block) && atEnd) tr.setNodeAttribute(tr.selection.$from.before(1), "block", "p");
  }
  dispatch?.(tr.scrollIntoView());
  return true;
};

const demote: Command = (state, dispatch) => {
  const { $cursor } = state.selection as TextSelection;
  if (!$cursor || $cursor.parentOffset || blockOf($cursor) === "p") return false;
  if (!$cursor.parent.content.size && !isEmptyQuote($cursor)) return false;
  dispatch?.(state.tr.setNodeAttribute($cursor.before(1), "block", "p"));
  return true;
};

/** Joining with a scene break removes the break, rather than pulling text into it. */
const removeBreak =
  (direction: -1 | 1): Command =>
  (state, dispatch) => {
    const { $cursor } = state.selection as TextSelection;
    if (!$cursor) return false;
    if ($cursor.parentOffset !== (direction < 0 ? 0 : $cursor.parent.content.size)) return false;
    const index = $cursor.index(0) + direction;
    const neighbour =
      index >= 0 && index < state.doc.childCount ? state.doc.child(index) : undefined;
    const own = blockOf($cursor) === "break";
    if (!neighbour || (!own && neighbour.attrs.block !== "break")) return false;
    const start = own
      ? $cursor.before(1)
      : direction < 0
        ? $cursor.before(1) - neighbour.nodeSize
        : $cursor.after(1);
    const size = own ? $cursor.parent.nodeSize : neighbour.nodeSize;
    const tr = state.tr.delete(start, start + size);
    if (own) tr.setSelection(TextSelection.near(tr.doc.resolve(start), direction));
    dispatch?.(tr.scrollIntoView());
    return true;
  };

/** Expects a caret, not a range. */
function sceneBreak(tr: Transaction): Transaction {
  const { $from } = tr.selection;
  if (!$from.parent.content.size) {
    const start = $from.before(1);
    tr.setNodeAttribute(start, "block", "break");
    tr.insert(start + 2, paragraph());
    return tr.setSelection(TextSelection.create(tr.doc, start + 3)).scrollIntoView();
  }
  const heading = isHeading(blockOf($from));
  tr.split($from.pos);
  const second = tr.selection.$from.before(1);
  tr.insert(second, paragraph("break"));
  if (heading) tr.setNodeAttribute(second + 2, "block", "p");
  return tr.setSelection(TextSelection.create(tr.doc, second + 3)).scrollIntoView();
}

export const insertSceneBreak: Command = (state, dispatch) => {
  dispatch?.(sceneBreak(state.tr.deleteSelection()));
  return true;
};

export const setHighlight =
  (color: string | null): Command =>
  (state, dispatch) => {
    const { from, to, empty } = state.selection;
    if (empty) {
      dispatch?.(
        color
          ? state.tr.addStoredMark(highlight.create({ value: color }))
          : state.tr.removeStoredMark(highlight),
      );
      return true;
    }
    dispatch?.(
      color
        ? state.tr.addMark(from, to, highlight.create({ value: color }))
        : state.tr.removeMark(from, to, highlight),
    );
    return true;
  };

export function activeMarks({ selection, storedMarks, doc }: EditorState) {
  if (selection.empty) return storedMarks ?? selection.$from.marks();
  let marks: readonly Mark[] | undefined;
  doc.nodesBetween(selection.from, selection.to, (node) => {
    if (node.isText) marks = marks ? marks.filter((mark) => mark.isInSet(node.marks)) : node.marks;
  });
  return marks ?? [];
}

const cycleHighlight: Command = (state, dispatch) => {
  const current = activeMarks(state).find((mark) => mark.type === highlight)?.attrs.value;
  const next = HIGHLIGHTS[current ? HIGHLIGHTS.indexOf(current) + 1 : 0];
  return setHighlight(next ?? null)(state, dispatch);
};

export const clearFormatting: Command = (state, dispatch) => {
  const { from, to, empty } = state.selection;
  const { tr } = state;
  for (const type of [...Object.values(FORMATS), highlight, link])
    if (empty) tr.removeStoredMark(type);
    else tr.removeMark(from, to, type);
  dispatch?.(tr);
  return true;
};

/** The selection, or else the word under the caret, provided there is something visible in it. */
export function markableRange({ selection, doc }: EditorState) {
  let { from, to } = selection;
  if (selection.empty) {
    const { $from } = selection;
    const word = wordAt($from.parent.textContent, $from.parentOffset);
    if (!word) return undefined;
    [from, to] = [$from.start() + word.from, $from.start() + word.to];
  }
  return /\S/.test(doc.textBetween(from, to)) ? { from, to } : undefined;
}

export const addCommentMark =
  (id: string): Command =>
  (state, dispatch) => {
    const range = markableRange(state);
    if (!range) return false;
    dispatch?.(state.tr.addMark(range.from, range.to, comment.create({ value: id })));
    return true;
  };

export const setLink =
  (entity: string, title: string, replace?: { from: number; to: number }): Command =>
  (state, dispatch) => {
    const { from, to } = replace ?? state.selection;
    const mark = link.create({ value: entity });
    const { tr } = state;
    if (replace || from === to) {
      const marks = tr.doc
        .resolve(from)
        .marks()
        .filter((other) => other.type !== comment);
      tr.replaceWith(from, to, schema.text(title, mark.addToSet(marks)));
      tr.setSelection(TextSelection.create(tr.doc, from + title.length)).removeStoredMark(link);
    } else tr.addMark(from, to, mark);
    dispatch?.(tr.scrollIntoView());
    return true;
  };

/** The whole stretch around the caret that carries one mark. */
export function markRange(doc: Node, pos: number, type: MarkType, value?: string) {
  const $pos = doc.resolve(pos);
  let range: { from: number; to: number; value: string } | undefined;
  let result: typeof range;
  $pos.parent.forEach((node, offset) => {
    const mark = node.marks.find(
      (other) => other.type === type && (value === undefined || other.attrs.value === value),
    );
    const from = $pos.start() + offset;
    if (!mark) range = undefined;
    else if (range?.value === mark.attrs.value) range!.to = from + node.nodeSize;
    else range = { from, to: from + node.nodeSize, value: mark.attrs.value };
    if (range && range.from <= pos && range.to >= pos) result = range;
  });
  return result;
}

export const removeLink: Command = (state, dispatch) => {
  const { from, to, empty } = state.selection;
  const range = empty ? markRange(state.doc, from, link) : { from, to };
  if (!range) return false;
  dispatch?.(state.tr.removeMark(range.from, range.to, link));
  return true;
};

export function removeCommentMarks(state: EditorState, id: string): Transaction {
  return state.tr.removeMark(0, state.doc.content.size, comment.create({ value: id }));
}

export interface EditorActions {
  undo: Command;
  redo: Command;
  pickLink: (opened?: { from: number; to: number }) => void;
  comment: () => void;
  editComment: () => void;
}

export function editingPlugins(actions: EditorActions): Plugin[] {
  const call =
    (action: () => void): Command =>
    () => {
      action();
      return true;
    };
  return [
    new Plugin({
      props: {
        handleTextInput(view, from, to, text) {
          const { state } = view;
          const $from = state.doc.resolve(from);
          const before = $from.parent.textBetween(0, $from.parentOffset);
          if (blockOf($from) === "break") {
            const after = $from.after(1);
            const tr = state.tr.insert(after, paragraph("p", schema.text(text)));
            view.dispatch(
              tr
                .setSelection(TextSelection.create(tr.doc, after + 1 + text.length))
                .scrollIntoView(),
            );
            return true;
          }
          if (text === "*" && before === "**" && $from.parent.textContent === "**") {
            view.dispatch(sceneBreak(state.tr.delete($from.start(), to)));
            return true;
          }
          if (text === "[" && before.endsWith("[")) {
            view.dispatch(state.tr.insertText(text, from, to));
            actions.pickLink({ from: from - 1, to: from + 1 });
            return true;
          }
          const smart = smartReplacement(before, text);
          const back = wrongOpeningQuote(before, text);
          if (!smart && !back) return false;
          const tr = state.tr.insertText(smart?.insert ?? text, from - (smart?.remove ?? 0), to);
          if (back) {
            const quote = from - back;
            const { marks } = state.doc.nodeAt(quote)!;
            tr.replaceWith(quote, quote + 1, schema.text("’", marks));
          }
          view.dispatch(tr.scrollIntoView());
          return true;
        },
      },
      // Input methods write into the page directly, bypassing `handleTextInput`.
      appendTransaction(transactions, _, state) {
        if (!transactions.some((tr) => tr.docChanged && !isFromLoro(tr))) return null;
        const { tr } = state;
        state.doc.forEach((node, pos) => {
          if (node.attrs.block === "break" && node.content.size)
            tr.setNodeAttribute(pos, "block", "p");
        });
        return tr.docChanged ? tr : null;
      },
    }),
    keymap({
      Enter: enter,
      "Shift-Enter": enter,
      Backspace: chainCommands(deleteSelection, demote, removeBreak(-1), joinBackward),
      "Mod-Backspace": chainCommands(deleteSelection, demote, removeBreak(-1), joinBackward),
      Delete: chainCommands(deleteSelection, removeBreak(1), joinForward),
      "Mod-Delete": chainCommands(deleteSelection, removeBreak(1), joinForward),
      "Mod-a": selectAll,
      "Mod-z": actions.undo,
      "Mod-Shift-z": actions.redo,
      "Mod-y": actions.redo,
      "Mod-b": toggleFormat("bold"),
      "Mod-i": toggleFormat("italic"),
      "Mod-u": toggleFormat("underline"),
      "Mod-Shift-x": toggleFormat("strike"),
      "Mod-Shift-k": toggleFormat("smallcaps"),
      "Mod-Shift-h": cycleHighlight,
      "Mod-\\": clearFormatting,
      "Mod-Alt-0": setBlock("p"),
      "Mod-Alt-1": setBlock("h1"),
      "Mod-Alt-2": setBlock("h2"),
      "Mod-Alt-3": setBlock("h3"),
      // Shift-Mod-Q logs out of a Mac and closes some browsers elsewhere.
      "Mod-Alt-4": setBlock("quote"),
      "Mod-Shift-Enter": insertSceneBreak,
      "Mod-k": call(() => actions.pickLink()),
      "Mod-Shift-l": removeLink,
      "Mod-Shift-m": call(actions.comment),
      "Mod-Shift-e": call(actions.editComment),
    }),
  ];
}
