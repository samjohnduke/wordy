import type { ExportEngine } from "./export-engine";
import type { Answer, Call } from "./exporter.worker";

export type Format = "docx" | "epub" | "pdf" | "md";
export interface ExportOptions {
  title: string;
  author: string;
  sceneTitles: boolean;
}
export interface Counts {
  chapters: number;
  scenes: number;
  words: number;
}
export interface BackupFile {
  path: string;
  bytes: Uint8Array;
}

let worker: Worker | undefined;
let calls = 0;
const waiting = new Map<number, { resolve: (value: never) => void; reject: (e: Error) => void }>();

function start(): Worker {
  const started = new Worker(new URL("./exporter.worker.ts", import.meta.url), { type: "module" });
  const stop = () => {
    for (const { reject } of waiting.values()) reject(new Error("The exporter stopped."));
    waiting.clear();
    started.terminate();
    worker = undefined;
  };
  started.addEventListener("message", ({ data }: MessageEvent<Answer>) => {
    const call = waiting.get(data.id);
    waiting.delete(data.id);
    if (data.error === undefined) call?.resolve(data.result as never);
    else call?.reject(new Error(data.error));
    if (data.crashed) stop();
  });
  started.addEventListener("error", stop);
  return started;
}

function ask<M extends keyof ExportEngine>(method: M) {
  return (...args: Parameters<ExportEngine[M]>): ReturnType<ExportEngine[M]> =>
    new Promise((resolve, reject) => {
      const id = ++calls;
      waiting.set(id, { resolve, reject });
      worker ??= start();
      worker.postMessage({ id, method, args } satisfies Call);
    }) as ReturnType<ExportEngine[M]>;
}

export const exporter: ExportEngine = {
  count: ask("count"),
  render: ask("render"),
  picture: ask("picture"),
  backup: ask("backup"),
  fileStem: ask("fileStem"),
};

export function saveFile(
  bytes: Uint8Array | Blob,
  name: string,
  type = "application/octet-stream",
) {
  const blob = bytes instanceof Blob ? bytes : new Blob([bytes as BlobPart], { type });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}
