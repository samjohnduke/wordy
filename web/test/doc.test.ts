import { describe, expect, test } from "vitest";
import {
  addDays,
  daysBetween,
  localDate,
  requiredPace,
  streak,
  wordsPerDay,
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

  test("restore goes back to the old place", () => {
    const { project, manuscript } = book();
    const one = project.createNode(manuscript, "chapter", "Two");
    const [a, b, c, d] = ["a", "b", "c", "d"].map((title) =>
      project.createNode(one, "scene", title),
    ) as [NodeId, NodeId, NodeId, NodeId];
    for (const order of [
      [b, c],
      [c, b],
    ]) {
      project.trashNode(b);
      project.trashNode(c);
      for (const id of order) project.restoreNode(id);
      expect(titles(project, one)).toEqual(["a", "b", "c", "d"]);
    }
    project.trashNode(d);
    project.restoreNode(d);
    expect(titles(project, one)).toEqual(["a", "b", "c", "d"]);

    project.trashNode(b);
    project.deleteNode(a);
    project.deleteNode(c);
    project.restoreNode(b);
    expect(titles(project, one)).toEqual(["d", "b"]);
  });

  test("restoring without a live parent goes to the end", () => {
    const { project, manuscript, chapter, scene } = book();
    const two = project.createNode(manuscript, "chapter", "Two");
    project.trashNode(scene);
    project.trashNode(chapter);
    project.restoreNode(scene);
    expect(project.children(manuscript)).toEqual([two, scene]);

    const third = project.createNode(two, "scene", "Third");
    project.moveNode(third, project.trash("manuscript")!, "inside");
    project.restoreNode(third);
    expect(project.children(manuscript)).toEqual([two, scene, third]);
  });

  test("the place is noted as the desktop app notes it, and does not outlive its use", () => {
    const { project, manuscript, chapter, scene } = book();
    const place = (id: NodeId) =>
      project.doc.getTree("nodes").getNodeByID(id)!.data.get("trashed_from");
    const last = project.createNode(chapter, "scene", "Last");
    project.trashNode(scene);
    expect(place(scene)).toEqual([chapter, "", last]);
    project.restoreNode(scene);
    expect(place(scene)).toBeUndefined();
    project.trashNode(chapter);
    project.trashNode(chapter);
    expect(place(chapter)).toEqual([manuscript, "", ""]);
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
    project.beginSession("2026-12-27", 100);
    project.updateSession("2026-12-27", 150, 30);
    project.updateSession("2026-12-27", 180, 20);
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

describe("today's words", () => {
  const today = localDate();
  const yesterday = addDays(today, -1);
  const scene = (project: Project, parent: NodeId, words: number) => {
    const id = project.createNode(parent, "scene", "S");
    write(project, id, `${"word ".repeat(words)}\n`);
    return id;
  };
  const on = (project: Project, date: string) => {
    const session = project.sessions().find((one) => one.date === date);
    return session ? session.end - session.start : 0;
  };
  const saved = (project: Project) => {
    project.updateSession(today, project.manuscriptWords(), 0);
    return on(project, today);
  };

  test("trashing scenes is not writing", () => {
    const { project, manuscript, chapter } = book();
    scene(project, chapter, 300);
    const loose = scene(project, manuscript, 200);
    project.beginSession(yesterday, 0);
    project.updateSession(yesterday, 500, 0);
    project.beginDay(today, 500);
    scene(project, manuscript, 40);
    expect(saved(project)).toBe(40);

    project.trashNode(chapter);
    expect(on(project, today)).toBe(40);
    expect(saved(project)).toBe(40);
    project.trashNode(loose);
    expect(saved(project)).toBe(40);
    project.restoreNode(chapter);
    expect(saved(project)).toBe(40);
    project.deleteNode(loose);
    project.deleteNode(chapter);
    expect(saved(project)).toBe(40);
    expect(streak(project.sessions(), today)).toBe(2);
    expect(on(project, yesterday)).toBe(500);
  });

  test("duplicating a scene or leaving it out of the book is not writing", () => {
    const { project, manuscript } = book();
    const id = scene(project, manuscript, 500);
    project.beginSession(yesterday, 0);
    project.updateSession(yesterday, 500, 0);
    project.beginDay(today, 500);
    scene(project, manuscript, 40);
    expect(saved(project)).toBe(40);
    const copy = project.duplicateNode(id);
    expect(saved(project)).toBe(40);
    project.trashNode(copy);
    expect(saved(project)).toBe(40);
    project.setIncluded(id, false);
    expect(saved(project)).toBe(40);
    project.setIncluded(id, true);
    expect(saved(project)).toBe(40);
  });

  test("trashing first thing in the day starts from yesterday", () => {
    const { project, manuscript } = book();
    const old = scene(project, manuscript, 500);
    project.beginSession(yesterday, 0);
    project.updateSession(yesterday, 500, 0);
    project.trashNode(old);
    expect(on(project, today)).toBe(0);
    scene(project, manuscript, 25);
    expect(saved(project)).toBe(25);
  });

  test("deleting text still counts against today", () => {
    const { project, manuscript } = book();
    const id = scene(project, manuscript, 100);
    project.beginDay(today);
    project.node(id)!.body!.delete(0, 50);
    project.commit();
    expect(saved(project)).toBe(-10);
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
  });
});

describe("text", () => {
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

  test("placeholders", () => {
    const text = "TK at dawn. [todo: name] [a real aside] STK";
    expect(scanPlaceholders(text).map((one) => one.marker)).toEqual(["TK", "[todo: name]"]);
    expect(snippet(`${"a".repeat(50)}TK\nnext`, 50, 52)).toBe(`…${"a".repeat(40)}TK`);
  });
});

describe("names in the text", () => {
  const id = (n: number) => `${n}@1` as NodeId;
  const entity = (n: number, ...names: string[]) => ({ id: id(n), names });
  const found = (matcher: Matcher, text: string) =>
    matcher.scan(text).map(({ from, to }) => text.slice(from, to));

  test("match whole words only", () => {
    const matcher = new Matcher([entity(1, "Anna", "the captain"), entity(2, "Annabel")]);
    expect(matcher.scan("Anna met Annabel, the captain. Hannah too.")).toEqual([
      { from: 0, to: 4, candidates: [id(1)] },
      { from: 9, to: 16, candidates: [id(2)] },
      { from: 18, to: 29, candidates: [id(1)] },
    ]);
  });

  test("need a capital when the name has one", () => {
    const matcher = new Matcher([entity(1, "Will", "Grace")]);
    const text = "Will said grace. She will go, WILL! Grace won't.";
    expect(found(matcher, text)).toEqual(["Will", "WILL", "Grace"]);
  });

  test("match in any case when the name is lowercase", () => {
    const matcher = new Matcher([entity(1, "the ledger")]);
    const text = "The ledger. He shut the ledger. THE LEDGER";
    expect(found(matcher, text)).toEqual(["The ledger", "the ledger", "THE LEDGER"]);
  });

  test("keep the capital of each word", () => {
    const text =
      "The Harbourmaster met the Harbourmaster, not the harbourmaster. THE HARBOURMASTER";
    for (const name of ["the Harbourmaster", "The Harbourmaster"]) {
      expect(found(new Matcher([entity(1, name)]), text)).toEqual([
        "The Harbourmaster",
        "the Harbourmaster",
        "THE HARBOURMASTER",
      ]);
    }
    const matcher = new Matcher([entity(1, "Will Turner")]);
    expect(found(matcher, "will Turner, Will turner, Will Turner")).toEqual(["Will Turner"]);
  });

  test("may share a spelling with different capitals", () => {
    const matcher = new Matcher([entity(1, "Hope"), entity(2, "hope")]);
    expect(matcher.scan("hope and Hope").map((one) => one.candidates)).toEqual([
      [id(2)],
      [id(1), id(2)],
    ]);
    const both = new Matcher([entity(1, "Hope", "hope")]);
    expect(both.scan("Hope")[0]!.candidates).toEqual([id(1)]);
  });

  test("follow the same rule with accents", () => {
    const matcher = new Matcher([entity(1, "Élise"), entity(2, "élève")]);
    expect(found(matcher, "Élise, élise, ÉLISE. Élève")).toEqual(["Élise", "ÉLISE", "Élève"]);
    expect(found(matcher, "İİ Élise")).toEqual(["Élise"]);
  });

  test("a rejected long name does not hide a short one", () => {
    const matcher = new Matcher([entity(1, "Will"), entity(2, "Will Power")]);
    expect(found(matcher, "Will power. Will Powers. Will Power")).toEqual([
      "Will",
      "Will",
      "Will Power",
    ]);
  });

  test("can be shared, and an entity can be left out", () => {
    const matcher = new Matcher([entity(1, "Sam"), entity(2, "Sam", "Samantha")]);
    expect(matcher.scan("Sam and Samantha").map((one) => one.candidates)).toEqual([
      [id(1), id(2)],
      [id(2)],
    ]);
    expect(matcher.scan("Sam and Samantha", id(2))).toEqual([
      { from: 0, to: 3, candidates: [id(1)] },
    ]);
  });

  test("match before a possessive", () => {
    const matcher = new Matcher([entity(1, "Sam")]);
    const hits = matcher.scan("Sam's lamp. Sam\u2019s boat. Samson's.");
    expect(hits.map(({ from, to }) => [from, to])).toEqual([
      [0, 3],
      [12, 15],
    ]);
  });

  test("find nothing when there are none", () => {
    expect(new Matcher([]).scan("anything")).toEqual([]);
  });
});
