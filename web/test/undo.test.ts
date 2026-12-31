import type { EditorView } from "prosemirror-view";
import { beforeEach, describe, expect, test, vi } from "vitest";
import { Arranging } from "../src/app/arranging";
import { readOutline } from "../src/app/outline";
import { ProjectStore } from "../src/app/store";
import { Workspace } from "../src/app/workspace";
import { Project } from "../src/doc/project";
import type { NodeId } from "../src/doc/schema";
import { Histories } from "../src/editor/history";
import { BodyBinding } from "../src/editor/binding";
import { createItem } from "../src/app/create";
import { Peer } from "./peer";

beforeEach(() => {
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  });
});

function book() {
  const project = Project.create("Book");
  const store = new ProjectStore("p", project.doc, undefined, undefined);
  store.room.state = { ...store.room.state, role: "owner" };
  const refresh = () => store["update"]({ outline: readOutline(project) });
  refresh();
  const workspace: Workspace = new Workspace(store, "home", (view) => workspace.show(view));
  const act =
    <T extends unknown[]>(work: (...args: T) => void) =>
    (...args: T) => {
      work(...args);
      refresh();
    };
  const root = project.root("manuscript")!;
  const chapter = (title: string) => {
    const id = project.node(project.createChapter(root, title))!.parent!;
    refresh();
    return id;
  };
  const titles = (parent: NodeId = root) =>
    project.children(parent).map((id) => project.node(id)!.title);
  return {
    project,
    store,
    workspace,
    root,
    chapter,
    titles,
    act,
    undo: act(() => workspace.undo()),
    redo: act(() => workspace.redo()),
    said: () => workspace.state.notice?.text,
  };
}

describe("undo", () => {
  test("puts a moved chapter back, and redo moves it again", () => {
    const { workspace, chapter, titles, act, undo, redo, said } = book();
    const [one, , three] = ["One", "Two", "Three"].map(chapter);
    act(() => workspace.move(three!, one!, "before"))();
    expect(titles()).toEqual(["Three", "One", "Two"]);
    expect(workspace.state.notice).toEqual({ text: "Moved “Three”.", canUndo: true });
    undo();
    expect(titles()).toEqual(["One", "Two", "Three"]);
    expect(workspace.state.notice?.canUndo).toBe(false);
    redo();
    expect(titles()).toEqual(["Three", "One", "Two"]);
    undo();
    undo();
    expect(titles()).toEqual(["One", "Two", "Three"]);
    expect(said()).toBe("“Three” is back where it was.");
  });

  test("takes a scene back to its own chapter, between the same scenes", () => {
    const { project, workspace, chapter, titles, act, undo } = book();
    const [one, two] = ["One", "Two"].map(chapter);
    const middle = project.createNode(one!, "scene", "Middle");
    project.createNode(one!, "scene", "Last");
    act(() => workspace.move(middle, two!, "inside"))();
    expect(titles(two)).toEqual(["", "Middle"]);
    undo();
    expect(titles(one)).toEqual(["", "Middle", "Last"]);
  });

  test("ignores a move that goes nowhere", () => {
    const { workspace, chapter } = book();
    const [one, two] = ["One", "Two"].map(chapter);
    workspace.move(one!, two!, "before");
    workspace.move(one!, one!, "inside");
    expect(workspace.arranging.undo()).toBeUndefined();
    expect(workspace.state.notice).toBeUndefined();
  });

  test("brings back what was trashed, open as it was", () => {
    const { project, workspace, chapter, titles, act, undo, redo } = book();
    const [, two] = ["One", "Two", "Three"].map(chapter);
    const [scene] = project.children(two!);
    act(() => workspace.open(two!))();
    act(() => workspace.trash(two!))();
    expect(titles()).toEqual(["One", "Three"]);
    expect(workspace.state.tabs).toEqual([]);
    undo();
    expect(titles()).toEqual(["One", "Two", "Three"]);
    expect(workspace.state.view).toBe(scene);
    redo();
    expect(titles()).toEqual(["One", "Three"]);
  });

  test("reopens what was trashed even before the app has moved on from it", () => {
    const { project, store, chapter } = book();
    const [one, two] = ["One", "Two"].map(chapter);
    const [first, second] = [project.children(one!)[0]!, project.children(two!)[0]!];
    const visits: string[] = [];
    const slow = new Workspace(store, second, (view) => void visits.push(view));
    slow.set({ tabs: [first, second] });
    slow.trash(two!);
    slow.undo();
    expect(visits).toEqual([first, second]);
    expect(slow.state.tabs).toEqual([first, second]);
  });

  test("puts something new in the trash with what was written in it", () => {
    const { project, workspace, titles, act, undo, redo } = book();
    act(() => createItem(workspace, "manuscript", "chapter"))();
    const [chapter] = project.children(project.root("manuscript")!);
    const [scene] = project.children(chapter!);
    project.node(scene!)!.body!.insert(0, "Kept.");
    project.commit();
    undo();
    expect(titles()).toEqual([]);
    expect(titles(project.trash("manuscript"))).toEqual(["New chapter"]);
    redo();
    expect(titles()).toEqual(["New chapter"]);
    expect(project.node(scene!)!.text).toBe("Kept.");
  });

  test("covers copies, scenes, World entries, restoring and leaving out", () => {
    const { project, workspace, root, chapter, titles, act, undo } = book();
    const one = chapter("One");
    act(() => workspace.duplicate(one))();
    undo();
    act(() => workspace.addScene(one))();
    undo();
    act(() => createItem(workspace, "world", "entity", "character"))();
    undo();
    expect([titles(root), titles(one), titles(project.root("world"))]).toEqual([["One"], [""], []]);
    act(() => workspace.setIncluded(one, false))();
    undo();
    expect(project.node(one)!.included).toBe(true);
    project.trashNode(one);
    act(() => workspace.restore(one))();
    undo();
    expect(titles()).toEqual([]);
  });

  test("brings back an old name, and asks about it in the text", () => {
    const { project, store, workspace, act, undo } = book();
    const mara = project.createNode(project.root("world")!, "entity", "Mara");
    const note = project.createNode(project.root("notes")!, "note", "Plan");
    act(() => {
      store.rename(mara, "Marta");
      workspace.renamed(mara, "Mara");
    })();
    expect(workspace.state.dialog).toBeUndefined();
    project.edit(mara, (node) => node.addTo("aliases", "Mara"));
    project.node(note)!.body!.insert(0, "Marta waits.");
    project.commit();
    undo();
    expect(project.node(mara)).toMatchObject({ title: "Mara", aliases: [] });
    expect(workspace.state.dialog).toMatchObject({ type: "renamed", from: "Marta", to: "Mara" });
  });

  test("leaves what someone else has changed since, and says so", () => {
    const { project, store, workspace, chapter, titles, act, undo, said } = book();
    const [one, two] = ["One", "Two"].map(chapter);
    act(() => {
      store.rename(one!, "First");
      workspace.renamed(one!, "One");
    })();
    store.rename(one!, "Theirs");
    undo();
    expect(titles()).toEqual(["Theirs", "Two"]);
    expect(said()).toContain("can’t be undone");

    act(() => workspace.trash(two!))();
    project.deleteNode(two!);
    undo();
    expect(titles()).toEqual(["Theirs"]);
    expect(said()).toContain("can’t be undone");
  });

  test("does nothing once the project can only be read", () => {
    const { store, workspace, chapter, titles, act, undo } = book();
    const [one, two] = ["One", "Two"].map(chapter);
    act(() => workspace.move(two!, one!, "before"))();
    store.room.state = { ...store.room.state, role: "reader" };
    undo();
    expect(titles()).toEqual(["Two", "One"]);
  });

  test("won't put a chapter back into an act that has gone", () => {
    const { project, workspace, root, titles, act, undo, said } = book();
    const part = project.createNode(root, "act", "Act I");
    const one = project.node(project.createChapter(part, "One"))!.parent!;
    act(() => workspace.move(one, root, "inside"))();
    project.trashNode(part);
    undo();
    expect(titles()).toEqual(["One"]);
    expect(said()).toContain("can’t be undone");
  });
});

