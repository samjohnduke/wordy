import { beforeEach, describe, expect, test, vi } from "vitest";
import { placeOf } from "../src/app/mentions";
import {
  canBeUntitled,
  displayTitle,
  fullTitle,
  isPageChapter,
  itemOf,
  liveItems,
  openedBy,
  readOutline,
  trail,
} from "../src/app/outline";
import { searchProject } from "../src/app/search";
import { ProjectStore } from "../src/app/store";
import { type ViewId, Workspace } from "../src/app/workspace";
import { Project } from "../src/doc/project";
import type { Kind, NodeId } from "../src/doc/schema";
import { queryPattern } from "../src/editor/annotations";
import { createItem } from "../src/app/create";

beforeEach(() => {
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  });
});

function book(project = Project.create("Book")) {
  const store = new ProjectStore("p", project.doc, undefined, undefined);
  const refresh = () => store["update"]({ outline: readOutline(store.project) });
  refresh();
  const visits: [ViewId, boolean | undefined][] = [];
  const workspace: Workspace = new Workspace(store, "home", (view, replace) => {
    visits.push([view, replace]);
    workspace.show(view);
  });
  const root = project.root("manuscript")!;
  const at = (id: NodeId) => store.snapshot.outline.nodes.get(id)!;
  return {
    project: store.project,
    store,
    workspace,
    refresh,
    visits,
    root,
    at,
    outline: () => store.snapshot.outline,
    title: (id: NodeId) => displayTitle(store.snapshot.outline, at(id)),
    isPage: (id: NodeId) => isPageChapter(store.snapshot.outline, at(id)),
    add(parent: NodeId, kind: Kind, title: string) {
      const id = store.project.createNode(parent, kind, title);
      refresh();
      return id;
    },
    page(title: string, parent = root) {
      const scene = store.project.createChapter(parent, title);
      refresh();
      return { scene, chapter: store.project.node(scene)!.parent! };
    },
    change(work: () => void) {
      work();
      refresh();
    },
  };
}

const write = (project: Project, id: NodeId, text: string) => {
  project.node(id)!.body!.insert(0, text);
  project.commit();
};
const sync = (a: Project, b: Project) => {
  a.doc.import(b.doc.export({ mode: "update", from: a.doc.version() }));
  b.doc.import(a.doc.export({ mode: "update", from: b.doc.version() }));
};
const fork = (project: Project) => {
  const doc = project.doc.fork();
  return new Project(doc);
};

describe("a page", () => {
  test("is a chapter whose only child is an unnamed scene in the book", () => {
    const { project, page, isPage, title, change, outline, at } = book();
    const { chapter, scene } = page("Dawn");
    expect(isPage(chapter)).toBe(true);
    expect([title(chapter), title(scene)]).toEqual(["Dawn", "Dawn"]);
    expect(project.node(scene)!.title).toBe("");
    expect(openedBy(outline(), chapter)).toBe(scene);
    expect(itemOf(outline(), at(scene)).id).toBe(chapter);

    change(() => project.setIncluded(scene, false));
    expect(isPage(chapter)).toBe(false);
    expect(title(scene)).toBe("Scene 1");
    change(() => project.setIncluded(scene, true));
    change(() => project.edit(scene, (node) => node.set("title", "The boat")));
    expect(isPage(chapter)).toBe(false);
    expect(title(scene)).toBe("The boat");
    change(() => project.edit(scene, (node) => node.set("title", "  ")));
    expect(isPage(chapter)).toBe(true);
  });

  test("stays one when the chapter is left out of the book", () => {
    const { project, page, isPage, change } = book();
    const { chapter } = page("Dawn");
    change(() => project.setIncluded(chapter, false));
    expect(isPage(chapter)).toBe(true);
  });

  test("is not an empty chapter, an act, or a chapter with a chapter in it", () => {
    const { add, root, isPage, title } = book();
    const empty = add(root, "chapter", "Empty");
    const act = add(root, "act", "Act");
    const loose = add(act, "scene", "");
    const outer = add(root, "chapter", "Outer");
    add(outer, "chapter", "");
    expect([empty, act, outer].map(isPage)).toEqual([false, false, false]);
    expect(title(loose)).toBe("Untitled scene");
  });

  test("is listed, found and placed once, as its chapter", () => {
    const { project, page, add, root, outline, at } = book();
    const act = add(root, "act", "Act I");
    const { chapter, scene } = page("Dawn", act);
    write(project, scene, "The tide went out.");
    expect([...liveItems(outline())].map(({ id }) => id)).toEqual([act, chapter]);
    expect(trail(outline(), scene)).toEqual(["Act I"]);
    expect(placeOf(outline(), at(scene))).toBe("Act I");
    const find = (text: string) =>
      searchProject(outline(), project, queryPattern({ text, matchCase: false })!);
    expect(find("tide").map(({ node, hits }) => [node.id, hits.length])).toEqual([[chapter, 1]]);
    expect(find("dawn").map(({ node }) => node.id)).toEqual([chapter]);
  });

  test("is duplicated, trashed and restored whole", () => {
    const { project, page, add, root, change, isPage, title, workspace, store } = book();
    const { chapter, scene } = page("Dawn");
    const after = add(root, "chapter", "Dusk");
    write(project, scene, "Words.");
    let copy!: NodeId;
    change(() => (copy = project.duplicateNode(chapter)));
    expect(isPage(copy)).toBe(true);
    expect(title(copy)).toBe("Dawn copy");
    expect(project.node(project.children(copy)[0]!)!.text).toBe("Words.");

    workspace.open(chapter);
    expect(workspace.state.view).toBe(scene);
    change(() => workspace.trash(chapter));
    expect(workspace.state.tabs).toEqual([]);
    expect(isPage(chapter)).toBe(true);
    expect(store.snapshot.outline.nodes.get(chapter)!.trashed).toBe(true);
    change(() => project.restoreNode(chapter));
    expect(project.children(root)).toEqual([chapter, copy, after]);
    expect(isPage(chapter)).toBe(true);
  });
});

