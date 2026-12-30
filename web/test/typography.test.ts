import { describe, expect, test } from "vitest";
import { smarten, smartReplacement } from "../src/editor/typography";

// The cases are the desktop app's, in `wordy-editor/src/typography.rs`.

test.each([
  ["", '"', 0, "“"],
  ["He said ", '"', 0, "“"],
  ["word", '"', 0, "”"],
  ["(", '"', 0, "“"],
  ["don", "'", 0, "’"],
  [" ", "'", 0, "‘"],
  ['"I never—', '"', 0, "”"],
  ["a-", "-", 1, "—"],
  ["a..", ".", 2, "…"],
])("%j + %s", (before, typed, remove, insert) =>
  expect(smartReplacement(before, typed)).toEqual({ remove, insert }),
);

test.each([
  ["a", "-"],
  ["a.", "."],
  ["abc", "d"],
  ["", " "],
])("%j + %s is left alone", (before, typed) =>
  expect(smartReplacement(before, typed)).toBeUndefined(),
);

describe("typed from the start", () => {
  test.each([
    ['"I never--" She left.', "“I never—” She left."],
    ['She left--"Wait!"', "She left—“Wait!”"],
    ['"No," he said--"never--"', "“No,” he said—“never—”"],
    ["'I never--' She left.", "‘I never—’ She left."],
    ["She left--'Wait!'", "She left—‘Wait!’"],
    ["\"He said 'I never--'\"", "“He said ‘I never—’”"],
    ["\"She yelled--'Stop!'--and ran--\"", "“She yelled—‘Stop!’—and ran—”"],
    ["'I don't--'", "‘I don’t—’"],
    ["'Get 'em off, I--'", "‘Get ’em off, I—’"],
    ["I don't--'Stop!'", "I don’t—‘Stop!’"],
    ["'Tis late. 'Twas", "’Tis late. ‘Twas"],
    ["get 'em, in the '90s.", "get ’em, in the ’90s."],
    ["the word 'cause' is", "the word ‘cause’ is"],
    ["'Embers glow", "‘Embers glow"],
    ["''Tis late,' he said", "‘’Tis late,’ he said"],
  ])("%s", (typed, text) => expect(smarten("", typed)).toBe(text));
});

test.each([
  ["He said ", '"no"', "“no”"],
  ["“I never—", '"', "”"],
  ["a-", "-b", "-b"],
  ["‘tis", " true", " true"],
  ["", "don't", "don’t"],
])("after %j, %j", (before, text, smart) => expect(smarten(before, text)).toBe(smart));
