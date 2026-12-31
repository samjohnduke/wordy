import { type ExportEngine, exportEngine } from "./export-engine";

const engine = exportEngine(async (url) => {
  const response = await fetch(url);
  if (!response.ok || !response.body) throw new Error("The exporter couldn’t be downloaded.");
  return response.body;
});

export interface Call {
  id: number;
  method: keyof ExportEngine;
  args: unknown[];
}
export interface Answer {
  id: number;
  result?: unknown;
  error?: string;
  /** The module trapped, so its memory can't be trusted any more. */
  crashed?: boolean;
}

addEventListener("message", async ({ data: { id, method, args } }: MessageEvent<Call>) => {
  let answer: Answer;
  try {
    const run = engine[method] as (...args: unknown[]) => Promise<unknown>;
    answer = { id, result: await run(...args) };
  } catch (error) {
    const crashed = error instanceof WebAssembly.RuntimeError;
    answer = { id, error: error instanceof Error ? error.message : String(error), crashed };
  }
  postMessage(answer);
});
