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

interface Pattern {
  folded: string;
  /** Each owner with the name as its author wrote it. */
  owners: { id: NodeId; name: string }[];
}

const utf8 = new TextEncoder();
const byteLength = (text: string) => utf8.encode(text).length;

// A letter whose lowercase form has a different length stays as it is, so offsets still fit.
const fold = (text: string) =>
  text.replace(/\p{Changes_When_Lowercased}/gu, (char) => {
    const lower = char.toLowerCase();
    return [...lower].length === 1 && byteLength(lower) === byteLength(char) ? lower : char;
  });

const words = (text: string) => text.trim().split(/\s+/u);
const startsWithCapital = (word: string) =>
  /^\P{Alphabetic}*(?=\p{Alphabetic})\p{Uppercase}/u.test(word);

/**
 * Every word the author capitalised in `name` must be capitalised in `text`. A leading article is
 * let off, because "The Harbourmaster" is written "the Harbourmaster" in the middle of a sentence.
 */
function casingFits(name: string, text: string): boolean {
  const written = words(text);
  return words(name).every((word, i, all) => {
    const article = i === 0 && all.length > 1 && /^(?:the|a|an)$/.test(fold(word));
    return article || !startsWithCapital(word) || startsWithCapital(written[i] ?? "");
  });
}

// Two UTF-16 units are enough to hold the neighbouring character.
const wordBefore = (text: string, at: number) =>
  /[\p{Alphabetic}\p{N}_]$/u.test(text.slice(Math.max(0, at - 2), at));
const wordAfter = (text: string, at: number) =>
  /^[\p{Alphabetic}\p{N}_]/u.test(text.slice(at, at + 2));

/** Follows the same rules as the desktop app's `wordy-doc/src/mentions.rs`. */
export class Matcher {
  /** Patterns by their first UTF-16 unit, longest first. */
  private readonly patterns = new Map<string, Pattern[]>();

  constructor(entities: EntityNames[]) {
    const byName = new Map<string, Pattern>();
    for (const { id, names } of entities) {
      for (const raw of names) {
        const name = raw.trim();
        // The desktop app measures this in UTF-8, which allows single CJK characters.
        if (byteLength(name) < 2) continue;
        const folded = fold(name);
        const pattern = byName.get(folded) ?? { folded, owners: [] };
        pattern.owners.push({ id, name });
        byName.set(folded, pattern);
      }
    }
    const longestFirst = [...byName.values()].sort((a, b) => b.folded.length - a.folded.length);
    for (const pattern of longestFirst) {
      const first = pattern.folded.charAt(0);
      const sameStart = this.patterns.get(first);
      if (sameStart) sameStart.push(pattern);
      else this.patterns.set(first, [pattern]);
    }
  }

  scan(text: string, exclude?: NodeId): Mention[] {
    if (!this.patterns.size) return [];
    const folded = fold(text);
    const mentions: Mention[] = [];
    for (let from = 0; from < text.length;) {
      const found = this.matchAt(text, folded, from);
      if (!found) {
        from += 1;
        continue;
      }
      const candidates = found.candidates.filter((id) => id !== exclude);
      if (candidates.length) mentions.push({ ...found, candidates });
      from = found.to;
    }
    return mentions;
  }

  private matchAt(text: string, folded: string, from: number): Mention | undefined {
    const patterns = this.patterns.get(folded.charAt(from));
    if (!patterns || wordBefore(text, from)) return undefined;
    for (const { folded: name, owners } of patterns) {
      const to = from + name.length;
      if (!folded.startsWith(name, from) || wordAfter(text, to)) continue;
      const written = text.slice(from, to);
      const fitting = owners.filter((owner) => casingFits(owner.name, written));
      if (fitting.length)
        return { from, to, candidates: [...new Set(fitting.map(({ id }) => id))] };
    }
    return undefined;
  }
}
