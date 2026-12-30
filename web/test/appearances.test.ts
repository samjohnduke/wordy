import { expect, test } from "vitest";
import { placeOf } from "../src/app/mentions";
import { readOutline } from "../src/app/outline";
import { Project } from "../src/doc/project";

test("an appearance says which chapter it is in", () => {
  const project = Project.create("Book");
  const manuscript = project.root("manuscript")!;
  const act = project.createNode(manuscript, "act", "Act One");
  const chapter = project.createNode(act, "chapter", "Chapter 3");
  const nodes = [
    project.createNode(chapter, "scene", "The Ferry"),
    project.createNode(act, "scene", "Interlude"),
    project.createNode(manuscript, "scene", "Prologue"),
    project.createNode(project.root("world")!, "entity", "The Mill"),
    project.createNode(project.root("notes")!, "note", "Tides"),
  ];
  const outline = readOutline(project);
  expect(nodes.map((id) => placeOf(outline, outline.nodes.get(id)!))).toEqual([
    "Chapter 3",
    "Act One",
    undefined,
    "World",
    "Notes",
  ]);
});
