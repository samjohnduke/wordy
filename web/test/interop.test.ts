import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { LoroMap } from "loro-crdt";
import { expect, test } from "vitest";
import { newDoc, Project } from "../src/doc/project";
import { countWords } from "../src/doc/words";
import { docFromDelta } from "../src/editor/schema";

const BODY = "Title\nHi 🎉 Mara’s naïve walk.\n\nEnd\n";
// Older books hold goals and daily counts, which nothing shows any more.
const DAY = { words_start: 10, words_end: 42, seconds: 90 };
const fixture = (name: string) => new URL(`fixtures/${name}`, import.meta.url);

// See crates/wordy-doc/tests/web_interop.rs, which reads this file.
test.runIf(process.env.UPDATE_FIXTURES)("write the file the desktop app reads", () => {
  const project = Project.create("Web novel");
  const chapter = project.createNode(project.root("manuscript")!, "chapter", "One");
  const scene = project.createNode(chapter, "scene", "Harbour");
  const mara = project.createNode(project.root("world")!, "entity", "Mara");
  project.edit(mara, (node) => {
    node.addTo("aliases", "Captain");
    node.setField("role", "Lead");
    node.addRecord("relations", { to: scene, kind: "seen in", note: "once" });
  });
  project.edit(scene, (node) => {
    node.set("status", "revised");
    node.set("word_goal", 500);
    const body = node.ensureBody();
    body.delete(0, body.length);
    body.insert(0, BODY);
    body.mark({ start: 5, end: 6 }, "block", "h1");
    body.mark({ start: 12, end: 16 }, "bold", true);
    body.mark({ start: 12, end: 16 }, "link", mara);
  });
  project.saveVersion(scene, "First");
  project.edit(scene, (node) => node.ensureBody().insert(0, "New "));
  project.doc.getMap("project").ensureMergeableMap("settings").set("daily_goal", 300);
  const day = project.doc.getMap("sessions").setContainer("2026-12-01", new LoroMap());
  for (const [key, value] of Object.entries(DAY)) day.set(key, value);
  const manuscript = project.root("manuscript")!;
  for (const title of ["Two", "Three", "Four"]) project.createNode(manuscript, "chapter", title);
  project.trashNode(project.children(manuscript)[2]!);
  writeFileSync(fixture("web.loro"), project.doc.export({ mode: "snapshot" }));
});

test.skipIf(!existsSync(fixture("desktop.loro")))("reads what the desktop app wrote", () => {
  const project = new Project(newDoc());
  project.doc.import(readFileSync(fixture("desktop.loro")));
  expect(project.name).toBe("Desktop novel");

  const [chapter] = project.children(project.root("manuscript")!);
  const [scene] = project.children(chapter!);
  const node = project.node(scene!)!;
  expect(node.title).toBe("Harbour");
  expect(project.tree.getNodeByID(scene!)!.data.toJSON()).toMatchObject({
    status: "revised",
    word_goal: 500,
  });
  expect(node.body!.toString()).toBe(`New ${BODY}`);
  expect(countWords(node.text)).toBe(7);

  const doc = docFromDelta(node.body!.toDelta());
  expect(doc.content.content.map((para) => para.attrs.block)).toEqual(["h1", "p", "p", "p"]);
  const marked = doc.child(1).child(1);
  expect(marked.text).toBe("Mara");
  expect(marked.marks.map((mark) => mark.type.name)).toEqual(["bold", "link"]);

  const mara = project.node(project.children(project.root("world")!)[0]!)!;
  expect(mara.aliases).toEqual(["Captain"]);
  expect(mara.fields).toEqual({ role: "Lead" });
  expect(mara.relations).toEqual([{ to: scene, kind: "seen in", note: "once" }]);
  expect(marked.marks[1]!.attrs.value).toBe(mara.id);

  const [version] = project.versions(scene!);
  expect(project.versionBody(version!).text).toBe(BODY);
  expect(project.doc.toJSON()).toMatchObject({
    project: { settings: { daily_goal: 300 } },
    sessions: { "2026-12-01": DAY },
  });
});

test.skipIf(!existsSync(fixture("desktop.loro")))("restores what the desktop app trashed", () => {
  const project = new Project(newDoc());
  project.doc.import(readFileSync(fixture("desktop.loro")));
  const manuscript = project.root("manuscript")!;
  const titles = () => project.children(manuscript).map((id) => project.node(id)!.title);
  expect(titles()).toEqual(["One", "Two", "Four"]);
  project.restoreNode(project.children(project.trash("manuscript")!)[0]!);
  expect(titles()).toEqual(["One", "Two", "Three", "Four"]);
});
