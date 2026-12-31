/** How well a title matches what was typed; higher is better. Follows the desktop's `match_rank`. */
export function matchRank(title: string, query: string): 0 | 1 | 2 | 3 {
  const want = query.toLowerCase();
  const terms = want.split(/\s+/).filter(Boolean);
  if (!terms.length) return 1;
  const lower = title.toLowerCase();
  if (terms.every((term) => lower.includes(term))) return lower.startsWith(terms[0]!) ? 3 : 2;
  // The letters in order are enough: “chp1” finds “Chapter 1”.
  let at = 0;
  for (const letter of terms.join("")) {
    at = lower.indexOf(letter, at) + 1;
    if (!at) return 0;
  }
  return 1;
}

/** Other names never match by letters alone, which would find too much. */
export function bestRank(title: string, others: string[], query: string): number {
  const ranks = others.map((name) => matchRank(name, query)).filter((rank) => rank > 1);
  return Math.max(matchRank(title, query), ...ranks);
}
