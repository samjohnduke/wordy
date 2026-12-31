import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { bestRank, matchRank } from "../src/app/match";
import { familyNamed, parseTheme, themes, themeVariables } from "../src/app/themes";

const file = (name: string) =>
  readFileSync(new URL(`../../crates/wordy-app/themes/${name}.json`, import.meta.url), "utf8");

test("the desktop's theme files read as they are", () => {
  for (const name of ["wordy", "catppuccin", "high-contrast"])
    expect(
      parseTheme(file(name), name)
        .themes.map(({ mode }) => mode)
        .sort(),
    ).toEqual(["dark", "light"]);
  expect(themes.families().map(({ name }) => name)).toEqual([
    "Default",
    "Wordy",
    "Catppuccin",
    "High contrast",
  ]);
});

test("a theme can only bring colours", () => {
  const { themes } = parseTheme(
    JSON.stringify({
      name: "Odd",
      themes: [{ mode: "light", colors: { background: "url(//x.test)", foreground: "#123456" } }],
    }),
    "odd",
  );
  expect(themes[0]!.colors).toEqual({ foreground: "#123456" });
  expect(() => parseTheme("{", "broken")).toThrow();
  expect(() => parseTheme("{}", "empty")).toThrow("no light or dark theme");
});

test("Wordy is the style sheet's own colours, and an unknown theme falls back to it", () => {
  expect(themeVariables(familyNamed("Wordy"))).toEqual([]);
  expect(familyNamed("Long gone").name).toBe("Wordy");
  for (const [, color] of themeVariables(familyNamed("Catppuccin")))
    expect(color).toMatch(/^light-dark\(#[\da-f]+, #[\da-f]+\)$/i);
});

test("typing finds the closest title first", () => {
  expect(matchRank("Harbour at dawn", "har")).toBe(3);
  expect(matchRank("The harbour", "har")).toBe(2);
  expect(matchRank("Chapter 1", "chp1")).toBe(1);
  expect(matchRank("Chapter 1", "xyz")).toBe(0);
  expect(bestRank("Mara Vance", ["The Pilot"], "pil")).toBe(2);
  expect(bestRank("Mara Vance", ["The Pilot"], "tpt")).toBe(0);
});
