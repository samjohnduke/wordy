import { type Command, EditorState, TextSelection } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { describe, expect, test } from "vitest";
import type { Block } from "../src/doc/schema";
import {
  clearFormatting,
  editingPlugins,
  insertSceneBreak,
  isHighlighted,
  setBlock,
  setLink,
  toggleFormat,
  toggleHighlight,
} from "../src/editor/commands";
import { fromFlat, paragraph, schema } from "../src/editor/schema";

const plugins = editingPlugins({
  undo: () => false,
  redo: () => false,
  pickLink: () => {},
  comment: () => {},
  editComment: () => {},
});

/** `|` marks the caret; each line is `block:text`. */
function given(...lines: string[]) {
  let caret = 0;
  let offset = 0;
  const paragraphs = lines.map((line) => {
    const [block, raw] = [line.slice(0, line.indexOf(":")), line.slice(line.indexOf(":") + 1)];
    if (raw.includes("|")) caret = offset + raw.indexOf("|");
    const text = raw.replace("|", "");
    offset += text.length + 1;
    return paragraph(block as Block, text ? schema.text(text) : undefined);
  });
  const doc = schema.node("doc", null, paragraphs);
  return EditorState.create({
    doc,
    plugins,
    selection: TextSelection.create(doc, fromFlat(doc, caret)),
  });
}

function show(state: EditorState) {
  const { $head } = state.selection;
  const lines: string[] = [];
  state.doc.forEach((node, _, index) => {
    const text = node.textContent;
    const at = $head.parentOffset;
    lines.push(
      `${node.attrs.block}:${index === $head.index(0) ? `${text.slice(0, at)}|${text.slice(at)}` : text}`,
    );
  });
  return lines;
}

function run(state: EditorState, command: Command) {
  let next = state;
  command(state, (tr) => {
    next = state.apply(tr);
  });
  return next;
}

function host(state: EditorState) {
  const view = {
    state,
    dispatch(tr: Parameters<EditorView["dispatch"]>[0]) {
      view.state = view.state.apply(tr);
    },
    endOfTextblock: () => true,
  };
  return view;
}

