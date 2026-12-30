/** Follows the same rules as the desktop app's `wordy-editor/src/typography.rs`. */
export function smartReplacement(before: string, typed: string) {
  const opens = (unclosed: (text: string) => boolean) =>
    // Speech can break off at a dash or start after one.
    /[—–]$/.test(before) ? !unclosed(before) : /(?:^|[\s([{‘“/])$/.test(before);
  if (typed === '"') return { remove: 0, insert: opens(unclosedDouble) ? "“" : "”" };
  if (typed === "'") return { remove: 0, insert: opens(unclosedSingle) ? "‘" : "’" };
  if (typed === "-" && before.endsWith("-")) return { remove: 1, insert: "—" };
  if (typed === "." && before.endsWith("..")) return { remove: 2, insert: "…" };
  return undefined;
}

function unclosedDouble(text: string): boolean {
  let open = false;
  for (const char of text) {
    if (char === "“") open = true;
    else if (char === "”") open = false;
    else if (char === '"') open = !open;
  }
  return open;
}

function unclosedSingle(text: string): boolean {
  let open = false;
  for (const { 0: quote, index } of text.matchAll(/[‘’]/g)) {
    if (quote === "‘") open = true;
    else {
      const apostrophe =
        /^[\p{Alphabetic}\p{N}]/u.test(text.slice(index + 1)) ||
        /(?:^|\s)$/.test(text.slice(0, index));
      open &&= apostrophe;
    }
  }
  return open;
}

/**
 * When `typed` completes a word that is always written with a leading apostrophe ('tis, '90s) and
 * it was given an opening quote, how far back from the caret that quote is.
 */
export function wrongOpeningQuote(before: string, typed: string): number | undefined {
  // A second quote straight after the word means the word was being quoted.
  if (/^[\p{Alphabetic}\p{N}'’]/u.test(typed)) return undefined;
  const word = /‘([^‘]*)$/.exec(before)?.[1];
  const elided = word && (/^\d\ds$/.test(word) || /^(?:tis|twas|em|cause)$/i.test(word));
  return elided ? word.length + 1 : undefined;
}

/** `text` as it would read if typed after `before`. */
export function smarten(before: string, text: string): string {
  let all = before;
  for (const char of text) {
    const quote = all.length - (wrongOpeningQuote(all, char) ?? Infinity);
    const smart = smartReplacement(all, char);
    if (quote >= before.length) all = `${all.slice(0, quote)}’${all.slice(quote + 1)}`;
    const kept = all.length - (smart?.remove ?? 0);
    all = smart && kept >= before.length ? all.slice(0, kept) + smart.insert : all + char;
  }
  return all.slice(before.length);
}