test("in the text, writing and other changes are undone in the order they were made", () => {
  const log: string[] = [];
  const arranging = new Arranging();
  const step = (name: string) =>
    arranging.add({
      undo: () => !!log.push(`-${name}`),
      redo: () => !!log.push(`+${name}`),
      undone: "",
      redone: "",
    });
  const edits: string[] = [];
  const undone: string[] = [];
  const write = (name: string) => {
    edits.push(name);
    undone.length = 0;
    arranging.edited();
  };
  const travel = (from: string[], to: string[], sign: string) => () => {
    const name = from.pop();
    if (!name) return false;
    to.push(name);
    log.push(sign + name);
    return true;
  };
  const undo = () => arranging.undoInText(travel(edits, undone, "-"), () => void arranging.undo());
  const redo = () => arranging.redoInText(travel(undone, edits, "+"), () => void arranging.redo());

  write("a");
  step("move");
  write("b");
  write("c");
  step("name");
  step("trash");
  write("d");
  const order = ["a", "move", "b", "c", "name", "trash", "d"];
  while (undo());
  expect(log.splice(0)).toEqual(order.toReversed().map((name) => `-${name}`));
  while (redo());
  expect(log.splice(0)).toEqual(order.map((name) => `+${name}`));

  // From outside the text only the last step goes, and the order still holds afterwards.
  arranging.undo();
  while (undo());
  expect(log.splice(0)).toEqual(["-trash", "-d", "-name", "-c", "-b", "-move", "-a"]);

  // Text in a scene that isn't open can't be undone, and must not let an older step go instead.
  step("add");
  arranging.edited();
  expect(undo()).toBe(false);
  expect(log).toEqual([]);
});

test("an edit is counted once for each undo, however many letters it had", () => {
  const peer = new Peer();
  const history = new Histories(peer.doc).for(peer.body);
  let edits = 0;
  const binding = new BodyBinding(peer.doc, peer.body, history, () => edits++);
  binding.attach(peer as unknown as EditorView);
  const type = (text: string) => {
    for (const letter of text) {
      const before = peer.state;
      const applied = before.applyTransaction(before.tr.insertText(letter));
      peer.state = applied.state;
      binding.push(applied.transactions, before);
    }
  };
  vi.useFakeTimers({ toFake: ["Date"] });
  type("Gulls");
  vi.advanceTimersByTime(5_000);
  type(" cry");
  vi.useRealTimers();
  let undone = 0;
  while (binding.undo()) undone++;
  expect(peer.state.doc.textContent).toBe("");
  expect(edits).toBe(undone);
  while (binding.redo());
  expect(edits).toBe(undone);
});
