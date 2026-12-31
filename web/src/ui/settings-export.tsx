import { useEffect, useState } from "react";
import { exporter, type Counts, type Format } from "../app/exporter";
import { backUp, exportBook, exportOptions, snapshotOf } from "../app/exports";
import { useCanWrite, useProjectStore, useSnapshot } from "./hooks";
import { plural, SavedInput } from "./kit";

const FORMATS: [Format, string][] = [
  ["docx", "Word (.docx)"],
  ["epub", "ePub"],
  ["pdf", "PDF"],
  ["md", "Markdown"],
];

const reason = (error: unknown) => (error instanceof Error ? error.message : String(error));

export function ExportSettings() {
  const store = useProjectStore();
  const { project } = store;
  const canWrite = useCanWrite();
  const name = useSnapshot((snapshot) => snapshot.name);
  const revision = useSnapshot((snapshot) => snapshot.revision);
  const words = useSnapshot((snapshot) => snapshot.words);
  const attached = useSnapshot((snapshot) => snapshot.room.assets.size);
  const { title, author, sceneTitles } = project.bookDetails;
  const [counts, setCounts] = useState<Counts | "failed">();
  const [busy, setBusy] = useState<"book" | "backup">();
  const [message, setMessage] = useState("");

  useEffect(() => {
    let left = false;
    const show = (next: Counts | "failed") => {
      if (!left) setCounts(next);
    };
    const waiting = setTimeout(() => {
      exporter.count(snapshotOf(store), exportOptions(store)).then(show, (error: unknown) => {
        console.warn("Couldn’t count the book", error);
        show("failed");
      });
    }, 200);
    return () => {
      left = true;
      clearTimeout(waiting);
    };
  }, [store, revision, words]);

  const run = async (what: "book" | "backup", first: string, work: () => Promise<string>) => {
    setBusy(what);
    setMessage(first);
    try {
      setMessage(`Saved ${await work()} with your downloads.`);
    } catch (error) {
      console.error(error);
      setMessage(
        navigator.onLine
          ? `That didn’t work: ${reason(error)}`
          : "That didn’t work. Exporting needs a connection the first time.",
      );
    } finally {
      setBusy(undefined);
    }
  };
  const empty = typeof counts === "object" && counts.chapters === 0;
  return (
    <>
      <section>
        <h2>Manuscript</h2>
        <label className="field">
          Title
          <SavedInput
            value={title}
            placeholder={name}
            disabled={!canWrite}
            onSave={(next) => project.setBookDetails({ title: next })}
          />
        </label>
        <label className="field">
          Author
          <SavedInput
            value={author}
            placeholder="Author name"
            disabled={!canWrite}
            onSave={(next) => project.setBookDetails({ author: next })}
          />
        </label>
        <label>
          <input
            type="checkbox"
            checked={sceneTitles}
            disabled={!canWrite}
            onChange={(event) => project.setBookDetails({ sceneTitles: event.target.checked })}
          />
          Show scene titles (otherwise a mark separates the scenes)
        </label>
      </section>
      <section>
        <h2>Export book</h2>
        <p className="quiet" data-counts>
          {counts === undefined
            ? "Reading your book…"
            : counts === "failed"
              ? "Exporting isn’t available right now. Check your connection."
              : empty
                ? "Nothing to export yet. Write something in a chapter, and check that “Include in the book” is on for it."
                : `${plural(counts.chapters, "chapter")}, ${plural(counts.scenes, "scene")}, ${plural(counts.words, "word")}. Chapters and scenes with “Include in the book” off are left out.`}
        </p>
        <div className="actions">
          {FORMATS.map(([format, label]) => (
            <button
              key={format}
              type="button"
              className="button"
              disabled={!!busy || empty}
              onClick={() => run("book", "Preparing your book…", () => exportBook(store, format))}
            >
              {label}
            </button>
          ))}
        </div>
        <p className="quiet">
          Word in standard manuscript format, ePub for e-readers, PDF typeset at A5, or plain
          Markdown.
        </p>
      </section>
      <section>
        <h2>Backup</h2>
        <p className="quiet">
          One .zip file with the whole project: your writing, attached files and dictionary. To use
          it, unzip it and open the folder as a project in Wordy on your computer.
        </p>
        <button
          type="button"
          className="button"
          disabled={!!busy}
          onClick={() =>
            run("backup", "Preparing the backup…", () =>
              backUp(store, (done, of) => setMessage(`Fetching attached file ${done} of ${of}…`)),
            )
          }
        >
          Back up project
        </button>
        {attached > 0 && (
          <p className="quiet">{plural(attached, "attached file")} will be downloaded first.</p>
        )}
      </section>
      <p role="status" className="settings-message">
        {message}
      </p>
    </>
  );
}
