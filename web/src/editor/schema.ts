import { type Mark, type MarkSpec, type Node, Schema } from "prosemirror-model";
import type { BodyDelta } from "../doc/project";
import { type Block, BLOCKS, HIGHLIGHTS, parseBlock } from "../doc/schema";

const BLOCK_TAGS: Record<Block, string> = {
  p: "p",
  h1: "h1",
  h2: "h2",
  h3: "h3",
  quote: "blockquote",
  break: "hr",
};

const flag = (tag: string, ...parse: { tag?: string; style?: string }[]): MarkSpec => ({
  parseDOM: [{ tag }, ...parse] as MarkSpec["parseDOM"],
  toDOM: () => [tag, 0],
});

/** Every paragraph is one node type, as in the stored text, where the block is a mark on its newline. */
export const schema = new Schema({
  nodes: {
    doc: { content: "para+" },
    para: {
      content: "text*",
      marks: "_",
      attrs: { block: { default: "p" satisfies Block } },
      parseDOM: [
        { tag: "div[data-break]", attrs: { block: "break" } },
        { tag: "h4, h5, h6", attrs: { block: "h3" } },
        { tag: "li, div, pre" },
        ...BLOCKS.map((block) => ({ tag: BLOCK_TAGS[block], attrs: { block } })),
      ],
      toDOM: ({ attrs }) =>
        attrs.block === "break"
          ? ["div", { class: "break", "data-break": "" }, 0]
          : [BLOCK_TAGS[attrs.block as Block], 0],
    },
    text: {},
  },
  marks: {
    bold: flag(
      "strong",
      { tag: "b:not([style*='font-weight:normal'])" },
      { style: "font-weight=bold" },
      { style: "font-weight=700" },
    ),
    italic: flag("em", { tag: "i" }, { style: "font-style=italic" }),
    underline: flag("u", { style: "text-decoration=underline" }),
    strike: flag("s", { tag: "del" }, { tag: "strike" }, { style: "text-decoration=line-through" }),
    smallcaps: {
      parseDOM: [{ tag: "span.smallcaps" }, { style: "font-variant=small-caps" }],
      toDOM: () => ["span", { class: "smallcaps" }, 0],
    },
    highlight: {
      attrs: { value: {} },
      parseDOM: [
        {
          tag: "mark",
          getAttrs: (el) => ({ value: el.dataset.color ?? HIGHLIGHTS[0] }),
        },
      ],
      toDOM: (mark) => ["mark", { "data-color": mark.attrs.value }, 0],
    },
    link: reference("link"),
    comment: reference("comment"),
  },
});

function reference(name: string): MarkSpec {
  return {
    attrs: { value: {} },
    inclusive: false,
    parseDOM: [{ tag: `span[data-${name}]`, getAttrs: (el) => ({ value: el.dataset[name] }) }],
    toDOM: (mark) => ["span", { class: name, [`data-${name}`]: mark.attrs.value }, 0],
  };
}

export const MARK_NAMES = Object.keys(schema.marks);

export type MarkValue = string | true;
export const markValue = (mark: Mark): MarkValue => mark.attrs.value ?? true;

function readMarks(attributes: Record<string, unknown> | undefined): Mark[] {
  if (!attributes) return [];
  return MARK_NAMES.flatMap((name) => {
    const value = attributes[name];
    if (value === undefined || value === null || value === false) return [];
    const type = schema.marks[name]!;
    return [type.create(type.spec.attrs ? { value: String(value) } : null)];
  });
}

export const paragraph = (block: Block = "p", content?: Node | Node[]) =>
  schema.nodes.para!.create({ block }, content);

export function docFromDelta(delta: BodyDelta): Node {
  const paragraphs: Node[] = [];
  let content: Node[] = [];
  for (const { insert, attributes } of delta) {
    if (typeof insert !== "string") continue;
    const marks = readMarks(attributes);
    insert.split("\n").forEach((text, index) => {
      if (index) {
        paragraphs.push(paragraph(parseBlock(attributes?.block), content));
        content = [];
      }
      if (text) content.push(schema.text(text, marks));
    });
  }
  if (content.length || !paragraphs.length) paragraphs.push(paragraph("p", content));
  return schema.node("doc", null, paragraphs);
}

// Flat offsets are UTF-16 positions in the stored text: each paragraph, then one newline.

export function flatText(doc: Node, from = 0, to = doc.childCount): string {
  let text = "";
  for (let index = from; index < to; index++) text += `${doc.child(index).textContent}\n`;
  return text;
}

export function toFlat(doc: Node, pos: number): number {
  const at = doc.resolve(Math.max(0, Math.min(pos, doc.content.size)));
  const index = at.index(0);
  return at.depth ? pos - 1 - index : pos - index;
}

export function fromFlat(doc: Node, offset: number): number {
  let left = Math.max(offset, 0);
  let pos = 1;
  for (let index = 0; index < doc.childCount; index++) {
    const { size } = doc.child(index).content;
    if (left <= size) return pos + left;
    if (index === doc.childCount - 1) return pos + size;
    left -= size + 1;
    pos += size + 2;
  }
  return pos;
}
