import { describe, expect, test } from "vitest";
import {
  addDays,
  daysBetween,
  localDate,
  requiredPace,
  streak,
  wordsPerDay,
  wordsPerWeek,
} from "../src/doc/dates";
import { Matcher } from "../src/doc/mentions";
import { scanPlaceholders, snippet } from "../src/doc/placeholders";
import { newDoc, Project } from "../src/doc/project";
import type { NodeId } from "../src/doc/schema";
import { countWords, wordAt, wordDiff } from "../src/doc/words";

function book() {
  const project = Project.create("Book");
  const manuscript = project.root("manuscript")!;
  const chapter = project.createNode(manuscript, "chapter", "One");
  const scene = project.createNode(chapter, "scene", "Harbour");
  return { project, manuscript, chapter, scene };
}

function write(project: Project, id: NodeId, text: string) {
  const body = project.node(id)!.ensureBody();
  body.delete(0, body.length);
  body.insert(0, text);
  project.commit();
}

const titles = (project: Project, parent: NodeId) =>
  project.children(parent).map((id) => project.node(id)!.title);

describe("the tree", () => {
  test("a new item goes after the one it is made from", () => {
    const { project, chapter, scene } = book();
    project.createNode(chapter, "scene", "Last");
    project.createNode(chapter, "scene", "Between", scene);
    expect(titles(project, chapter)).toEqual(["Harbour", "Between", "Last"]);
  });

  test("moves before, after and inside, but never into itself", () => {
    const { project, manuscript, chapter, scene } = book();
    const two = project.createNode(manuscript, "chapter", "Two");
    project.moveNode(two, chapter, "before");
    expect(titles(project, manuscript)).toEqual(["Two", "One"]);
    project.moveNode(two, chapter, "after");
    expect(titles(project, manuscript)).toEqual(["One", "Two"]);
    project.moveNode(scene, two, "inside");
    expect(titles(project, two)).toEqual(["Harbour"]);
    project.moveNode(two, scene, "inside");
    expect(titles(project, manuscript)).toEqual(["One", "Two"]);
  });

  test("a duplicate is a separate copy of everything inside", () => {
    const { project, manuscript, chapter, scene } = book();
    write(project, scene, "Rain.\n");
    project.edit(scene, (node) => node.addTo("tags", "sea"));
    const copy = project.duplicateNode(chapter);
    expect(titles(project, manuscript)).toEqual(["One", "One copy"]);
    const [inner] = project.children(copy);
    expect(project.node(inner!)!.tags).toEqual(["sea"]);
    write(project, inner!, "Sun.\n");
    expect(project.node(scene)!.text).toBe("Rain.");
  });

  test("trash, restore and delete", () => {
    const { project, manuscript, chapter, scene } = book();
    project.trashNode(chapter);
    expect(project.children(manuscript)).toEqual([]);
    project.restoreNode(chapter);
    expect(project.children(manuscript)).toEqual([chapter]);
    project.deleteNode(chapter);
    expect(project.node(chapter)).toBeUndefined();
    expect(project.node(scene)).toBeUndefined();
  });

  test("a place the desktop app noted for restoring does not outlive its use", () => {
    const { project, manuscript, chapter } = book();
    const place = () => project.doc.getTree("nodes").getNodeByID(chapter)!.data.get("trashed_from");
    const noted = () =>
      project.edit(chapter, (node) => node.set("trashed_from", [manuscript, "", ""]));
    noted();
    project.trashNode(chapter);
    expect(place()).toBeUndefined();
    noted();
    project.restoreNode(chapter);
    expect(place()).toBeUndefined();
  });

  test("two people adding the project's roots end up with one set", () => {
    const { project } = book();
    const other = new Project(newDoc());
    other.doc.import(project.doc.export({ mode: "snapshot" }));
    other.ensureRoots();
    expect(other.root("manuscript")).toBe(project.root("manuscript"));
  });
});

