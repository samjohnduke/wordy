/** One change to the book other than its text. `undo` and `redo` are false if it can't be done now. */
export interface Step {
  undo: () => boolean;
  redo: () => boolean;
  undone: string;
  redone: string;
}
interface Entry {
  step: Step;
  /** Edits to text between this step and the one before it, in the direction of travel. */
  edits: number;
}

/** What was moved, named, added or thrown away here, and where it falls among edits to text. */
export class Arranging {
  private past: Entry[] = [];
  private future: Entry[] = [];
  private editsSince = 0;
  private editsAhead = 0;

  add(step: Step) {
    this.past.push({ step, edits: this.editsSince });
    this.editsSince = 0;
    this.forgetFuture();
  }
  edited() {
    this.editsSince++;
    this.forgetFuture();
  }
  private forgetFuture() {
    this.future = [];
    this.editsAhead = 0;
  }

  undo(): string | undefined {
    const entry = this.past.pop();
    if (!entry) return undefined;
    this.editsSince += entry.edits;
    if (!entry.step.undo()) return "That can’t be undone, because it has changed since.";
    this.future.push({ step: entry.step, edits: this.editsAhead });
    this.editsAhead = 0;
    return entry.step.undone;
  }
  redo(): string | undefined {
    const entry = this.future.pop();
    if (!entry) return undefined;
    this.editsAhead += entry.edits;
    if (!entry.step.redo()) return "That can’t be redone, because it has changed since.";
    this.past.push({ step: entry.step, edits: this.editsSince });
    this.editsSince = 0;
    return entry.step.redone;
  }

  /** Whichever came last goes first: an edit, which `text` undoes, or a step. */
  undoInText(text: () => boolean, step: () => void): boolean {
    if (!this.editsSince && this.past.length) {
      step();
      return true;
    }
    if (!text()) return false;
    this.editsSince = Math.max(0, this.editsSince - 1);
    this.editsAhead++;
    return true;
  }
  redoInText(text: () => boolean, step: () => void): boolean {
    if (!this.editsAhead && this.future.length) {
      step();
      return true;
    }
    if (!text()) return false;
    this.editsAhead = Math.max(0, this.editsAhead - 1);
    this.editsSince++;
    return true;
  }
}
