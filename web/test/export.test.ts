import { readFile } from "node:fs/promises";
import { basename } from "node:path";
import { describe, expect, it } from "vitest";
import { exportEngine } from "../src/app/export-engine";
import { Project } from "../src/doc/project";

const engine = exportEngine(async (url) => {
  const name = basename(url.split("?")[0]!);
  const bytes = await readFile(new URL(`../src/exporter/${name}`, import.meta.url));
  return new Blob([bytes]).stream();
});
const options = { title: "The Lighthouse", author: "A. Writer", sceneTitles: false };
const text = (bytes: Uint8Array) => new TextDecoder("latin1").decode(bytes);

function novel(): Uint8Array {
  const project = Project.create("The Lighthouse");
  const scene = project.createChapter(project.root("manuscript")!, "The storm");
  project.node(scene)!.body!.insert(0, "Rain hammered the glass.");
  const left = project.createChapter(project.root("manuscript")!, "Left out");
  project.node(left)!.body!.insert(0, "Nobody reads this.");
  project.setIncluded(project.node(left)!.parent!, false);
  project.commit();
  return project.doc.export({ mode: "snapshot" });
}

describe("the desktop exporter in the browser", () => {
  it("counts only what goes in the book", async () => {
    expect(await engine.count(novel(), options)).toEqual({ chapters: 1, scenes: 1, words: 4 });
  });

  it("writes every format", async () => {
    const snapshot = novel();
    const markdown = new TextDecoder().decode(await engine.render(snapshot, options, "md"));
    expect(markdown).toContain("Rain hammered the glass.");
    expect(markdown).not.toContain("Nobody reads this.");
    for (const format of ["docx", "epub"] as const)
      expect(text(await engine.render(snapshot, options, format)).slice(0, 2)).toBe("PK");
    expect(text(await engine.render(snapshot, options, "pdf")).slice(0, 5)).toBe("%PDF-");
  });

  it("draws a picture of a passage", async () => {
    const png = await engine.picture("Rain hammered the glass.", "The Lighthouse", true, false);
    expect(text(png).slice(1, 4)).toBe("PNG");
    expect(new DataView(png.buffer, png.byteOffset).getUint32(16)).toBe(1200);
  });

  it("backs up the project with its files", async () => {
    const files = [{ path: "assets/map.png", bytes: new Uint8Array([1, 2, 3]) }];
    const zip = text(await engine.backup("The Lighthouse", novel(), files));
    for (const name of ["project.loro", "project.json", "assets/map.png"])
      expect(zip).toContain(`The Lighthouse/${name}`);
  });

  it("makes safe file names", async () => {
    expect(await engine.fileStem("What: now?")).toBe("What now");
  });
});
