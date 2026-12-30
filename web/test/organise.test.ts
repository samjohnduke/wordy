import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, test, vi } from "vitest";
import { readOutline, unfoldTo } from "../src/app/outline";
import { Places } from "../src/app/places";
import { searchProject } from "../src/app/search";
import { ProjectStore } from "../src/app/store";
import { type ViewId, Workspace } from "../src/app/workspace";
import { GOAL_HELP, parseGoal } from "../src/doc/goals";
import { Project } from "../src/doc/project";
import type { Kind, NodeId, Space } from "../src/doc/schema";
import { queryPattern } from "../src/editor/annotations";
import { createItem } from "../src/ui/sidebar";

function browserStorage() {
  const kept = new Map<string, string>();
  return {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  };
}
beforeEach(() => void vi.stubGlobal("localStorage", browserStorage()));

function desk() {
  const project = Project.create("Book");
  const store = new ProjectStore("p", project.doc, undefined, undefined);
  const refresh = () => {
    store.snapshot = { ...store.snapshot, outline: readOutline(store.project) };
  };
  refresh();
  const workspace: Workspace = new Workspace(store, "home", (view) => workspace.show(view));
  const add = (parent: NodeId, kind: Kind, title: string) => {
    const id = store.project.createNode(parent, kind, title);
    refresh();
    return id;
  };
  return { project: store.project, workspace, refresh, add };
}

describe("goals", () => {
  test("as people type them", () => {
    for (const typed of ["80000", "80,000", "80 000", "80\u{a0}000", "80k", "80 K", " 80,000 "])
      expect(parseGoal(typed), typed).toBe(80_000);
    expect(parseGoal("1,250,000")).toBe(1_250_000);
    for (const none of ["", "  ", "0"]) expect(parseGoal(none)).toBeUndefined();
    for (const wrong of [
      "80,",
      "80,00",
      "8000,000",
      "1,250 000",
      ",000",
      "80.000",
      "2.5k",
      "-500",
      "lots",
      "k",
      "99999999999999999999",
    ])
      expect(() => parseGoal(wrong), wrong).toThrow(GOAL_HELP);
  });
});

describe("an empty book", () => {
  test("starts with one chapter and scene, open at its text", () => {
    const { project, workspace } = desk();
    workspace.startWriting();
    const [chapter, ...others] = project.children(project.root("manuscript")!);
    expect(others).toEqual([]);
    expect(project.node(chapter!)!.title).toBe("Chapter 1");
    const [scene] = project.children(chapter!);
    expect(project.node(scene!)!.title).toBe("Scene 1");
    expect(workspace.state.view).toBe(scene);
    expect(workspace.takeJump(scene!)).toEqual({ from: 0, to: 0 });
    expect(project.firstScene()).toBeUndefined();
  });
});

describe("a new item", () => {
  const make = (space: Space, kind: Kind, from: (made: ReturnType<typeof desk>) => ViewId) => {
    const made = desk();
    const view = from(made);
    made.workspace.show(view);
    createItem(made.workspace, space, kind);
    const id = made.workspace.state.view as NodeId;
    return { ...made, from: view as NodeId, id };
  };

  test("chapter goes after the chapter that is open", () => {
    const { project, id, from } = make("manuscript", "chapter", ({ project, add }) => {
      const root = project.root("manuscript")!;
      const one = add(root, "chapter", "One");
      add(root, "chapter", "Two");
      return one;
    });
    expect(project.children(project.root("manuscript")!).indexOf(id)).toBe(1);
    expect(project.children(from)).toEqual([]);
  });

  test("chapter goes after the chapter of the scene that is open", () => {
    const { project, id } = make("manuscript", "chapter", ({ project, add }) => {
      const root = project.root("manuscript")!;
      const scene = add(add(root, "chapter", "One"), "scene", "Harbour");
      add(root, "chapter", "Two");
      return scene;
    });
    expect(project.children(project.root("manuscript")!).indexOf(id)).toBe(1);
  });

  test("chapter goes inside an act, and a scene inside a chapter", () => {
    const act = make("manuscript", "chapter", ({ project, add }) =>
      add(project.root("manuscript")!, "act", "Act I"),
    );
    expect(act.project.children(act.from)).toEqual([act.id]);
    const chapter = make("manuscript", "scene", ({ project, add }) =>
      add(project.root("manuscript")!, "chapter", "One"),
    );
    expect(chapter.project.children(chapter.from)).toEqual([chapter.id]);
  });

  test("character stays out of the manuscript when a scene is open", () => {
    const { project, id } = make("world", "entity", ({ project, add }) =>
      add(project.root("manuscript")!, "scene", "Harbour"),
    );
    expect(project.children(project.root("world")!)).toEqual([id]);
  });
});

