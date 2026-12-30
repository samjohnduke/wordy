import { LoroMap } from "loro-crdt";
import { beforeEach, expect, test, vi } from "vitest";
import { ProjectStore } from "../src/app/store";
import { Workspace } from "../src/app/workspace";
import { newDoc, Project } from "../src/doc/project";
import type { NodeId } from "../src/doc/schema";
import { docFromDelta, schema } from "../src/editor/schema";

// What an older Wordy stored and this one no longer shows.
const SETTINGS = { daily_goal: 500, manuscript_goal: 80_000, deadline: "2027-03-01" };
const DAY = { words_start: 10, words_end: 42, seconds: 90 };
const TAGS = ["sea", "night"];
const STYLED = [
  { insert: "One", attributes: { smallcaps: true } },
  { insert: " " },
  { insert: "two", attributes: { strike: true, highlight: "pink" } },
  { insert: "\n" },
];

const raw = (project: Project, id: NodeId) => project.tree.getNodeByID(id)!.data.toJSON();
const kept = (project: Project, id: NodeId) => {
  const { status, word_goal, tags } = raw(project, id);
  return { status, word_goal, tags, body: project.node(id)!.body!.toDelta() };
};
const OLD = { status: "final", word_goal: 900, tags: TAGS, body: STYLED };

function oldBook() {
  const project = Project.create("Book");
  const chapter = project.createNode(project.root("manuscript")!, "chapter", "One");
  const scene = project.createNode(chapter, "scene", "Harbour");
  const { data } = project.tree.getNodeByID(scene)!;
  data.set("status", "final");
  data.set("word_goal", 900);
  for (const tag of TAGS) data.ensureMergeableList("tags").push(tag);
  const body = project.node(scene)!.ensureBody();
  body.delete(0, body.length);
  body.applyDelta(STYLED);
  const settings = project.doc.getMap("project").ensureMergeableMap("settings");
  for (const [key, value] of Object.entries(SETTINGS)) settings.set(key, value);
  const day = project.doc.getMap("sessions").setContainer("2026-12-01", new LoroMap());
  for (const [key, value] of Object.entries(DAY)) day.set(key, value);
  project.commit();
  return { project, chapter, scene };
}

const expectReports = (project: Project) =>
  expect(project.doc.toJSON()).toMatchObject({
    project: { settings: SETTINGS },
    sessions: { "2026-12-01": DAY },
  });

beforeEach(() => {
  const old = new Map([
    ["wordy-tabs-p", '["1@1"]'],
    ["wordy-prefs", '{"theme":"dark","filter":"#sea","goal":3}'],
    ["wordy-last-p", '"nonsense"'],
  ]);
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => old.get(key) ?? null,
    setItem: (key: string, value: string) => void old.set(key, value),
  });
});

test("editing keeps what is no longer shown", () => {
  const { project, chapter, scene } = oldBook();
  project.edit(scene, (node) => node.set("title", "Quay"));
  project.setIncluded(scene, false);
  project.setSpellcheck(false);
  project.moveNode(scene, chapter, "before");
  project.rename("Another");
  expect(kept(project, scene)).toEqual(OLD);
  expect(project.doc.toJSON().project.settings).toEqual({ ...SETTINGS, spellcheck: false });
  expectReports(project);
});

test("so does duplicating, on its own or with its chapter", () => {
  const { project, chapter, scene } = oldBook();
  expect(kept(project, project.duplicateNode(scene))).toEqual(OLD);
  const [inside] = project.children(project.duplicateNode(chapter));
  expect(kept(project, inside!)).toEqual(OLD);
  expectReports(project);
});

test("so does the trash", () => {
  const { project, chapter, scene } = oldBook();
  project.trashNode(chapter);
  expect(kept(project, scene)).toEqual(OLD);
  project.restoreNode(chapter);
  expect(kept(project, scene)).toEqual(OLD);
  expectReports(project);
});

test("so does syncing, and going back to a version", () => {
  const { project, scene } = oldBook();
  project.saveVersion(scene, "First");
  const other = new Project(newDoc());
  other.doc.import(project.doc.export({ mode: "snapshot" }));
  other.edit(scene, (node) => node.set("title", "Quay"));
  other.node(scene)!.body!.insert(0, "New ");
  other.restoreVersion(other.versions(scene)[0]!);
  project.doc.import(other.doc.export({ mode: "update", from: project.doc.version() }));
  expect(project.node(scene)!.title).toBe("Quay");
  expect(kept(project, scene)).toEqual(OLD);
  expectReports(project);
});

test("opening a book changes nothing in it, whatever this browser remembers", () => {
  const { project, scene } = oldBook();
  const before = project.doc.version().toJSON();
  const store = new ProjectStore("p", project.doc, undefined, undefined);
  const workspace: Workspace = new Workspace(store, "home", (view) => workspace.show(view));
  workspace.open(scene);
  expect(workspace.state.view).toBe(scene);
  expect(project.doc.version().toJSON()).toEqual(before);
});

test("the text still shows its old styles", () => {
  const doc = docFromDelta(STYLED);
  const { smallcaps, strike, highlight } = schema.marks;
  const [one, , two] = doc.child(0).content.content;
  expect(smallcaps!.isInSet(one!.marks)).toBeTruthy();
  expect(strike!.isInSet(two!.marks)).toBeTruthy();
  expect(highlight!.isInSet(two!.marks)!.attrs.value).toBe("pink");
});