describe("records", () => {
  test("a version keeps the text of its moment and restores it", () => {
    const { project, scene } = book();
    write(project, scene, "First.\n");
    project.saveVersion(scene, "Before");
    write(project, scene, "Second.\n");
    const [version] = project.versions(scene);
    expect(project.versionBody(version!).text).toBe("First.\n");
    expect(project.node(scene)!.text).toBe("Second.");
    project.restoreVersion(version!);
    expect(project.node(scene)!.text).toBe("First.");
  });

  test("a version still opens after the history before it is trimmed", () => {
    const { project, scene } = book();
    write(project, scene, "Long ago.\n");
    const frontiers = project.doc.frontiers();
    write(project, scene, "First.\n");
    project.saveVersion(scene, "Before");
    write(project, scene, "Second.\n");
    const trimmed = new Project(newDoc());
    trimmed.doc.import(project.doc.export({ mode: "shallow-snapshot", frontiers }));
    expect(trimmed.doc.isShallow()).toBe(true);
    const [version] = trimmed.versions(scene);
    expect(trimmed.versionBody(version!).text).toBe("First.\n");
    expect(trimmed.node(scene)!.text).toBe("Second.");
    trimmed.restoreVersion(version!);
    expect(trimmed.node(scene)!.text).toBe("First.");
  });

  test("a version whose history is gone says so instead of opening empty", () => {
    const { project, scene } = book();
    write(project, scene, "First.\n");
    project.saveVersion(scene, "Before");
    write(project, scene, "Second.\n");
    const trimmed = new Project(newDoc());
    trimmed.doc.import(
      project.doc.export({ mode: "shallow-snapshot", frontiers: project.doc.frontiers() }),
    );
    const [version] = trimmed.versions(scene);
    expect(() => trimmed.versionBody(version!)).toThrow("can't be opened");
  });

  test("renaming in the text changes links to that entity only", () => {
    const { project, scene } = book();
    const mara = project.createNode(project.root("world")!, "entity", "Mara");
    write(project, scene, "Mara met Mara.\n");
    const body = project.node(scene)!.body!;
    body.mark({ start: 0, end: 4 }, "link", mara);
    project.commit();
    expect(project.linkedMentions(mara, "Mara")).toEqual([{ node: scene, count: 1 }]);
    project.replaceLinkedMentions(mara, "Mara", "Marianne");
    expect(project.node(scene)!.text).toBe("Marianne met Mara.");
    expect(project.linkedMentions(mara, "Marianne")).toHaveLength(1);
  });

  test("a day's session keeps its start and adds up the time", () => {
    const { project } = book();
    project.updateSession("2026-12-27", 100, 150, 30);
    project.updateSession("2026-12-27", 100, 180, 20);
    expect(project.sessions()).toEqual([{ date: "2026-12-27", start: 100, end: 180, seconds: 50 }]);
  });

  test("comments and goals", () => {
    const { project, scene } = book();
    const comment = project.addComment(scene, "Why?");
    project.resolveComment(comment, true);
    expect(project.comments()).toMatchObject([{ text: "Why?", node: scene, resolved: true }]);
    project.setGoals({ daily: 500, deadline: "soon" });
    expect(project.goals).toEqual({ daily: 500, manuscript: undefined, deadline: undefined });
  });
});

describe("dates", () => {
  const session = (date: string, words: number) => ({ date, start: 0, end: words, seconds: 0 });

  test("days across a clock change", () => {
    expect(localDate(new Date(2026, 0, 5))).toBe("2026-01-05");
    expect(addDays("2026-03-28", 2)).toBe("2026-03-30");
    expect(daysBetween("2026-10-24", "2026-10-26")).toBe(2);
  });

  test("the pace counts today and the deadline", () => {
    const goals = { manuscript: 1000, deadline: "2026-12-31" };
    expect(requiredPace(goals, 500, "2026-12-27")).toBe(100);
    expect(requiredPace(goals, 500, "2027-01-01")).toBeUndefined();
  });

  test("a streak survives until today is over", () => {
    const sessions = [session("2026-12-25", 10), session("2026-12-26", 10)];
    expect(streak(sessions, "2026-12-27")).toBe(2);
    expect(streak(sessions, "2026-12-28")).toBe(0);
  });

  test("bars fill the gaps", () => {
    const sessions = [session("2026-12-25", 10), session("2026-12-27", 5)];
    expect(wordsPerDay(sessions, "2026-12-27", 3).map((bar) => bar.words)).toEqual([10, 0, 5]);
    expect(wordsPerWeek(sessions, "2026-12-27", 2).map((bar) => bar.words)).toEqual([0, 15]);
  });
});

describe("text", () => {
  const id = (n: number) => `${n}@1` as NodeId;

  test("words", () => {
    expect(countWords("Don’t — stop… 42 times.\n***\n")).toBe(4);
    expect(wordAt("the tide", 8)).toEqual({ from: 4, to: 8 });
    expect(wordAt("a  b", 2)).toBeUndefined();
  });

  test("a comparison marks what came and went", () => {
    const spans = wordDiff("the grey sea", "the green sea");
    const only = (kind?: string) =>
      spans.filter((span) => span.kind !== kind).map((span) => span.text);
    expect(only("ins").join("")).toBe("the grey sea");
    expect(only("del").join("")).toBe("the green sea");
  });

  test("names match whole words, longest first, in any case", () => {
    const matcher = new Matcher([
      { id: id(1), names: ["Mara"] },
      { id: id(2), names: ["Mara Vell", "mara"] },
    ]);
    expect(matcher.scan("MARA VELL and Mara, not Marathon")).toEqual([
      { from: 0, to: 9, candidates: [id(2)] },
      { from: 14, to: 18, candidates: [id(1), id(2)] },
    ]);
    expect(matcher.scan("Mara", id(1))[0]!.candidates).toEqual([id(2)]);
  });

  test("placeholders", () => {
    const text = "TK at dawn. [todo: name] [a real aside] STK";
    expect(scanPlaceholders(text).map((one) => one.marker)).toEqual(["TK", "[todo: name]"]);
    expect(snippet(`${"a".repeat(50)}TK\nnext`, 50, 52)).toBe(`…${"a".repeat(40)}TK`);
  });
});
