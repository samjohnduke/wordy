const BRACKETED = /^\s*(?:\?{1,2}\s*$|TODO|TK|FIX|CHECK|NOTE|TBD)/i;
const MARKER =
  /\[([^\]\n]{0,81})\]|(?<![\p{Alphabetic}\p{N}_])(?:TKTK|TK|XXX|TBD|TODO)(?![\p{Alphabetic}\p{N}_])/gu;

export interface Marker {
  offset: number;
  marker: string;
  snippet: string;
}

export function scanPlaceholders(text: string): Marker[] {
  const found: Marker[] = [];
  MARKER.lastIndex = 0;
  for (let match = MARKER.exec(text); match; match = MARKER.exec(text)) {
    if (match[1] !== undefined && !BRACKETED.test(match[1])) {
      MARKER.lastIndex = match.index + 1;
      continue;
    }
    found.push({
      offset: match.index,
      marker: match[0],
      snippet: snippet(text, match.index, match.index + match[0].length),
    });
  }
  return found;
}

export function snippet(text: string, from: number, to: number): string {
  const lineStart = text.lastIndexOf("\n", from - 1) + 1;
  const newline = text.indexOf("\n", to);
  const lineEnd = newline < 0 ? text.length : newline;
  const start = Math.max(lineStart, from - 40);
  const end = Math.min(lineEnd, to + 60);
  return `${start > lineStart ? "…" : ""}${text.slice(start, end)}${end < lineEnd ? "…" : ""}`;
}
