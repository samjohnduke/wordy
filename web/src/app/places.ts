import type { NodeId } from "../doc/schema";
import { readStored, store } from "./prefs";

export interface Place {
  from: number;
  to: number;
}
type Kept = Place & { scroll: number };

const MOST = 200;

/** Where the caret and scroll were in each text, for coming back to it. Newest last. */
export class Places {
  private kept: [NodeId, Kept][];

  constructor(private readonly key: string) {
    this.kept = this.stored([]);
  }

  /** Read again each time, because another tab may have the same project open. */
  private stored(fallback: [NodeId, Kept][]) {
    const kept = readStored<unknown>(this.key, fallback);
    return Array.isArray(kept) ? (kept as [NodeId, Kept][]) : fallback;
  }

  get(id: NodeId): Kept | undefined {
    return this.kept.find(([one]) => one === id)?.[1];
  }

  set(id: NodeId, place: Kept) {
    const others = this.stored(this.kept).filter(([one]) => one !== id);
    this.kept = [...others, [id, place] as [NodeId, Kept]].slice(-MOST);
    store(this.key, this.kept);
  }
}
