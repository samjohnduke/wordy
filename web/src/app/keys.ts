export const MAC =
  typeof navigator !== "undefined" && /Mac|iP(?:hone|[oa]d)/.test(navigator.platform);

const MAC_NAMES = { Alt: "⌥", Shift: "⇧", Mod: "⌘" };
const OTHER_NAMES = { Mod: "Ctrl", Alt: "Alt", Shift: "Shift" };

/** A shortcut such as `Mod+Shift+F` as this kind of computer writes it. */
export function keys(chord: string, mac = MAC): string {
  const parts = chord.split("+");
  const key = parts.pop()!;
  const names = Object.entries(mac ? MAC_NAMES : OTHER_NAMES);
  const held = names.filter(([name]) => parts.includes(name)).map(([, shown]) => shown);
  return [...held, key].join(mac ? "" : "+");
}

export const withKeys = (label: string, chord: string) => `${label} (${keys(chord)})`;
