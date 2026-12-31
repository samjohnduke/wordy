import catppuccin from "../../../crates/wordy-app/themes/catppuccin.json";
import highContrast from "../../../crates/wordy-app/themes/high-contrast.json";
import wordy from "../../../crates/wordy-app/themes/wordy.json";
import { prefs, readStored, store } from "./prefs";

/** The app's colours, and where a theme file keeps each one. */
const FROM_FILE = {
  "--paper": "background",
  "--paper-2": "sidebar.background",
  "--paper-3": "accent.background",
  "--ink": "foreground",
  "--muted": "muted.foreground",
  "--rule": "border",
  "--hairline": "sidebar.border",
  "--sheet": "popover.background",
  "--accent": "primary.background",
  "--accent-hover": "primary.hover.background",
  "--on-accent": "primary.foreground",
} as const;
type Token = keyof typeof FROM_FILE;
type Colors = Partial<Record<string, string>>;

interface ThemeFile {
  name: string;
  themes: { name: string; mode: string; shadow?: boolean; colors: Colors }[];
}
export interface Family {
  name: string;
  about: string;
  light: Colors;
  dark: Colors;
  flat: boolean;
  /** The file someone added this from. */
  own?: string;
}

const STOCK: ThemeFile = {
  name: "Default",
  themes: [
    {
      name: "Default Light",
      mode: "light",
      colors: {
        background: "#ffffff",
        "sidebar.background": "#fafafa",
        "accent.background": "#f5f5f5",
        foreground: "#0a0a0a",
        "muted.foreground": "#666666",
        border: "#e5e5e5",
        "sidebar.border": "#e5e5e5",
        "popover.background": "#ffffff",
        "primary.background": "#171717",
        "primary.hover.background": "#262626",
        "primary.foreground": "#fafafa",
      },
    },
    {
      name: "Default Dark",
      mode: "dark",
      colors: {
        background: "#0a0a0a",
        "sidebar.background": "#171717",
        "accent.background": "#262626",
        foreground: "#fafafa",
        "muted.foreground": "#a1a1a1",
        border: "#262626",
        "sidebar.border": "#262626",
        "popover.background": "#0a0a0a",
        "primary.background": "#fafafa",
        "primary.hover.background": "#f5f5f5",
        "primary.foreground": "#171717",
      },
    },
  ],
};
const [stockLight, stockDark] = STOCK.themes.map(({ colors }) => colors) as [Colors, Colors];

function family(file: ThemeFile, about: string, name = file.name): Family {
  const half = (mode: string) => file.themes.find((theme) => theme.mode === mode);
  const [light, dark] = [half("light"), half("dark")];
  return {
    name,
    about,
    light: light?.colors ?? stockLight,
    dark: dark?.colors ?? stockDark,
    flat: (light ?? dark)?.shadow === false,
  };
}

const BUILT_IN: [ThemeFile, string, string][] = [
  [STOCK, "Default", "Neutral greys: the stock look."],
  [wordy as ThemeFile, "Wordy", "Cream page, ink and oxblood, like the website and the icon."],
  [catppuccin as ThemeFile, "Catppuccin", "Catppuccin Latte by day and Mocha by night."],
  [
    highContrast as ThemeFile,
    "High contrast",
    "Black on white or white on black, hard borders, no shadows.",
  ],
];
const BUILT_IN_FAMILIES = BUILT_IN.map(([file, name, about]) => family(file, about, name));

const COLOR = /^#(?:[\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i;
const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** Reads a theme file made for the desktop app. Anything that isn't a hex colour is left out. */
export function parseTheme(text: string, stem: string): ThemeFile {
  let file: unknown;
  try {
    file = JSON.parse(text);
  } catch {
    throw new Error("it isn’t a JSON file");
  }
  const listed = isRecord(file) && Array.isArray(file.themes) ? file.themes : [];
  const themes = listed.filter(isRecord).flatMap((theme) => {
    if (!isRecord(theme.colors) || (theme.mode !== "light" && theme.mode !== "dark")) return [];
    const colors = Object.fromEntries(
      Object.entries(theme.colors).filter(
        (entry): entry is [string, string] => typeof entry[1] === "string" && COLOR.test(entry[1]),
      ),
    );
    const { mode } = theme;
    return [{ name: String(theme.name ?? stem), mode, shadow: theme.shadow !== false, colors }];
  });
  if (!themes.length) throw new Error("there is no light or dark theme in it");
  const name = isRecord(file) && typeof file.name === "string" ? file.name.trim() : "";
  return { name: name || stem, themes };
}

