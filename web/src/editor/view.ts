import type { LoroDoc, LoroText, UndoManager } from "loro-crdt";
import { Fragment, type Node, Slice } from "prosemirror-model";
import { EditorState, TextSelection } from "prosemirror-state";
import { EditorView } from "prosemirror-view";
import type { Matcher } from "../doc/mentions";
import type { NodeId } from "../doc/schema";
import { focusPlugin, mentionPlugin, searchPlugin } from "./annotations";
import { BodyBinding, isFromLoro } from "./binding";
import { type EditorActions, editingPlugins } from "./commands";
import { cleanHtml } from "./paste";
import { fromFlat, schema, toFlat } from "./schema";

export interface EditorOptions {
  doc: LoroDoc;
  body: LoroText;
  history?: UndoManager;
  /** Called for each edit that undo takes back in one go, not each letter. */
  onEdit?: () => void;
  /** Decides whether undo and redo are about this text. Each is given the text's own. */
  around?: Record<"undo" | "redo", (text: () => boolean) => boolean>;
  node: NodeId;
  matcher: Matcher;
  label: () => string;
  spellcheck: boolean;
  actions?: Omit<EditorActions, "undo" | "redo">;
  onUpdate?: (view: EditorView, change: { typed: boolean; moved: boolean }) => void;
  onComposing?: (composing: boolean) => void;
  onOpenEntity: (ids: NodeId[]) => void;
  onOpenComment?: (id: string) => void;
}

/** Without an undo history the text is read-only. */
export function createEditor(mount: HTMLElement, options: EditorOptions) {
  const { doc, body, history } = options;
  const binding = new BodyBinding(doc, body, history, options.onEdit);
  const editable = history !== undefined;
  let closed = false;
  const undo = () => options.around?.undo(binding.undo) ?? binding.undo();
  const redo = () => options.around?.redo(binding.redo) ?? binding.redo();

  const view = new EditorView(mount, {
    state: EditorState.create({
      doc: binding.read(),
      plugins: [
        ...(editable && options.actions ? editingPlugins({ ...options.actions, undo, redo }) : []),
        mentionPlugin(options.matcher, options.node),
        searchPlugin(),
        ...(editable ? [focusPlugin()] : []),
      ],
    }),
    editable: () => editable,
    attributes: () => ({
      class: "prose",
      role: "textbox",
      "aria-multiline": "true",
      "aria-label": options.label(),
      spellcheck: String(options.spellcheck),
    }),
    dispatchTransaction(tr) {
      const before = view.state;
      const { state, transactions } = before.applyTransaction(tr);
      if (!editable && transactions.some((one) => one.docChanged && !isFromLoro(one))) return;
      const typed = transactions.some((one) => one.docChanged && !isFromLoro(one));
      view.updateState(state);
      binding.push(transactions, before);
      options.onUpdate?.(view, {
        typed,
        moved: !state.selection.eq(before.selection),
      });
    },
    handleDOMEvents: {
      compositionstart: () => options.onComposing?.(true),
      // ProseMirror reads the composed text shortly after the event, so wait for it to finish.
      compositionend: () => {
        const settle = () => {
          if (closed) return;
          if (view.composing) setTimeout(settle, 20);
          else options.onComposing?.(false);
        };
        setTimeout(settle, 60);
      },
      beforeinput: (_, event) => {
        if (event.inputType !== "historyUndo" && event.inputType !== "historyRedo") return false;
        event.preventDefault();
        return event.inputType === "historyUndo" ? undo() : redo();
      },
    },
    handleClick(_, __, event) {
      const target = event.target as HTMLElement;
      const id = target.closest<HTMLElement>("[data-comment]")?.dataset.comment;
      if (id) options.onOpenComment?.(id);
      if (!event.metaKey && !event.ctrlKey) return false;
      const link = target.closest<HTMLElement>("[data-link]")?.dataset.link;
      const mention = target.closest<HTMLElement>("[data-entities]")?.dataset.entities;
      const entities = link ? [link] : mention?.split(" ");
      if (!entities) return false;
      options.onOpenEntity(entities as NodeId[]);
      return true;
    },
    transformPastedText: (text) => text.normalize("NFC"),
    transformPastedHTML: (html) => cleanHtml(html.normalize("NFC")),
    transformPasted: (slice, pastedInto) => withoutCopiedComments(slice, pastedInto.state.doc),
    clipboardTextSerializer: (slice) => {
      const lines: string[] = [];
      slice.content.forEach((node) => {
        lines.push(node.attrs.block === "break" ? "***" : node.textContent);
      });
      return lines.join("\n");
    },
    clipboardTextParser: (text, $context) => {
      const paragraphs = text
        .split(/\r\n?|\n/)
        .map((line) =>
          schema.nodes.para!.create(null, line ? schema.text(line, $context.marks()) : null),
        );
      return Slice.maxOpen(schema.node("doc", null, paragraphs).content);
    },
  });
  binding.attach(view);

  return {
    view,
    undo,
    redo,
    /** Offsets are positions in the stored text, which survive this editor being closed. */
    select(from: number, to = from) {
      const at = (offset: number) => fromFlat(view.state.doc, offset);
      const selection = TextSelection.create(view.state.doc, at(from), at(to));
      view.dispatch(view.state.tr.setSelection(selection).scrollIntoView());
    },
    selection: () => ({
      from: toFlat(view.state.doc, view.state.selection.from),
      to: toFlat(view.state.doc, view.state.selection.to),
    }),
    destroy() {
      closed = true;
      options.onComposing?.(false);
      binding.destroy();
      view.destroy();
    },
  };
}
export type Editor = ReturnType<typeof createEditor>;

/** Cutting and pasting moves a comment; copying must not leave it attached in two places. */
function withoutCopiedComments(slice: Slice, doc: Node): Slice {
  const present = new Set<string>();
  const type = schema.marks.comment!;
  doc.descendants((node) => {
    for (const mark of node.marks) if (mark.type === type) present.add(mark.attrs.value);
  });
  const clean = (node: Node): Node =>
    node.isText
      ? node.mark(node.marks.filter((mark) => mark.type !== type || !present.has(mark.attrs.value)))
      : node.copy(mapFragment(node, clean));
  return new Slice(mapFragment(slice, clean), slice.openStart, slice.openEnd);
}

function mapFragment({ content }: { content: Slice["content"] }, change: (node: Node) => Node) {
  const nodes: Node[] = [];
  content.forEach((node) => {
    nodes.push(change(node));
  });
  return Fragment.from(nodes);
}
