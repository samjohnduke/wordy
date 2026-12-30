const segmenter = new Intl.Segmenter("en", { granularity: "word" });
const WORD = /[\p{Alphabetic}\p{N}]/u;

export function countWords(text: string): number {
  let count = 0;
  for (const { segment } of segmenter.segment(text)) if (WORD.test(segment)) count++;
  return count;
}

export function wordAt(text: string, offset: number): { from: number; to: number } | undefined {
  for (const start of [offset, offset - 1]) {
    const found = segmenter.segment(text).containing(start);
    if (found && WORD.test(found.segment))
      return { from: found.index, to: found.index + found.segment.length };
  }
  return undefined;
}

export interface DiffSpan {
  text: string;
  kind?: "ins" | "del";
}

interface Token {
  raw: string;
  key: string;
}

/** A word carries the punctuation and spacing after it; newlines stand alone. */
function tokenize(text: string): Token[] {
  const tokens: Token[] = [];
  let current = "";
  const flush = () => {
    if (current) tokens.push({ raw: current, key: current.trimEnd() });
    current = "";
  };
  for (const { segment } of segmenter.segment(text)) {
    if (segment.includes("\n")) {
      flush();
      for (const part of segment.split(/(\n)/)) {
        if (part === "\n") tokens.push({ raw: "\n", key: "\n" });
        else if (part) tokens.push({ raw: part, key: part.trimEnd() });
      }
    } else {
      if (WORD.test(segment)) flush();
      current += segment;
    }
  }
  flush();
  return tokens;
}

// The search keeps a trace that grows with the square of the edit distance.
const MAX_EDITS = 3000;

type Edit = [kind: "same" | "ins" | "del", token: Token];

function diffTokens(a: Token[], b: Token[]): Edit[] {
  let head = 0;
  while (head < a.length && head < b.length && a[head]!.key === b[head]!.key) head++;
  let tail = 0;
  while (
    tail < a.length - head &&
    tail < b.length - head &&
    a[a.length - 1 - tail]!.key === b[b.length - 1 - tail]!.key
  )
    tail++;
  return [
    ...b.slice(0, head).map((token): Edit => ["same", token]),
    ...myers(a.slice(head, a.length - tail), b.slice(head, b.length - tail)),
    ...b.slice(b.length - tail).map((token): Edit => ["same", token]),
  ];
}

function myers(a: Token[], b: Token[]): Edit[] {
  const replaceAll = (): Edit[] => [
    ...a.map((token): Edit => ["del", token]),
    ...b.map((token): Edit => ["ins", token]),
  ];
  if (!a.length || !b.length) return replaceAll();

  const limit = Math.min(a.length + b.length, MAX_EDITS);
  const reach = new Int32Array(2 * limit + 3);
  const at = (k: number) => k + limit + 1;
  const trace: Int32Array[] = [];
  for (let d = 0; d <= limit; d++) {
    trace.push(reach.slice(at(-d - 1), at(d + 1) + 1));
    for (let k = -d; k <= d; k += 2) {
      const down = k === -d || (k !== d && reach[at(k - 1)]! < reach[at(k + 1)]!);
      let x = down ? reach[at(k + 1)]! : reach[at(k - 1)]! + 1;
      while (x < a.length && x - k < b.length && a[x]!.key === b[x - k]!.key) x++;
      reach[at(k)] = x;
      if (x >= a.length && x - k >= b.length) return backtrack(a, b, trace);
    }
  }
  return replaceAll();
}

function backtrack(a: Token[], b: Token[], trace: Int32Array[]): Edit[] {
  const edits: Edit[] = [];
  let x = a.length;
  let y = b.length;
  for (let d = trace.length - 1; d >= 0; d--) {
    const before = (k: number) => trace[d]![k + d + 1]!;
    const k = x - y;
    const down = k === -d || (k !== d && before(k - 1) < before(k + 1));
    const prevK = down ? k + 1 : k - 1;
    const prevX = d === 0 ? 0 : before(prevK);
    const prevY = d === 0 ? 0 : prevX - prevK;
    while (x > prevX && y > prevY) {
      x--;
      edits.push(["same", b[--y]!]);
    }
    if (d === 0) break;
    if (down) edits.push(["ins", b[--y]!]);
    else edits.push(["del", a[--x]!]);
  }
  return edits.reverse();
}

/** Merges both texts into one: unchanged text once, deletions ahead of what replaced them. */
export function wordDiff(before: string, after: string): DiffSpan[] {
  const spans: DiffSpan[] = [];
  const push = (text: string, kind?: DiffSpan["kind"]) => {
    if (!text) return;
    const last = spans.at(-1);
    if (last && last.kind === kind) last.text += text;
    else spans.push({ text, kind });
  };
  let del = "";
  let ins = "";
  const trim = (text: string) => text.replace(/[^\S\n]+$/, "");
  const flush = () => {
    const source = ins || del;
    push(trim(del), "del");
    push(trim(ins), "ins");
    push(source.slice(trim(source).length));
    del = ins = "";
  };
  for (const [kind, token] of diffTokens(tokenize(before), tokenize(after))) {
    if (kind === "del") del += token.raw;
    else if (kind === "ins") ins += token.raw;
    else {
      flush();
      push(token.raw);
    }
  }
  flush();
  return spans;
}

export function snippet(text: string, from: number, to: number): string {
  const lineStart = text.lastIndexOf("\n", from - 1) + 1;
  const newline = text.indexOf("\n", to);
  const lineEnd = newline < 0 ? text.length : newline;
  const start = Math.max(lineStart, from - 40);
  const end = Math.min(lineEnd, to + 60);
  return `${start > lineStart ? "…" : ""}${text.slice(start, end)}${end < lineEnd ? "…" : ""}`;
}
