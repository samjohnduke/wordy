import type { Node } from "prosemirror-model";
import { TextSelection, type Transaction } from "prosemirror-state";
import { expect, test, vi } from "vitest";
import { fromFlat, paragraph, schema, toFlat } from "../src/editor/schema";
import { Peer } from "./peer";

function random(seed: number) {
  let state = seed;
  return (below: number) => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) % below;
  };
}
type Pick = ReturnType<typeof random>;

const WORDS = ["a", "aa", "Mara ", "🎉", "🎊", "é", "👩‍🚀", " ", "naïve", "漢字"];
const BLOCKS = ["p", "h1", "quote", "break"] as const;
const { bold, italic, highlight, link, comment } = schema.marks;

const boundary = (doc: Node, pick: Pick) => whole(doc, pick(doc.content.size + 1));

/** The nearest text position that doesn't cut a character in half. */
function whole(doc: Node, pos: number) {
  const at = TextSelection.near(doc.resolve(pos)).from;
  const { parent, parentOffset } = doc.resolve(at);
  const splits = (parent.textContent.charCodeAt(parentOffset) & 0xfc00) === 0xdc00;
  return splits ? at - 1 : at;
}

function edit(tr: Transaction, pick: Pick): Transaction {
  const steps = 1 + pick(3);
  for (let step = 0; step < steps; step++) {
    const [x, y] = [boundary(tr.doc, pick), boundary(tr.doc, pick)];
    const [from, to] = [Math.min(x, y), Math.max(x, y)];
    switch (pick(9)) {
      case 0:
      case 1:
      case 2:
        tr.insertText(WORDS[pick(WORDS.length)]!, from);
        break;
      case 3:
        tr.split(from);
        break;
      case 4:
        tr.delete(from, Math.min(to, whole(tr.doc, Math.min(from + 12, tr.doc.content.size))));
        break;
      case 5:
        if (from < to) tr.addMark(from, to, [bold, italic][pick(2)]!.create());
        break;
      case 6: {
        const type = [highlight, link, comment][pick(3)]!;
        if (from < to) tr.addMark(from, to, type.create({ value: `v${pick(3)}` }));
        break;
      }
      case 7:
        if (from < to) tr.removeMark(from, to, [bold, highlight, link][pick(3)]!);
        break;
      case 8:
        tr.setNodeAttribute(tr.doc.resolve(from).before(1), "block", BLOCKS[pick(4)]!);
    }
  }
  return tr;
}

const same = (a: Node, b: Node) => expect(a.toJSON()).toEqual(b.toJSON());

test("the stored text always equals the editor", () => {
  const complaints = vi.spyOn(console, "error");
  for (let seed = 0; seed < 150; seed++) {
    const pick = random(seed);
    const peer = new Peer();
    for (let round = 0; round < 40; round++) {
      peer.dispatch(edit(peer.state.tr, pick));
      same(peer.stored, peer.state.doc);
      expect(peer.body.toString()).toMatch(/^$|\n$/);
    }
  }
  expect(complaints).not.toHaveBeenCalled();
});

test("two editors converge after concurrent edits", () => {
  for (let seed = 0; seed < 150; seed++) {
    const pick = random(1000 + seed);
    const left = new Peer();
    left.dispatch(left.state.tr.insertText("Mara walked to the harbour. 🎉").split(12));
    const right = new Peer(left.snapshot());
    for (let round = 0; round < 12; round++) {
      for (const peer of [left, right])
        for (let turn = pick(4); turn > 0; turn--) peer.dispatch(edit(peer.state.tr, pick));
      left.pullFrom(right);
      right.pullFrom(left);
      same(left.state.doc, right.state.doc);
      same(left.stored, left.state.doc);
      same(right.stored, right.state.doc);
    }
  }
});