describe("unnamed scenes", () => {
  test("are numbered by position among the scenes, and the number is never saved", () => {
    const { project, page, add, title, change, outline, at } = book();
    const { chapter, scene } = page("Dawn");
    const boat = add(chapter, "scene", "The boat");
    const last = add(chapter, "scene", "");
    expect([scene, boat, last].map(title)).toEqual(["Scene 1", "The boat", "Scene 3"]);
    expect(fullTitle(outline(), at(last))).toBe("Scene 3 of Dawn");
    expect(fullTitle(outline(), at(boat))).toBe("The boat");
    change(() => project.moveNode(last, scene, "before"));
    expect([last, scene].map(title)).toEqual(["Scene 1", "Scene 2"]);
    expect([last, scene].map((id) => project.node(id)!.title)).toEqual(["", ""]);
  });

  test("moved out of a chapter are untitled, and the one left behind is a page again", () => {
    const { project, page, add, root, title, change, isPage, outline, at } = book();
    const { chapter, scene } = page("Dawn");
    const second = add(chapter, "scene", "");
    expect(isPage(chapter)).toBe(false);
    change(() => project.moveNode(second, root, "inside"));
    expect(title(second)).toBe("Untitled scene");
    expect(canBeUntitled(outline(), at(second))).toBe(false);
    expect(isPage(chapter)).toBe(true);
    expect(title(scene)).toBe("Dawn");
  });

  test("stay unnamed when duplicated", () => {
    const { project, page, add } = book();
    const { chapter, scene } = page("Dawn");
    add(chapter, "scene", "The boat");
    expect(project.node(project.duplicateNode(scene))!.title).toBe("");
  });
});

describe("new chapter", () => {
  test("makes the chapter and its scene in one change and selects its title", () => {
    const { project, workspace, root, refresh } = book();
    const sent: Uint8Array[] = [];
    project.doc.subscribeLocalUpdates((bytes) => void sent.push(bytes));
    createItem(workspace, "manuscript", "chapter");
    expect(sent).toHaveLength(1);
    refresh();
    const [chapter] = project.children(root);
    const [scene] = project.children(chapter!);
    expect(project.node(chapter!)!.title).toBe("New chapter");
    expect(project.node(scene!)!.title).toBe("");
    expect(workspace.state.view).toBe(scene);
    expect(workspace.takeUnnamed(scene!)).toBe(true);
  });

  test("goes after the page that is open", () => {
    const { project, workspace, page, root, refresh } = book();
    const one = page("One");
    const two = page("Two");
    workspace.open(one.chapter);
    createItem(workspace, "manuscript", "chapter");
    refresh();
    const made = project.node(workspace.state.view as NodeId)!.parent;
    expect(project.children(root)).toEqual([one.chapter, made, two.chapter]);
  });

  test("is what Start writing makes in an empty book", () => {
    const { project, workspace, root, isPage, refresh } = book();
    workspace.startWriting();
    refresh();
    const chapters = project.children(root);
    expect(chapters.map(isPage)).toEqual([true]);
    const [scene] = project.children(chapters[0]!);
    expect(workspace.state.view).toBe(scene);
    expect(workspace.takeUnnamed(scene!)).toBe(false);
  });

  test("isn't needed when Start writing finds an empty chapter", () => {
    const { project, workspace, add, root } = book();
    const empty = add(root, "chapter", "One");
    workspace.startWriting();
    expect(project.children(root)).toEqual([empty]);
    expect(project.children(empty)).toEqual([workspace.state.view]);
  });
});

