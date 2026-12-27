import type { NodeId } from "./schema";

export interface EntityNames {
  id: NodeId;
  names: string[];
}
export interface Mention {
  from: number;
  to: number;
  /** More than one when entities share a name. */
  candidates: NodeId[];
}

const utf8 = new TextEncoder();
const escape = (text: string) => text.replace(/[\\^$.*+?()[\]{}|/-]/g, "\\$&");

export class Matcher {
  private readonly owners = new Map<string, NodeId[]>();
  private readonly pattern: RegExp | undefined;

  constructor(entities: EntityNames[]) {
    for (const { id, names } of entities) {
      for (const raw of names) {
        const name = raw.trim();
        // The desktop app measures this in UTF-8, which allows single CJK characters.
        if (utf8.encode(name).length < 2) continue;
        const key = name.toLowerCase();
        const owners = this.owners.get(key);
        if (!owners) this.owners.set(key, [id]);
        else if (!owners.includes(id)) owners.push(id);
      }
    }
    if (!this.owners.size) return;
    const names = [...this.owners.keys()].sort((a, b) => b.length - a.length).map(escape);
    const word = "[\\p{Alphabetic}\\p{N}_]";
    this.pattern = new RegExp(`(?<!${word})(?:${names.join("|")})(?!${word})`, "giu");
  }

  scan(text: string, exclude?: NodeId): Mention[] {
    if (!this.pattern) return [];
    const mentions: Mention[] = [];
    for (const match of text.matchAll(this.pattern)) {
      const candidates = (this.owners.get(match[0].toLowerCase()) ?? []).filter(
        (id) => id !== exclude,
      );
      if (candidates.length)
        mentions.push({ from: match.index, to: match.index + match[0].length, candidates });
    }
    return mentions;
  }
}
