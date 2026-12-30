import { beforeEach, describe, expect, test, vi } from "vitest";
import { askAfterRename, usesOf, whereUsed } from "../src/app/rename";
import { ProjectStore } from "../src/app/store";
import { Workspace } from "../src/app/workspace";
import { Project } from "../src/doc/project";
import type { NodeId } from "../src/doc/schema";

beforeEach(() => void vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} }));

function book() {
  const { doc } = Project.create("Book");
  const store = new ProjectStore("p", doc, undefined, undefined);
  const { project } = store;
  const world = project.root("world")!;
  const entry = (title: string) => project.createNode(world, "entity", title);
  const scene = (text: string, title = "One") => {
    const id = project.createNode(project.root("manuscript")!, "scene", title);
    write(id, text);
    return id;
  };
  const write = (id: NodeId, text: string) => {
    project.node(id)!.ensureBody().insert(0, text);
    project.commit();
  };
  const link = (id: NodeId, entity: NodeId, start: number, end: number) => {
    project.node(id)!.body!.mark({ start, end }, "link", entity);
    project.commit();
  };
  /** As the app does it: the new title is stored, then the text follows. */
  const rename = (id: NodeId, to: string) => {
    const from = project.node(id)!.title;
    store.rename(id, to);
    store.replaceName(id, from, to);
  };
  const text = (id: NodeId) => project.node(id)!.text;
  return { store, project, entry, scene, write, link, rename, text };
}

test("changes whole words that match in case, possessives included", () => {
  const { entry, scene, rename, text } = book();
  const mara = entry("Mara");
  const one = scene("Mara met Marama. Mara’s coat, Mara's hat, mara. “Mara!”");
  rename(mara, "Marta");
  expect(text(one)).toBe("Marta met Marama. Marta’s coat, Marta's hat, mara. “Marta!”");
});

test("follows how the old name was written", () => {
  const { entry, scene, rename, text } = book();
  const keeper = entry("The Harbourmaster");
  const one = scene("The Harbourmaster rose. “THE HARBOURMASTER!” But the Harbourmaster sat.");
  rename(keeper, "The Warden");
  expect(text(one)).toBe("The Warden rose. “THE WARDEN!” But the Warden sat.");

  const captain = entry("the captain");
  const two = scene("The captain rose, and the captain sat.");
  rename(captain, "the skipper");
  expect(text(two)).toBe("The skipper rose, and the skipper sat.");
});

test("leaves uses that could mean, or are linked to, another entry", () => {
  const { project, entry, scene, link, rename, text } = book();
  const tom = entry("Tom");
  const other = entry("Tom");
  entry("Tom Thumb");
  const one = scene("Tom, Tom, Tom and Tom Thumb.");
  link(one, tom, 0, 3);
  link(one, other, 5, 8);
  rename(tom, "Thomas");
  expect(text(one)).toBe("Thomas, Tom, Tom and Tom Thumb.");
  expect(project.node(one)!.body!.toDelta()[0]).toEqual({
    insert: "Thomas",
    attributes: { link: tom },
  });

  project.trashNode(other);
  const two = scene("Tom again.");
  expect(usesOf(project, tom, "Tom", "Thomas").map(({ node }) => node)).toContain(two);
});

test("a longer new name isn't put inside itself", () => {
  const { entry, scene, rename, text } = book();
  const mara = entry("Mara");
  const one = scene("Mara Voss, called Mara.");
  rename(mara, "Mara Voss");
  expect(text(one)).toBe("Mara Voss, called Mara Voss.");
});

test("keeps styles, links and comments around the name", () => {
  const { project, entry, scene, link, rename } = book();
  const mara = entry("Mara");
  const one = scene("So Mara left.");
  const { body } = project.node(one)!;
  body!.mark({ start: 3, end: 7 }, "bold", true);
  body!.mark({ start: 0, end: 13 }, "comment", "c1");
  link(one, mara, 3, 7);
  rename(mara, "Marta");
  expect(body!.toDelta().slice(0, 3)).toEqual([
    { insert: "So ", attributes: { comment: "c1" } },
    { insert: "Marta", attributes: { bold: true, comment: "c1", link: mara } },
    { insert: " left.", attributes: { comment: "c1" } },
  ]);
});

test("saves a version of each changed scene, and of no other", () => {
  const { project, entry, scene, rename, text } = book();
  const mara = entry("Mara");
  const [one, two] = [scene("Mara."), scene("Nobody.")];
  rename(mara, "Marta");
  const [version] = project.versions(one);
  expect(version!.label).toBe("Before Mara became Marta");
  expect(project.versionBody(version!).text).toBe("Mara.\n");
  expect(project.versions(two)).toEqual([]);
  project.restoreVersion(version!);
  expect(text(one)).toBe("Mara.");
});

describe("the question", () => {
  const ask = (from: string, to: string, text: string) => {
    const made = book();
    const workspace: Workspace = new Workspace(made.store, "home", () => {});
    const id = made.entry(to);
    made.scene(text);
    askAfterRename(workspace, id, from, to);
    return workspace.state.dialog;
  };

  test("says where the old name is", () => {
    expect(ask("Mara", "Marta", "Mara and Mara.")).toMatchObject({
      type: "renamed",
      from: "Mara",
      to: "Marta",
      where: "2 places in 1 scene",
    });
  });

  test("is left out when the old name isn't in the text", () => {
    expect(ask("Mara", "Marta", "Marama.")).toBeUndefined();
    expect(ask("Mara", "Mara ", "Mara.")).toBeUndefined();
    expect(ask("", "Marta", "Mara.")).toBeUndefined();
  });

  test("counts notes and World entries apart from scenes", () => {
    const { project, entry, scene, write } = book();
    const mara = entry("Marta");
    scene("Mara.");
    scene("Mara, Mara.");
    write(entry("Tom"), "Mara’s brother.");
    write(project.createNode(project.root("notes")!, "note", "Plan"), "Mara dies.");
    write(mara, "Mara is tall.");
    expect(whereUsed(usesOf(project, mara, "Mara", "Marta"))).toBe(
      "5 places in 2 scenes, 1 note and 1 World entry",
    );
  });
});
