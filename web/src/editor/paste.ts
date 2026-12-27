import { DOMParser as ModelParser } from "prosemirror-model";
import { schema } from "./schema";

/** Makes a web page's structure fit a text that is one flat list of paragraphs. */
export function cleanHtml(html: string): string {
  const page = new DOMParser().parseFromString(html, "text/html");
  // Innermost first, so a quote inside a quote is unwrapped before its parent.
  for (const quote of Array.from(page.querySelectorAll("blockquote")).reverse()) {
    const blocks = Array.from(quote.querySelectorAll("p, div, blockquote"));
    if (!blocks.length) continue;
    for (const block of blocks.reverse()) {
      if (block.querySelector("blockquote")) {
        unwrap(block);
        continue;
      }
      const line = page.createElement("blockquote");
      while (block.firstChild) line.appendChild(block.firstChild);
      block.replaceWith(line);
    }
    unwrap(quote);
  }
  for (const br of page.querySelectorAll("br")) {
    const block = br.closest("p, div, li, h1, h2, h3, h4, h5, h6, blockquote, td, pre");
    if (!block) {
      br.replaceWith(page.createElement("p"));
      continue;
    }
    const rest = page.createRange();
    rest.setStartAfter(br);
    rest.setEndAfter(block.lastChild!);
    const tail = rest.extractContents();
    br.remove();
    if (!tail.textContent) continue;
    const next = block.cloneNode() as Element;
    next.appendChild(tail);
    block.parentNode!.insertBefore(next, block.nextSibling);
  }
  return page.body.innerHTML;
}

function unwrap(element: Element) {
  while (element.firstChild) element.parentNode!.insertBefore(element.firstChild, element);
  element.remove();
}

export const parseHtml = (html: string) =>
  ModelParser.fromSchema(schema).parse(
    new DOMParser().parseFromString(cleanHtml(html), "text/html").body,
  );