test("trashing a chapter closes its scenes and shows the nearest open tab", () => {
  const { project, workspace, add } = desk();
  const root = project.root("manuscript")!;
  const chapter = add(root, "chapter", "One");
  const harbour = add(chapter, "scene", "Harbour");
  const loose = add(root, "scene", "Loose");
  for (const id of [loose, chapter, harbour]) workspace.show(id);
  workspace.trash(chapter);
  expect(workspace.state.tabs).toEqual([loose]);
  expect(workspace.state.view).toBe(loose);
  expect(project.children(root)).toEqual([loose]);
});

test("deleting a trashed chapter for good closes its open scene", () => {
  const { project, workspace, add } = desk();
  const chapter = add(project.root("manuscript")!, "chapter", "One");
  const harbour = add(chapter, "scene", "Harbour");
  workspace.trash(chapter);
  workspace.show(harbour);
  workspace.deleteForever(chapter);
  expect(workspace.state.tabs).toEqual([]);
  expect(workspace.state.view).toBe("home");
  expect(project.node(harbour)).toBeUndefined();
});

test("showing an item unfolds only what it sits in", () => {
  const { project, add } = desk();
  const root = project.root("manuscript")!;
  const one = add(root, "chapter", "One");
  const two = add(root, "chapter", "Two");
  const dusk = add(two, "scene", "Dusk");
  const outline = readOutline(project);
  const closed = unfoldTo(outline, new Set([one, two]), dusk);
  expect([...closed]).toEqual([one]);
  expect(unfoldTo(outline, closed, dusk)).toBe(closed);
});

test("search covers other names and sheet fields, a matching line at a time", () => {
  const { project, add } = desk();
  const mara = add(project.root("world")!, "entity", "Mara");
  project.edit(mara, (node) => {
    node.addTo("aliases", "The Gull");
    node.setField("appearance", "Tall.\nA gull-feather hat.");
  });
  const find = (text: string) =>
    searchProject(readOutline(project), project, queryPattern({ text, matchCase: false })!);
  expect(find("gull").map(({ details }) => details.map(({ text }) => text))).toEqual([
    ["The Gull", "A gull-feather hat."],
  ]);
  expect(find("mara")).toMatchObject([{ details: [], hits: [] }]);
  expect(find("anchor")).toEqual([]);
});

describe("places", () => {
  const id = (n: number) => `${n}@1` as NodeId;
  const place = { from: 3, to: 5, scroll: 120 };

  test("last across a reload, newest kept", () => {
    const places = new Places("k");
    for (let n = 0; n < 250; n++) places.set(id(n), place);
    const later = new Places("k");
    expect(later.get(id(249))).toEqual(place);
    expect(later.get(id(50))).toEqual(place);
    expect(later.get(id(49))).toBeUndefined();
  });

  test("two tabs keep each other's", () => {
    const [here, there] = [new Places("k"), new Places("k")];
    here.set(id(1), place);
    there.set(id(2), place);
    expect(new Places("k").get(id(1))).toEqual(place);
  });

  test("last as long as the page when storage is refused or damaged", () => {
    localStorage.setItem("k", "{}");
    expect(new Places("k").get(id(1))).toBeUndefined();
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const refuse = () => {
      throw new Error("refused");
    };
    vi.stubGlobal("localStorage", { getItem: refuse, setItem: refuse });
    const places = new Places("k");
    places.set(id(1), place);
    places.set(id(2), place);
    expect(places.get(id(1))).toEqual(place);
  });
});

test("small grey text reads at 4.5:1 on every surface, light and dark", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  const token = (name: string) =>
    new RegExp(`--${name}: light-dark\\((#\\w{6}), (#\\w{6})\\)`)
      .exec(css)!
      .slice(1)
      .map((hex) => [1, 3, 5].map((at) => Number.parseInt(hex.slice(at, at + 2), 16)));
  const light = (rgb: number[]) => {
    const [r, g, b] = rgb.map((v) =>
      v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4,
    );
    return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
  };
  const [muted, accent, paper] = [token("muted"), token("accent"), token("paper")];
  for (const theme of [0, 1]) {
    const current = paper[theme]!.map((v, i) => v * 0.86 + accent[theme]![i]! * 0.14);
    const surfaces = ["paper", "paper-2", "paper-3", "sheet"].map((name) => token(name)[theme]!);
    for (const surface of [...surfaces, current]) {
      const [low, high] = [light(muted[theme]!), light(surface)].sort((a, b) => a - b);
      expect((high! + 0.05) / (low! + 0.05)).toBeGreaterThanOrEqual(4.5);
    }
  }
});
