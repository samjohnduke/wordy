/** Fonts someone added to this browser. Their files stay here and are never sent anywhere. */
export interface OwnFont {
  file: string;
  family: string;
  weight: number;
  italic: boolean;
}
interface StoredFont extends OwnFont {
  bytes: ArrayBuffer;
}

export const BUNDLED_FONT = "Libertinus Serif";

const FAMILY = 1;
const TYPOGRAPHIC_FAMILY = 16;

/** Reads the family, weight and slant out of a TrueType or OpenType file. */
export function describeFont(bytes: ArrayBuffer, file: string): OwnFont {
  const known: OwnFont = {
    file,
    family: file.replace(/\.\w+$/, ""),
    weight: 400,
    italic: false,
  };
  const view = new DataView(bytes);
  try {
    if (![0x00010000, 0x4f54544f, 0x74727565].includes(view.getUint32(0))) return known;
    const tables = new Map<string, number>();
    for (let index = 0; index < view.getUint16(4); index++) {
      const at = 12 + index * 16;
      const tag = String.fromCharCode(...new Uint8Array(bytes, at, 4));
      tables.set(tag, view.getUint32(at + 8));
    }
    const os2 = tables.get("OS/2");
    if (os2 !== undefined) {
      known.weight = Math.min(1000, Math.max(1, view.getUint16(os2 + 4)));
      known.italic = (view.getUint16(os2 + 62) & 1) === 1;
    }
    const names = tables.get("name");
    if (names === undefined) return known;
    const text = names + view.getUint16(names + 4);
    const found = new Map<number, string>();
    for (let index = 0; index < view.getUint16(names + 2); index++) {
      const at = names + 6 + index * 12;
      const [platform, , , id, length, offset] = [0, 2, 4, 6, 8, 10].map((by) =>
        view.getUint16(at + by),
      ) as [number, number, number, number, number, number];
      if (found.has(id) || (id !== FAMILY && id !== TYPOGRAPHIC_FAMILY)) continue;
      const coding = platform === 1 ? "macintosh" : "utf-16be";
      const name = new TextDecoder(coding).decode(new Uint8Array(bytes, text + offset, length));
      if (name.trim()) found.set(id, name.trim());
    }
    known.family = found.get(TYPOGRAPHIC_FAMILY) ?? found.get(FAMILY) ?? known.family;
  } catch (error) {
    if (!(error instanceof RangeError)) throw error;
  }
  return known;
}

const asPromise = <T>(request: IDBRequest<T>) =>
  new Promise<T>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
async function stored<T>(mode: IDBTransactionMode, work: (store: IDBObjectStore) => IDBRequest<T>) {
  const opening = indexedDB.open("wordy-fonts", 1);
  opening.onupgradeneeded = () => opening.result.createObjectStore("fonts", { keyPath: "file" });
  const db = await asPromise(opening);
  try {
    return await asPromise(work(db.transaction("fonts", mode).objectStore("fonts")));
  } finally {
    db.close();
  }
}

const faces = new Map<string, FontFace>();
let own: readonly OwnFont[] = [];
const listeners = new Set<() => void>();
function changed(next: OwnFont[]) {
  own = next.sort((a, b) => a.family.localeCompare(b.family) || a.weight - b.weight);
  for (const listener of listeners) listener();
}
const drop = (file: string) => {
  const face = faces.get(file);
  if (face) document.fonts.delete(face);
  faces.delete(file);
};
async function use({ file, family, weight, italic, bytes }: StoredFont) {
  const face = new FontFace(family, bytes, {
    weight: String(weight),
    style: italic ? "italic" : "normal",
  });
  await face.load();
  drop(file);
  document.fonts.add(face);
  faces.set(file, face);
}

let loading: Promise<void> | undefined;
export const fonts = {
  own: () => own,
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  },
  load() {
    loading ??= (async () => {
      const found = await stored<StoredFont[]>("readonly", (store) => store.getAll());
      const usable: OwnFont[] = [];
      for (const { bytes, ...font } of found)
        await use({ ...font, bytes }).then(
          () => usable.push(font),
          () => console.warn("Couldn’t load the font", font.file),
        );
      if (usable.length) changed(usable);
    })().catch((error: unknown) => console.warn("Couldn’t load added fonts", error));
    return loading;
  },
  async add(file: File) {
    const bytes = await file.arrayBuffer();
    const font = describeFont(bytes, file.name);
    await use({ ...font, bytes }).catch(() => {
      throw new Error("this browser can’t read it as a font");
    });
    await stored("readwrite", (store) => store.put({ ...font, bytes }));
    changed([...own.filter((one) => one.file !== font.file), font]);
  },
  async remove(file: string) {
    await stored("readwrite", (store) => store.delete(file));
    drop(file);
    changed(own.filter((one) => one.file !== file));
  },
};

const COMMON = [
  "American Typewriter",
  "Arial",
  "Avenir Next",
  "Baskerville",
  "Book Antiqua",
  "Bookman Old Style",
  "Calibri",
  "Cambria",
  "Charter",
  "Cochin",
  "Constantia",
  "Courier New",
  "Didot",
  "Garamond",
  "Georgia",
  "Gill Sans",
  "Helvetica Neue",
  "Hoefler Text",
  "Iowan Old Style",
  "Liberation Serif",
  "Menlo",
  "Noto Serif",
  "Optima",
  "Palatino",
  "Palatino Linotype",
  "Segoe UI",
  "Times New Roman",
  "Trebuchet MS",
  "Verdana",
];

/** The common fonts this computer has: text set in one that is missing is as wide as the fallback. */
export function installedFonts(): string[] {
  const context = document.createElement("canvas").getContext("2d");
  if (!context) return [];
  const width = (font: string) => {
    context.font = `72px ${font}`;
    return context.measureText("mmmmmwwwllliiAa&0").width;
  };
  const fallbacks = ["monospace", "serif", "sans-serif"];
  const plain = fallbacks.map(width);
  return COMMON.filter((name) =>
    fallbacks.some((fallback, index) => width(`"${name}", ${fallback}`) !== plain[index]),
  );
}

type LocalFonts = { queryLocalFonts?: () => Promise<{ family: string }[]> };
export const canListFonts = () => "queryLocalFonts" in window;
/** Every font on this computer. The browser asks first. */
export async function everyFont(): Promise<string[]> {
  const found = (await (window as LocalFonts).queryLocalFonts?.()) ?? [];
  return [...new Set(found.map(({ family }) => family))];
}
