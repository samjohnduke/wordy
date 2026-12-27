export type Theme = "system" | "light" | "dark";
export interface Prefs {
  theme: Theme;
  fontSize: number;
  width: number;
  indent: boolean;
  typewriter: boolean;
  sidebar: boolean;
  textPanel: boolean;
  worldPanel: boolean;
}
export const DEFAULT_PREFS: Prefs = {
  theme: "system",
  fontSize: 19,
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

export function applyPrefs() {
  const { style, dataset } = document.documentElement;
  if (current.theme === "system") delete dataset.theme;
  else dataset.theme = current.theme;
  style.setProperty("--prose-size", `${current.fontSize}px`);
  style.setProperty("--prose-width", `${current.width}px`);
  style.setProperty("--prose-indent", current.indent ? "1.5em" : "0");
  style.setProperty("--prose-gap", current.indent ? "0" : "0.8em");
}