function press(state: EditorState, key: string) {
  const view = host(state);
  const event = { key, keyCode: 0, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
  for (const plugin of plugins)
    if (
      plugin.props.handleKeyDown?.call(
        plugin,
        view as unknown as EditorView,
        event as KeyboardEvent,
      )
    )
      break;
  return show(view.state);
}

function type(state: EditorState, text: string, view = host(state)) {
  for (const letter of text) {
    const { from, to } = view.state.selection;
    const plain = () => view.state.tr.insertText(letter, from, to);
    const handled = plugins.some((plugin) =>
      plugin.props.handleTextInput?.call(
        plugin,
        view as unknown as EditorView,
        from,
        to,
        letter,
        plain,
      ),
    );
    if (!handled) view.dispatch(plain());
  }
  return show(view.state);
}

describe("Enter", () => {
  test.each([
    [["h1:Title|"], ["h1:Title", "p:|"]],
    [["h1:Ti|tle"], ["h1:Ti", "h1:|tle"]],
    [["quote:Said|"], ["quote:Said", "quote:|"]],
    [
      ["quote:Said", "quote:|"],
      ["quote:Said", "p:|"],
    ],
    [
      ["break:|", "p:next"],
      ["break:", "p:|", "p:next"],
    ],
  ])("%j", (before, after) => expect(press(given(...before), "Enter")).toEqual(after));
});

describe("Backspace", () => {
  test.each([
    [
      ["p:one", "h2:|two"],
      ["p:one", "p:|two"],
    ],
    [["h1:one", "p:|two"], ["h1:one|two"]],
    [
      ["p:one", "break:", "p:|two"],
      ["p:one", "p:|two"],
    ],
    [
      ["p:one", "break:|", "p:two"],
      ["p:one|", "p:two"],
    ],
    [
      ["p:one", "quote:|"],
      ["p:one", "p:|"],
    ],
    [["quote:|"], ["p:|"]],
    [["p:one", "h1:|"], ["p:one|"]],
    [
      ["break:", "quote:|two"],
      ["break:", "p:|two"],
    ],
  ])("%j", (before, after) => expect(press(given(...before), "Backspace")).toEqual(after));
});

describe("Delete", () => {
  test.each([
    [["h1:one|", "p:two"], ["h1:one|two"]],
    [
      ["p:one|", "break:", "p:two"],
      ["p:one|", "p:two"],
    ],
  ])("%j", (before, after) => expect(press(given(...before), "Delete")).toEqual(after));
});

describe("scene break", () => {
  test.each([
    [["p:|"], ["break:", "p:|"]],
    [["p:one |two"], ["p:one ", "break:", "p:|two"]],
    [["quote:one|two"], ["quote:one", "break:", "quote:|two"]],
    [["h1:one|two"], ["h1:one", "break:", "p:|two"]],
  ])("%j", (before, after) => expect(show(run(given(...before), insertSceneBreak))).toEqual(after));
});

describe("typing", () => {
  test.each([
    [["p:|"], "***", ["break:", "p:|"]],
    [["p:|"], '"Go," she said--"now..."', ["p:“Go,” she said—“now…”|"]],
    [["p:|"], "'Tis Mara's", ["p:’Tis Mara’s|"]],
    [["p:|"], '"I never--" She left.', ["p:“I never—” She left.|"]],
    [["p:|"], "get 'em, in the '90s.", ["p:get ’em, in the ’90s.|"]],
    [["break:|", "p:x"], "Hi", ["break:", "p:Hi|", "p:x"]],
  ])("%j + %s", (before, text, after) => expect(type(given(...before), text)).toEqual(after));
});

test("an apostrophe put right keeps its formatting", () => {
  let state = given("p:‘em|");
  state = state.apply(state.tr.addMark(1, 4, schema.marks.bold!.create()));
  const view = host(state);
  type(state, ",", view);
  expect(view.state.doc.textContent).toBe("’em,");
  expect(view.state.doc.nodeAt(1)!.marks.map((mark) => mark.type.name)).toEqual(["bold"]);
});

test("choosing the block a paragraph already has turns it back into body text", () => {
  const heading = run(given("p:Ti|tle"), setBlock("h1"));
  expect(show(heading)).toEqual(["h1:Ti|tle"]);
  expect(show(run(heading, setBlock("h1")))).toEqual(["p:Ti|tle"]);
});

test("linking at the caret inserts the entity's title", () => {
  const linked = run(given("p:I met |."), setLink("1@2", "Mara"));
  expect(show(linked)).toEqual(["p:I met Mara|."]);
  expect(linked.doc.rangeHasMark(7, 11, schema.marks.link!)).toBe(true);
});

test("clearing formatting leaves comments in place", () => {
  let state = given("p:some words");
  state = state.apply(state.tr.setSelection(TextSelection.create(state.doc, 1, 5)));
  state = run(state, toggleFormat("bold"));
  state = state.apply(state.tr.addMark(1, 5, schema.marks.comment!.create({ value: "c" })));
  state = run(state, clearFormatting);
  expect(state.doc.rangeHasMark(1, 5, schema.marks.bold!)).toBe(false);
  expect(state.doc.rangeHasMark(1, 5, schema.marks.comment!)).toBe(true);
});

describe("highlighting", () => {
  const { highlight, strike, smallcaps } = schema.marks;
  const colours = (state: EditorState) => {
    const found: unknown[] = [];
    state.doc.descendants((node) => {
      if (node.isText) found.push(node.marks.find((mark) => mark.type === highlight)?.attrs.value);
    });
    return found;
  };
  const selected = (from: number, to: number) => {
    const state = given("p:one two three");
    return state.apply(state.tr.setSelection(TextSelection.create(state.doc, from, to)));
  };

  test("turns on yellow, and off whatever colour is there", () => {
    const plain = selected(1, 14);
    const yellow = run(plain, toggleHighlight);
    expect(colours(yellow)).toEqual(["yellow"]);
    expect(isHighlighted(yellow)).toBe(true);
    expect(colours(run(yellow, toggleHighlight))).toEqual([undefined]);

    const pink = highlight!.create({ value: "pink" });
    const green = highlight!.create({ value: "green" });
    const mixed = plain.apply(plain.tr.addMark(1, 4, pink).addMark(5, 8, green));
    expect(isHighlighted(mixed)).toBe(true);
    expect(colours(run(mixed, toggleHighlight))).toEqual([undefined]);
  });

  test("at the caret changes what is typed next", () => {
    const on = run(given("p:one|"), toggleHighlight);
    expect(isHighlighted(on)).toBe(true);
    expect(isHighlighted(run(on, toggleHighlight))).toBe(false);
  });

  test("clearing formatting also removes styles that have no button", () => {
    const state = selected(1, 14);
    const old = state.apply(
      state.tr
        .addMark(1, 14, strike!.create())
        .addMark(1, 14, smallcaps!.create())
        .addMark(1, 14, highlight!.create({ value: "blue" })),
    );
    expect(run(old, clearFormatting).doc.child(0).child(0).marks).toEqual([]);
  });
});
