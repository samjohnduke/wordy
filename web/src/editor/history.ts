import { type LoroDoc, type LoroText, UndoManager } from "loro-crdt";
import { bodyOrigin } from "../doc/project";

/** One undo history per body, so undoing in one scene never reaches into another. */
export class Histories {
  private readonly byOrigin = new Map<string, UndoManager>();
  private readonly origins = new Set<string>();

  constructor(private readonly doc: LoroDoc) {}

  for(body: LoroText): UndoManager {
    const origin = bodyOrigin(body);
    this.announce(body);
    let history = this.byOrigin.get(origin);
    if (!history) {
      history = new UndoManager(this.doc, {
        mergeInterval: 700,
        excludeOriginPrefixes: [
          "meta",
          "undo",
          "redo",
          ...[...this.origins].filter((other) => other !== origin),
        ],
      });
      this.byOrigin.set(origin, history);
    }
    return history;
  }

  /** Must run before a body is written to, whether or not it is open in an editor. */
  announce(body: LoroText) {
    const origin = bodyOrigin(body);
    if (this.origins.has(origin)) return;
    this.origins.add(origin);
    for (const history of this.byOrigin.values()) history.addExcludeOriginPrefix(origin);
  }

  close(body: LoroText) {
    const origin = bodyOrigin(body);
    this.byOrigin.get(origin)?.free();
    this.byOrigin.delete(origin);
  }
}
