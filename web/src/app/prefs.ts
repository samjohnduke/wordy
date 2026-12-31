export type Theme = "system" | "light" | "dark";
export interface Prefs {
  /** Light, dark, or whichever the device is in. */
  theme: Theme;
  /** The name of the set of colours. */
  family: string;
  /** Empty for the one that comes with Wordy. */
  font: string;
  fontSize: number;
  leading: number;
  width: number;
  indent: boolean;
  typewriter: boolean;
  sidebar: boolean;
  textPanel: boolean;
  worldPanel: boolean;
}
export const DEFAULT_PREFS: Prefs = {
  theme: "system",
  family: "Wordy",
  font: "",
  fontSize: 19,
  leading: 1.65,
  width: 680,
  indent: true,
  typewriter: false,
  sidebar: true,
  textPanel: false,
  worldPanel: true,
};
const KEY = "wordy-prefs";

/** Browsers can refuse storage altogether; preferences then last as long as the tab. */
export function readStored<T>(key: string, fallback: T): T {
  try {
    const text = localStorage.getItem(key);
    return text === null ? fallback : (JSON.parse(text) as T);
  } catch {
    return fallback;
  }
}
export function store(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    console.warn("This browser refused to remember", key);
  }
}

let current: Prefs = { ...DEFAULT_PREFS, ...readStored<Partial<Prefs>>(KEY, {}) };
const listeners = new Set<() => void>();

export const prefs = {
  get: () => current,
  set(change: Partial<Prefs>) {
    current = { ...current, ...change };
    store(KEY, current);
    applyPrefs();
    for (const listener of listeners) listener();
  },
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  },
};

export const isDark = () =>
  current.theme === "system"
    ? matchMedia("(prefers-color-scheme: dark)").matches
    : current.theme === "dark";
export const switchLight = () => prefs.set({ theme: isDark() ? "light" : "dark" });

/** The shape of the text on the page, apart from its size and colour. */
export const TEXT_DEFAULTS = (({ font, fontSize, leading, width, indent }) => ({
  font,
  fontSize,
  leading,
  width,
  indent,
}))(DEFAULT_PREFS);

export function applyPrefs() {
  const { style, dataset } = document.documentElement;
  if (current.theme === "system") delete dataset.theme;
  else dataset.theme = current.theme;
  style.setProperty("--prose-size", `${current.fontSize}px`);
  style.setProperty("--prose-leading", String(current.leading));
  style.setProperty("--prose-width", `${current.width}px`);
  style.setProperty("--prose-indent", current.indent ? "1.5em" : "0");
  style.setProperty("--prose-gap", current.indent ? "0" : "0.8em");
  if (current.font)
    style.setProperty("--prose-font", `${JSON.stringify(current.font)}, var(--serif)`);
  else style.removeProperty("--prose-font");
}
