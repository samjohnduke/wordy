import { describe, expect, test } from "vitest";
import { facts, place } from "../src/app/name-card";
import { Project } from "../src/doc/project";
import type { NodeId } from "../src/doc/schema";

const project = () => Project.create("Book");

function entity(
  book: Project,
  title: string,
  template?: string,
  fields: Record<string, string> = {},
): NodeId {
  const id = book.createNode(book.root("world")!, "entity", title);
  book.edit(id, (node) => {
    if (template) node.set("template", template);
    for (const [key, value] of Object.entries(fields)) node.setField(key, value);
  });
  return id;
}

describe("what the card says", () => {
  test("a character", () => {
    const book = project();
    const mara = entity(book, "Mara", "character", {
      role: "Smuggler",
      age: "34",
      pronunciation: "MAH-ra",
      physical: "Tall,\n\nwith a burnt hand.",
      personality: "Wary",
      backstory: "She set the fire",
    });
    book.edit(mara, (node) => {
      node.addTo("aliases", "the Heron");
      for (const name of ["Ana", "Bo", "Cy", "Di"])
        node.addRecord("relations", { to: entity(book, name), kind: "friend of", note: "" });
    });
    expect(facts(book, mara)).toEqual({
      id: mara,
      name: "Mara",
      line: "Smuggler · age 34",
      said: "MAH-ra",
      also: "the Heron",
      about: "Tall, with a burnt hand.",
      relations: ["Ana", "Bo", "Cy"].map((name) => ({ kind: "friend of", name })),
      blank: false,
    });
  });

  test("an empty character has no details, whether or not its type was ever set", () => {
    const book = project();
    for (const template of ["character", undefined])
      expect(facts(book, entity(book, "Tobias", template))).toMatchObject({
        line: "Character",
        blank: true,
      });
    expect(facts(book, entity(book, "Ines", "character", { age: "9" }))).toMatchObject({
      line: "Character · age 9",
      blank: false,
    });
  });

  test("a place", () => {
    const book = project();
    const port = entity(book, "Port Sel", "location", {
      type: "Harbour town",
      region: "The Reach",
      demographics: "Fishers",
      description: "Salt and tar.",
      role: "stray",
    });
    expect(facts(book, port)).toMatchObject({
      line: "Harbour town · The Reach",
      about: "Salt and tar.",
    });
  });

  test.each([
    ["character", { motivation: "Revenge", backstory: "She set the fire" }, "Motivation: Revenge"],
    ["character", { backstory: "She set the fire" }, ""],
    ["object", { owner: "Mara" }, "Owner: Mara"],
    ["culture", { customs: "Salt at the door" }, "Customs: Salt at the door"],
    ["custom", { notes: "A rumour" }, "A rumour"],
  ])("a %s falls back to its first detail, never the backstory", (template, fields, about) => {
    const book = project();
    expect(facts(book, entity(book, "One", template, fields))!.about).toBe(about);
  });

  test("nothing in the trash", () => {
    const book = project();
    const [mara, tobias] = [entity(book, "Mara"), entity(book, "Tobias")];
    book.edit(mara, (node) => node.addRecord("relations", { to: tobias, kind: "", note: "" }));
    book.trashNode(tobias);
    expect(facts(book, tobias)).toBeUndefined();
    expect(facts(book, mara)!.relations).toEqual([]);
  });
});

test("the card is below the name, above when there is no room, and inside the window", () => {
  const at = (left: number, top: number, view = { width: 1000, height: 700 }) =>
    place({ left, top, width: 40, height: 30 }, { width: 300, height: 120 }, view);
  expect(at(200, 100)).toEqual({ left: 200, top: 134 });
  expect(at(200, 600)).toEqual({ left: 200, top: 476 });
  expect(at(900, 100)).toEqual({ left: 692, top: 134 });
  expect(at(-20, 100)).toEqual({ left: 8, top: 134 });
  expect(at(200, 60, { width: 1000, height: 160 })).toEqual({ left: 200, top: 32 });
});
