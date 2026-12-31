import type { BackupFile, Counts, ExportOptions, Format } from "./exporter";
import loadBook, * as book from "../exporter/book.js";
import bookUrl from "../exporter/book_bg.wasm.bin?url";
import loadPdf, * as pdf from "../exporter/book_pdf.js";
import pdfUrl from "../exporter/book_pdf_bg.wasm.bin?url";

type Read = (url: string) => Promise<ReadableStream<Uint8Array>>;

/** The Rust exporter. Its PDF half is four times the size of the rest, so it loads when needed. */
export function exportEngine(read: Read) {
  const compiled = async (url: string) => {
    const wasm = (await read(url)).pipeThrough(
      new DecompressionStream("gzip") as ReadableWritablePair<Uint8Array, Uint8Array>,
    );
    return new Response(wasm as BodyInit, { headers: { "Content-Type": "application/wasm" } });
  };
  const once = <T>(load: () => Promise<T>) => {
    let loading: Promise<T> | undefined;
    return () => {
      loading ??= load().catch((error: unknown) => {
        loading = undefined;
        throw error;
      });
      return loading;
    };
  };
  const withBook = once(async () => {
    await loadBook({ module_or_path: compiled(bookUrl) });
    return book;
  });
  const withPdf = once(async () => {
    await loadPdf({ module_or_path: compiled(pdfUrl) });
    return pdf;
  });
  const compile = (
    module: typeof book | typeof pdf,
    snapshot: Uint8Array,
    { title, author, sceneTitles }: ExportOptions,
  ) => new module.Book(snapshot, title, author, sceneTitles);

  return {
    async count(snapshot: Uint8Array, options: ExportOptions): Promise<Counts> {
      const compiledBook = compile(await withBook(), snapshot, options);
      const { chapters, scenes, words } = compiledBook;
      compiledBook.free();
      return { chapters, scenes, words };
    },
    async render(snapshot: Uint8Array, options: ExportOptions, format: Format) {
      const module = await (format === "pdf" ? withPdf() : withBook());
      const compiledBook = compile(module, snapshot, options);
      try {
        return compiledBook.render(format);
      } finally {
        compiledBook.free();
      }
    },
    async picture(text: string, attribution: string, wide: boolean, dark: boolean) {
      return (await withBook()).picture(text, attribution, wide, dark);
    },
    async backup(folder: string, snapshot: Uint8Array, files: BackupFile[]) {
      const backup = new (await withBook()).Backup(folder, snapshot);
      for (const { path, bytes } of files) backup.add(path, bytes);
      return backup.finish();
    },
    async fileStem(title: string) {
      return (await withBook()).fileStem(title);
    },
  };
}
export type ExportEngine = ReturnType<typeof exportEngine>;
