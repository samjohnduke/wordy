// @vitest-environment jsdom
import { expect, test } from "vitest";
import { parseHtml } from "../src/editor/paste";

const pasted = (html: string) => {
  const lines: string[] = [];
  parseHtml(html).forEach((node) => {
    lines.push(`${node.attrs.block}:${node.textContent}`);
  });
  return lines;
};
const marks = (html: string) => {
  const found: string[] = [];
  parseHtml(html).descendants((node) => {
    for (const mark of node.marks) found.push(`${mark.type.name}:${node.text}`);
  });
  return found;
};

test("blocks from a web page", () => {
  expect(
    pasted("<h1>One</h1><p>Rain.</p><blockquote><p>Said</p></blockquote><hr><p>x</p>"),
  ).toEqual(["h1:One", "p:Rain.", "quote:Said", "break:", "p:x"]);
});

test("line breaks become paragraphs, keeping their formatting", () => {
  expect(pasted("<p>one<br><em>two</em><br>three</p>")).toEqual(["p:one", "p:two", "p:three"]);
  expect(marks("<p>one<br><em>two</em></p>")).toEqual(["italic:two"]);
});

test("Google Docs wraps everything in a bold tag that isn't bold", () => {
  const html =
    '<b style="font-weight:normal" id="docs-internal-guid-1"><p><span style="font-weight:700">Loud</span> <span style="font-style:italic">soft</span></p></b>';
  expect(marks(html)).toEqual(["bold:Loud", "italic:soft"]);
});

test("links, images and scripts leave only their text", () => {
  expect(
    pasted('<p>a <a href="https://example.test">b</a><img src="x"></p><script>no()</script>'),
  ).toEqual(["p:a b"]);
});

test("each paragraph of a quote, nested or not, is a quote", () => {
  expect(
    pasted("<blockquote><p>a</p><blockquote><p>b</p></blockquote><div><p>c</p></div></blockquote>"),
  ).toEqual(["quote:a", "quote:b", "quote:c"]);
  expect(pasted("<blockquote>plain</blockquote>")).toEqual(["quote:plain"]);
});