describe("add scene", () => {
  test("puts an unnamed scene last and opens it, and the chapter opens out", () => {
    const { project, workspace, page, isPage, refresh, title } = book();
    const { chapter, scene } = page("Dawn");
    workspace.addScene(chapter);
    refresh();
    const [first, added] = project.children(chapter);
    expect(first).toBe(scene);
    expect(workspace.state.view).toBe(added);
    expect(isPage(chapter)).toBe(false);
    expect([first!, added!].map(title)).toEqual(["Scene 1", "Scene 2"]);
  });

  test("New scene goes after the scene that is open", () => {
    const { project, workspace, page, add } = book();
    const { chapter, scene } = page("Dawn");
    const last = add(chapter, "scene", "Last");
    workspace.open(scene);
    createItem(workspace, "manuscript", "scene");
    expect(project.children(chapter)).toEqual([scene, workspace.state.view, last]);
    expect(project.node(workspace.state.view as NodeId)!.title).toBe("");
  });

  test("on two devices at once keeps both scenes and all the text", () => {
    const one = book();
    const { chapter, scene } = one.page("Dawn");
    write(one.project, scene, "First.");
    const other = fork(one.project);
    const mine = one.project.createNode(chapter, "scene", "");
    write(one.project, mine, "Mine.");
    const theirs = other.createNode(chapter, "scene", "");
    write(other, theirs, "Theirs.");
    sync(one.project, other);
    one.refresh();
    expect(one.project.children(chapter)).toEqual(other.children(chapter));
    const text = one.project.children(chapter).map((id) => one.project.node(id)!.text.trim());
    expect(text[0]).toBe("First.");
    expect(text.slice(1).sort()).toEqual(["Mine.", "Theirs."]);
    expect(one.isPage(chapter)).toBe(false);
  });
});

test("undo in the open text only reaches what was typed there", () => {
  const { project, store, workspace, page, refresh } = book();
  const { chapter, scene } = page("Dawn");
  const history = store.histories.for(project.node(scene)!.body!);
  store.rename(chapter, "Dusk");
  workspace.addScene(chapter);
  refresh();
  createItem(workspace, "manuscript", "chapter");
  expect(history.canUndo()).toBe(false);
});

describe("an open tab", () => {
  test("stays on its text when another device adds a scene, and when it goes again", () => {
    const { project, workspace, page, title, refresh, visits } = book();
    const { chapter, scene } = page("Dawn");
    workspace.open(chapter);
    const visited = visits.length;
    const other = fork(project);
    const added = other.createNode(chapter, "scene", "");
    sync(project, other);
    refresh();
    expect(workspace.state).toMatchObject({ view: scene, tabs: [scene] });
    expect(title(scene)).toBe("Scene 1");
    other.trashNode(added);
    sync(project, other);
    refresh();
    expect(workspace.state).toMatchObject({ view: scene, tabs: [scene] });
    expect(title(scene)).toBe("Dawn");
    expect(visits).toHaveLength(visited);
  });

  test("on a chapter's list turns into its text when the chapter becomes a page", () => {
    const { project, workspace, page, add, change, visits } = book();
    const { chapter, scene } = page("Dawn");
    const second = add(chapter, "scene", "The boat");
    workspace.show(scene);
    workspace.show(chapter);
    workspace.set({ reference: chapter });
    expect(workspace.state.tabs).toEqual([scene, chapter]);
    change(() => project.trashNode(second));
    expect(workspace.state).toMatchObject({ view: scene, tabs: [scene], reference: scene });
    expect(visits.at(-1)).toEqual([scene, true]);
  });

  test("in the background, and what is kept in view, follow too", () => {
    const { project, workspace, page, add, change } = book();
    const { chapter, scene } = page("Dawn");
    const second = add(chapter, "scene", "The boat");
    workspace.show(chapter);
    workspace.set({ reference: chapter });
    workspace.show("home");
    change(() => project.trashNode(second));
    expect(workspace.state).toMatchObject({ view: "home", tabs: [scene], reference: scene });
  });

  test("stored under a chapter's id reopens as its text", () => {
    const { store, page, refresh } = book();
    const { chapter, scene } = page("Dawn");
    localStorage.setItem("wordy-tabs-p", JSON.stringify([chapter, scene]));
    const visited: ViewId[] = [];
    const again = new Workspace(store, chapter, (view) => void visited.push(view));
    refresh();
    expect(again.state).toMatchObject({ view: scene, tabs: [scene] });
    expect(visited).toEqual([scene]);
    expect(again.lastText).toBe(scene);
  });

  test("put in the trash is on its way to the next one before the address bar says so", () => {
    const { store, page } = book();
    const [first, second] = [page("Dawn").scene, page("Dusk").scene];
    const late = new Workspace(store, first, () => {});
    late.show(second);
    late.trash(second);
    expect(late.state.view).toBe(second);
    expect(late.heading).toBe(first);
    late.show(first);
    expect(late.heading).toBe(first);
  });

  test("changes nothing in the book", () => {
    const { project, workspace, page, add, root } = book();
    const pages = [page("Dawn").chapter, add(root, "chapter", "Empty")];
    const named = add(add(root, "chapter", "Old"), "scene", "Harbour");
    const before = project.doc.version().toJSON();
    for (const id of [...pages, project.node(named)!.parent!, named]) workspace.open(id);
    expect(project.doc.version().toJSON()).toEqual(before);
  });
});

test("the words of a page left out of the book aren't in its length", () => {
  const { project, page, store, outline, change } = book();
  const { chapter, scene } = page("Dawn");
  const words = new Map([[scene, 3]]);
  expect(store["total"](outline(), words)).toBe(3);
  change(() => project.setIncluded(chapter, false));
  expect(store["total"](outline(), words)).toBe(0);
});
