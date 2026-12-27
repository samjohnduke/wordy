import init from "loro-crdt/web/loro_wasm.js";
import wasmUrl from "loro-crdt/web/loro_wasm_bg.wasm?url";

let ready: Promise<unknown> | undefined;

/** Must resolve before any Loro class is used. */
export function loadLoro(): Promise<unknown> {
  return (ready ??= init({ module_or_path: wasmUrl }));
}
