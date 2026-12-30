import { expect, test } from "vitest";
import { keys } from "../src/app/keys";

test.each([
  ["Mod+S", "⌘S", "Ctrl+S"],
  ["Mod+Shift+Enter", "⇧⌘Enter", "Ctrl+Shift+Enter"],
  ["Mod+Alt+4", "⌥⌘4", "Ctrl+Alt+4"],
  ["Mod+,", "⌘,", "Ctrl+,"],
  ["Mod+\\", "⌘\\", "Ctrl+\\"],
])("%s", (chord, mac, other) => {
  expect(keys(chord, true)).toBe(mac);
  expect(keys(chord, false)).toBe(other);
});