function aboutOwn({ themes }: ThemeFile): string {
  const has = (mode: string) => themes.some((theme) => theme.mode === mode);
  if (!has("dark")) return "Light half only; the stock dark fills in.";
  if (!has("light")) return "Dark half only; the stock light fills in.";
  return "Light and dark halves.";
}

const KEY = "wordy-themes";
const MAX_FILE_BYTES = 200_000;
type Stored = Record<string, string>;

const stemOf = (file: string) => file.replace(/\.json$/i, "");

function readFamilies(files: Stored): Family[] {
  const families = [...BUILT_IN_FAMILIES];
  for (const [file, text] of Object.entries(files)) {
    const parsed = parseTheme(text, stemOf(file));
    const taken = families.some(({ name }) => name === parsed.name);
    const name = taken ? `${parsed.name} (${stemOf(file)})` : parsed.name;
    families.push({ ...family(parsed, aboutOwn(parsed), name), own: file });
  }
  return families;
}

function readFiles(): Stored {
  const files = readStored<Stored>(KEY, {});
  try {
    readFamilies(files);
    return files;
  } catch {
    return {};
  }
}
let files = readFiles();
let families = readFamilies(files);
const listeners = new Set<() => void>();
function keep(next: Stored) {
  families = readFamilies(next);
  files = next;
  store(KEY, files);
  for (const listener of listeners) listener();
}

export const themes = {
  families: () => families,
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  },
  async add(file: File) {
    if (file.size > MAX_FILE_BYTES) throw new Error("it is too big to be a theme");
    const text = await file.text();
    parseTheme(text, stemOf(file.name));
    keep({ ...files, [file.name]: text });
  },
  remove(file: string) {
    const { [file]: _, ...rest } = files;
    keep(rest);
  },
  /** The theme as a file to change and add back. */
  source({ name, own }: Family): string {
    if (own) return files[own]!;
    return JSON.stringify(BUILT_IN.find(([, builtIn]) => builtIn === name)![0], undefined, 2);
  },
};

export const familyNamed = (name: string): Family =>
  families.find((one) => one.name === name) ?? families.find((one) => one.name === "Wordy")!;

/** Both halves of a theme, for a small picture of it. */
export const specimenColors = ({ light, dark }: Family) =>
  Object.fromEntries(
    [light, dark].flatMap((half, index) => {
      const [mode, stock] = index ? ["dark", stockDark] : ["light", stockLight];
      return [
        [`--${mode}`, half["popover.background"] ?? stock["popover.background"]],
        [`--${mode}-ink`, half["primary.background"] ?? stock["primary.background"]],
      ];
    }),
  );

/** The style sheet's own colours are Wordy's, so that family sets nothing. */
export function themeVariables({ name, own, light, dark }: Family): [Token, string][] {
  if (name === "Wordy" && !own) return [];
  return (Object.keys(FROM_FILE) as Token[]).map((token) => {
    const key = FROM_FILE[token];
    return [token, `light-dark(${light[key] ?? stockLight[key]}, ${dark[key] ?? stockDark[key]})`];
  });
}

function applyTheme() {
  const { style, dataset } = document.documentElement;
  const chosen = familyNamed(prefs.get().family);
  for (const token of Object.keys(FROM_FILE)) style.removeProperty(token);
  for (const [token, color] of themeVariables(chosen)) style.setProperty(token, color);
  dataset.flat = String(chosen.flat);
}
/** Keeps the page in the chosen colours from here on. */
export function wearTheme() {
  applyTheme();
  prefs.subscribe(applyTheme);
  themes.subscribe(applyTheme);
}
