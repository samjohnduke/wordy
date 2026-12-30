import { TextSelection } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { describe, expect, test } from "vitest";
import {
  queryPattern,
  replaceAllMatches,
  replaceMatch,
  searchPlugin,
  searchState,
  setQuery,
  stepMatch,
} from "../src/editor/annotations";
import { schema } from "../src/editor/schema";
import { Peer } from "./peer";

// The cases are the desktop app's, in `wordy-editor/src/search.rs` and `marks.rs`.

const find = (text: string, query: string, wholeWords = false) =>
  [...text.matchAll(queryPattern({ text: query, matchCase: false, wholeWords })!)].map(
    ({ index, 0: found }) => [index, index + found.length],
  );
type Case = [text: string, query: string, found: number[][]];

test.each<Case>([
  [
    "Don’t. DON'T. don‘t",
    "don't",
    [
      [0, 5],
      [7, 12],
      [14, 19],
    ],
  ],
  ["“Yes,” she said", '"yes,"', [[0, 6]]],
  ['"Yes"', "“yes”", [[0, 5]]],
  [
    "Will was willing",
    "will",
    [
      [0, 4],
      [9, 13],
    ],
  ],
  [
    "İİ Anna met Anna",
    "anna",
    [
      [3, 7],
      [12, 16],
    ],
  ],
  ["in İstanbul", "İstanbul", [[3, 11]]],
  ["İ", "i", []],
  ["half-light (a+b)", "f-l", [[3, 6]]],
  ["half-light (a+b)", "(a+b)", [[11, 16]]],
])("%s / %s", (text, query, found) => expect(find(text, query)).toEqual(found));

test.each<Case>([
  [
    "Ann and Anna, ANN.",
    "ann",
    [
      [0, 3],
      [14, 17],
    ],
  ],
  ["Jo-Ann_e", "ann", [[3, 6]]],
  ["Élan", "lan", []],
  ["Zoe\u0308 and Zoe", "zoe", [[9, 12]]],
  ["Zoe\u0308s, Zoe\u0308", "zoe\u0308", [[7, 11]]],
  ["the old man, old maniac", "old man", [[4, 11]]],
  ["Will’s hat, Will'd say", "will", [[0, 4]]],
  ["I can’t", "can", []],
  ["I can’t", "t", []],
  ["O’Shea", "O", []],
  ["‘Will’ said", "will", [[1, 5]]],
  ["I can’t", "can't", [[2, 7]]],
  ["wait...what", "...", [[4, 7]]],
  ["one  two", "  ", [[3, 5]]],
  [
    "“Yes”",
    "“",
    [
      [0, 1],
      [4, 5],
    ],
  ],
  ["can't", "'", [[3, 4]]],
])("whole words: %s / %s", (text, query, found) => expect(find(text, query, true)).toEqual(found));

type Marked = [from: number, to: number, mark: string, value?: string];

function open(text: string, ...marks: Marked[]) {
  const peer = new Peer(undefined, [searchPlugin()]);
  const view = Object.assign(peer, {
    dom: { querySelector: () => null },
  }) as unknown as EditorView;
  const { tr } = peer.state;
  tr.insertText(text, 1);
  for (const [from, to, name, value] of marks)
    tr.addMark(from + 1, to + 1, schema.marks[name]!.create(value ? { value } : null));
  peer.dispatch(tr.setSelection(TextSelection.create(tr.doc, 1)));
  const show = (doc = peer.state.doc) => {
    const runs: string[][] = [];
    doc.descendants((node) => {
      if (node.isText)
        runs.push([node.text!, ...node.marks.map((mark) => mark.attrs.value ?? mark.type.name)]);
    });
    return runs;
  };
  return { peer, view, show };
}
const query = (text: string) => ({ text, matchCase: false, wholeWords: true });

describe("replacing", () => {
  test.each<[string, Marked[], string, string, string[][]]>([
    [
      "the boat sank, a boat",
      [
        [4, 8, "bold"],
        [4, 8, "highlight", "green"],
        [4, 8, "link", "l1"],
        [4, 8, "comment", "c1"],
      ],
      "boat",
      "ship",
      [["the "], ["ship", "bold", "green", "l1", "c1"], [" sank, a ship"]],
    ],
    [
      "a boat b",
      [
        [2, 3, "bold"],
        [3, 6, "link", "l1"],
      ],
      "boat",
      "ship",
      [["a "], ["ship", "bold"], [" b"]],
    ],
    ["bold then plain", [[0, 5, "bold"]], "then", "than", [["bold ", "bold"], ["than plain"]]],
    ["a boat sank", [[4, 11, "comment", "c1"]], "boat", "ship", [["a "], ["ship sank", "c1"]]],
    [
      "a boat b",
      [
        [2, 4, "comment", "c1"],
        [4, 6, "comment", "c2"],
      ],
      "boat",
      "ship",
      [["a "], ["s", "c1"], ["hip", "c2"], [" b"]],
    ],
    ["a é b", [[2, 3, "comment", "c1"]], "é", "👩‍👧", [["a "], ["👩‍👧", "c1"], [" b"]]],
    ["a boat b", [[2, 6, "bold"]], "boat", "", [["a  b"]]],
    ["He said no. no", [], "no", "don't", [["He said don’t. don’t"]]],
    ["no, he said no", [], "no", '"no"', [["“no”, he said “no”"]]],
  ])("%s, %j", (text, marks, from, to, runs) => {
    const { peer, view, show } = open(text, ...marks);
    setQuery(view, query(from));
    replaceAllMatches(view, to);
    expect(show()).toEqual(runs);
    expect(show(peer.stored)).toEqual(runs);
  });

  test("every match is counted, and the count goes when something else happens", () => {
    const { view, show } = open("Sam said the same to Sam’s sister");
    setQuery(view, query("sam"));
    expect(searchState(view).matches).toHaveLength(2);
    replaceAllMatches(view, "Tom");
    expect(show()).toEqual([["Tom said the same to Tom’s sister"]]);
    expect(searchState(view)).toMatchObject({ matches: [], replaced: 2 });
    setQuery(view, query("tom"));
    expect(searchState(view).replaced).toBeUndefined();
  });

  test("replacing one moves on, even when the new text holds the old", () => {
    const { view, show } = open("Sam met Sam and Sam");
    setQuery(view, query("Sam"));
    expect(searchState(view).current).toBe(0);
    replaceMatch(view, "Sam Smith");
    expect(show()).toEqual([["Sam Smith met Sam and Sam"]]);
    expect(searchState(view).current).toBe(1);
    stepMatch(view, 1);
    replaceMatch(view, "Tom");
    expect(show()).toEqual([["Sam Smith met Sam and Tom"]]);
    expect(searchState(view).current).toBe(0);
  });

  test("replacing goes to the nearest match first when the caret has moved away", () => {
    const { peer, view, show } = open("Sam met Sam");
    setQuery(view, query("Sam"));
    peer.dispatch(peer.state.tr.setSelection(TextSelection.create(peer.state.doc, 6)));
    expect(searchState(view).current).toBe(-1);
    replaceMatch(view, "Tom");
    expect(show()).toEqual([["Sam met Sam"]]);
    replaceMatch(view, "Tom");
    expect(show()).toEqual([["Sam met Tom"]]);
  });
});

test("stepping goes round in both directions", () => {
  const { view } = open("a b a b a");
  setQuery(view, query("a"));
  const seen = ([1, 1, 1, -1, -1] as const).map((by) => {
    stepMatch(view, by);
    return searchState(view).current;
  });
  expect(seen).toEqual([1, 2, 0, 2, 1]);
});