test("undo returns to the start and redo comes back, step by step", () => {
  for (let seed = 0; seed < 60; seed++) {
    const pick = random(2000 + seed);
    const peer = new Peer();
    peer.dispatch(peer.state.tr.insertText("One two three"));
    const start = peer.state.doc;
    const first = new Peer(peer.snapshot());
    for (let round = 0; round < 10; round++) first.dispatch(edit(first.state.tr, pick));
    const end = first.state.doc;
    while (first.binding.undo()) same(first.stored, first.state.doc);
    same(first.state.doc, start);
    while (first.binding.redo()) same(first.stored, first.state.doc);
    same(first.state.doc, end);
  }
});

test("undo leaves a collaborator's text alone", () => {
  const left = new Peer();
  left.dispatch(left.state.tr.insertText("base"));
  const right = new Peer(left.snapshot());
  right.dispatch(right.state.tr.insertText("mine ", 1));
  right.pullFrom(left);
  left.pullFrom(right);
  left.dispatch(left.state.tr.insertText("theirs ", 1));
  right.pullFrom(left);
  right.binding.undo();
  expect(right.state.doc.textContent).toBe("theirs base");
});

test("the caret stays with its text when a collaborator edits", () => {
  const left = new Peer();
  left.dispatch(left.state.tr.insertText("Hello world"));
  left.dispatch(left.state.tr.split(7));
  const right = new Peer(left.snapshot());
  const caret = fromFlat(right.state.doc, 9);
  right.dispatch(right.state.tr.setSelection(TextSelection.create(right.state.doc, caret)));
  left.dispatch(left.state.tr.insertText("Oh. ", 1).split(4));
  right.pullFrom(left);
  const { $head } = right.state.selection;
  expect($head.parent.textContent.slice(0, $head.parentOffset)).toBe("wo");
});

test("undo puts the selection back where the edit happened", () => {
  const peer = new Peer();
  peer.dispatch(peer.state.tr.insertText("Hello world"));
  peer.dispatch(peer.state.tr.setSelection(TextSelection.create(peer.state.doc, 1, 6)));
  peer.dispatch(peer.state.tr.deleteSelection());
  peer.dispatch(peer.state.tr.setSelection(TextSelection.atEnd(peer.state.doc)));
  peer.binding.undo();
  expect(peer.state.doc.textContent).toBe("Hello world");
  expect([peer.state.selection.from, peer.state.selection.to]).toEqual([1, 6]);
});

test("a letter typed among repeats is stored where it was typed", () => {
  const left = new Peer();
  left.dispatch(left.state.tr.insertText("aaaa"));
  const right = new Peer(left.snapshot());
  left.dispatch(left.state.tr.insertText("a", 1));
  right.dispatch(right.state.tr.insertText("X", 1).insertText("Y", 6));
  left.pullFrom(right);
  right.pullFrom(left);
  expect(left.state.doc.textContent.at(-1)).toBe("Y");
  expect(left.state.doc.textContent.slice(1, -1)).toMatch(/^(X|a)a+$/);
});

test("text stored without a final newline gains one on the first edit", () => {
  const peer = new Peer();
  peer.body.insert(0, "loose");
  peer.doc.commit();
  expect(peer.state.doc.textContent).toBe("loose");
  peer.dispatch(peer.state.tr.insertText("!", 6));
  expect(peer.body.toString()).toBe("loose!\n");
});

test("marks this version doesn't know survive editing", () => {
  const peer = new Peer();
  peer.dispatch(peer.state.tr.insertText("future text"));
  peer.body.mark({ start: 0, end: 6 }, "sparkle", true);
  peer.doc.commit();
  peer.dispatch(peer.state.tr.insertText("!", 4).addMark(1, 4, bold!.create()));
  expect(peer.body.toDelta().filter((run) => run.attributes?.sparkle).length).toBeGreaterThan(0);
});

test("paragraphs round-trip through the flat offsets", () => {
  const doc = schema.node("doc", null, [
    paragraph(),
    paragraph("h1", schema.text("ab")),
    paragraph(),
  ]);
  for (let offset = 0; offset < 5; offset++)
    expect(toFlat(doc, fromFlat(doc, offset))).toBe(offset);
});
