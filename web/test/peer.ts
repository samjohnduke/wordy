import { type LoroDoc, UndoManager } from "loro-crdt";
import type { Node } from "prosemirror-model";
import { EditorState, type Plugin, type Transaction } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { newDoc } from "../src/doc/project";
import { BodyBinding } from "../src/editor/binding";
import { docFromDelta } from "../src/editor/schema";

/** An editor without a browser: the state and dispatch loop that `EditorView` would provide. */
export class Peer {
  readonly doc: LoroDoc;
  readonly body;
  readonly history: UndoManager;
  readonly binding: BodyBinding;
  state: EditorState;
  composing = false;

  constructor(snapshot?: Uint8Array, plugins: Plugin[] = []) {
    this.doc = newDoc();
    if (snapshot) this.doc.import(snapshot);
    this.body = this.doc.getMap("node").ensureMergeableText("body");
    this.history = new UndoManager(this.doc, { mergeInterval: 0 });
    this.binding = new BodyBinding(this.doc, this.body, this.history);
    this.state = EditorState.create({ doc: this.binding.read(), plugins });
    this.binding.attach(this as unknown as EditorView);
  }

  dispatch = (tr: Transaction) => {
    const before = this.state;
    const { state, transactions } = before.applyTransaction(tr);
    this.state = state;
    this.binding.push(transactions, before);
  };

  get stored(): Node {
    return docFromDelta(this.body.toDelta());
  }

  snapshot() {
    return this.doc.export({ mode: "snapshot" });
  }

  pullFrom(other: Peer) {
    this.doc.import(other.doc.export({ mode: "update", from: this.doc.version() }));
  }
}
