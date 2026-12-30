export const REST_MS = 400;
export const GRACE_MS = 300;
const JITTER = 4;

export interface Point {
  x: number;
  y: number;
}
/** Where a name is in the text. Two hovers are over the same name when these agree. */
export interface NameAt {
  from: number;
  to: number;
}
export type Over<Name> = "card" | Name | undefined;

const same = (a: NameAt | undefined, b: NameAt | undefined) =>
  a !== undefined && b !== undefined && a.from === b.from && a.to === b.to;

/** When the card opens and closes. Follows the desktop app's `hover.rs`; times are in ms. */
export class NameHover<Name extends NameAt> {
  private pointer: Point | undefined;
  private resting: { name: Name; at: Point; since: number } | undefined;
  private shown: { name: Name; entered: boolean; left: number | undefined } | undefined;
  private declined: NameAt | undefined;

  get open(): Name | undefined {
    return this.shown?.name;
  }

  moved(at: Point, over: Over<Name>, blocked: boolean, now: number) {
    // Text scrolling or arriving beneath a still pointer also sends a move.
    if (this.pointer?.x === at.x && this.pointer.y === at.y) return;
    this.pointer = at;
    if (over === "card") {
      this.resting = undefined;
      if (this.shown) Object.assign(this.shown, { entered: true, left: undefined });
      return;
    }
    if (!same(this.declined, over)) this.declined = undefined;
    if (this.shown) {
      if (same(this.shown.name, over)) {
        Object.assign(this.shown, { entered: true, left: undefined });
        this.resting = undefined;
        return;
      }
      if (this.shown.entered) this.shown.left ??= now;
    }
    if (!over || blocked || this.declined) {
      this.resting = undefined;
      return;
    }
    const { resting } = this;
    const still =
      resting &&
      same(resting.name, over) &&
      Math.abs(resting.at.x - at.x) <= JITTER &&
      Math.abs(resting.at.y - at.y) <= JITTER;
    if (!still) this.resting = { name: over, at, since: now };
  }

  pointerLeft(now: number) {
    this.pointer = this.resting = this.declined = undefined;
    if (this.shown?.entered) this.shown.left ??= now;
  }

  textMoved() {
    this.shown = this.resting = this.declined = undefined;
  }

  /** Closes the card, and keeps it closed until the pointer has been somewhere else. */
  dismiss() {
    this.declined = this.shown?.name ?? this.resting?.name ?? this.declined;
    this.shown = this.resting = undefined;
  }

  openAt(name: Name) {
    this.resting = undefined;
    this.shown = { name, entered: false, left: undefined };
  }

  /** The card changed size, so the pointer may be outside it without having moved away. */
  cardReplaced() {
    if (this.shown) Object.assign(this.shown, { entered: false, left: undefined });
  }

  get deadline(): number | undefined {
    const due = [
      this.resting && this.resting.since + REST_MS,
      this.shown?.left !== undefined ? this.shown.left + GRACE_MS : undefined,
    ].filter((at) => at !== undefined);
    return due.length ? Math.min(...due) : undefined;
  }

  tick(now: number) {
    if (this.shown?.left !== undefined && now >= this.shown.left + GRACE_MS) this.shown = undefined;
    if (this.resting && now >= this.resting.since + REST_MS) {
      this.shown = { name: this.resting.name, entered: true, left: undefined };
      this.resting = undefined;
    }
  }
}
