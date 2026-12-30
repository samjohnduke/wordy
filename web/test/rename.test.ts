import { expect, test } from "vitest";
import { renameOffer, usesMissedWithout } from "../src/app/rename";
import { Project } from "../src/doc/project";
import type { NodeId } from "../src/doc/schema";

test("a rename asks once, and only about what is in the text", () => {
  const offer = (linked: number, scenes: number, unlinked: number) =>
    renameOffer("Tom", "Thomas", linked, scenes, unlinked);
  expect(offer(0, 0, 0)).toBeUndefined();

  const links = offer(3, 1, 0)!;
  expect(links.message).toBe("Also replace 3 linked mentions in the text?");
  expect(links.detail).toBe("“Tom” becomes “Thomas” under its links, in 1 scene.");
  expect(links.answers.some((answer) => answer.recognise)).toBe(false);

  const names = offer(0, 0, 1)!;
  expect(names.message).toBe("Also recognise “Tom” as “Thomas”?");
  expect(names.answers.some((answer) => answer.replace)).toBe(false);

  const both = offer(1, 1, 2)!;
  expect(both.detail).toBe(
    "Replacing changes 1 linked mention in 1 scene to “Thomas”. " +
      "Recognising adds “Tom” as another name, for 2 unlinked uses, and changes no text.",
  );
  for (const { answers } of [links, names, both])
    expect(answers.at(-1)).toMatchObject({ replace: false, recognise: false });
});

test("counts the unlinked uses only the old name would find", () => {
  const project = Project.create("Book");
  const world = project.root("world")!;
  const thomas = project.createNode(world, "entity", "Thomas");
  project.createNode(world, "entity", "Tom Thumb");
  const scene = project.createNode(project.root("manuscript")!, "scene", "One");
  const write = (id: NodeId, text: string) => {
    project.node(id)!.ensureBody().insert(0, text);
    project.commit();
  };
  write(scene, "Tom met Tom Thumb. Tom left. Tomorrow, Thomas.");
  project.node(scene)!.ensureBody().mark({ start: 0, end: 3 }, "link", thomas);
  project.commit();
  write(thomas, "Tom is tall.");

  expect(usesMissedWithout(project, thomas, "Tom")).toBe(1);
  expect(usesMissedWithout(project, thomas, "thomas")).toBe(0);
  expect(usesMissedWithout(project, thomas, "Bram")).toBe(0);

  const other = project.createNode(world, "entity", "Tom");
  expect(usesMissedWithout(project, thomas, "Tom")).toBe(0);
  project.trashNode(other);
  expect(usesMissedWithout(project, thomas, "Tom")).toBe(1);
  project.edit(thomas, (node) => node.addTo("aliases", "Tom"));
  expect(usesMissedWithout(project, thomas, "Tom")).toBe(0);
});
