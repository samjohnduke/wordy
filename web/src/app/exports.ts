import { type BackupFile, type ExportOptions, exporter, type Format, saveFile } from "./exporter";
import type { ProjectStore } from "./store";

const TYPES: Record<Format, string> = {
  docx: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  epub: "application/epub+zip",
  pdf: "application/pdf",
  md: "text/markdown",
};

export const snapshotOf = ({ project }: ProjectStore) => project.doc.export({ mode: "snapshot" });

export function exportOptions({ project, snapshot }: ProjectStore): ExportOptions {
  const details = project.bookDetails;
  return { ...details, title: details.title.trim() || snapshot.name };
}

export async function exportBook(store: ProjectStore, format: Format): Promise<string> {
  const options = exportOptions(store);
  const bytes = await exporter.render(snapshotOf(store), options, format);
  const name = `${await exporter.fileStem(options.title)}.${format}`;
  saveFile(bytes, name, TYPES[format]);
  return name;
}

/** The same folder the desktop app keeps, in one file. */
export async function backUp(
  store: ProjectStore,
  onProgress: (done: number, of: number) => void,
): Promise<string> {
  const { assets, dictionary } = store.snapshot.room;
  const files: BackupFile[] = [];
  for (const path of assets.keys()) {
    onProgress(files.length + 1, assets.size);
    const file = await store.download(path, "application/octet-stream");
    files.push({ path: `assets/${path}`, bytes: new Uint8Array(await file.arrayBuffer()) });
  }
  if (dictionary.length)
    files.push({
      path: "dictionary.txt",
      bytes: new TextEncoder().encode(`${dictionary.join("\n")}\n`),
    });
  const stem = await exporter.fileStem(store.snapshot.name);
  const zip = await exporter.backup(stem, snapshotOf(store), files);
  const name = `${stem}.zip`;
  saveFile(zip, name, "application/zip");
  return name;
}
