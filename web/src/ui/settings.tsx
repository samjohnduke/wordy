import { useState } from "react";
import { keys, MAC } from "../app/keys";
import { DEFAULT_PREFS, prefs, type Theme } from "../app/prefs";
import { useCanWrite, usePrefs, useProjectStore, useSnapshot, useWorkspace } from "./hooks";

const THEMES: Record<Theme, string> = {
  system: "Match this device",
  light: "Light",
  dark: "Dark",
};
const READING_SHORTCUTS: [string, string][] = [
  [keys("Mod+P"), "Open anything"],
  [keys("Mod+Shift+F"), "Search the project"],
  [keys("Mod+F"), "Find on this page"],
  [keys("Mod+J"), "Show a name’s card"],
  [MAC ? "⌘-click" : "Ctrl+click", "Open a name’s page"],
  [keys("Mod+Shift+D"), "Focus mode"],
  [keys("Mod+Shift+Y"), "Typewriter scrolling"],
];
const WRITING_SHORTCUTS: [string, string][] = [
  [keys("Mod+Z"), "Undo writing, moving, renaming or trashing"],
  [keys("Mod+Shift+Z"), "Redo"],
  [keys(MAC ? "Mod+Alt+F" : "Mod+H"), "Replace on this page"],
  [`${keys("Mod+K")} or [[`, "Link a character or place"],
  [keys("Mod+Shift+M"), "Comment"],
  [`${keys("Mod+Shift+Enter")} or ***`, "Scene break"],
  [keys("Mod+Alt+0"), "Paragraph"],
  [`${keys("Mod+Alt+1")} / 2 / 3`, "Headings"],
  [keys("Mod+Alt+4"), "Quote"],
  [keys("Mod+Shift+H"), "Highlight"],
];

export function Settings() {
  const { project, room } = useProjectStore();
  const workspace = useWorkspace();
  const canWrite = useCanWrite();
  const spellcheck = useSnapshot((snapshot) => snapshot.spellcheck);
  const { dictionary, role, status } = useSnapshot((snapshot) => snapshot.room);
  const { theme, fontSize, width, indent, typewriter } = usePrefs();
  const [word, setWord] = useState("");
  return (
    <div className="page-scroll">
      <div className="settings">
        <header>
          <h1>Settings</h1>
          <button type="button" className="button" onClick={() => workspace.open("home")}>
            Back to the project
          </button>
        </header>
        <section>
          <h2>This browser</h2>
          <fieldset className="themes">
            <legend>Appearance</legend>
            {(Object.keys(THEMES) as Theme[]).map((one) => (
              <label key={one}>
                <input
                  type="radio"
                  name="theme"
                  checked={theme === one}
                  onChange={() => prefs.set({ theme: one })}
                />
                <span className="specimen" data-theme={one} aria-hidden="true">
                  Aa
                </span>
                {THEMES[one]}
              </label>
            ))}
          </fieldset>
          <div className="sample-page prose" aria-hidden="true">
            <p>
              The keeper had not slept in three days. The lamp turned, and turned, and the sea came
              up the rocks like something hungry.
            </p>
            <p>She counted the ships she could not see.</p>
          </div>
          <label>
            Text size
            <input
              type="range"
              min={14}
              max={28}
              value={fontSize}
              onChange={(event) => prefs.set({ fontSize: event.target.valueAsNumber })}
            />
            <output>{fontSize}px</output>
          </label>
          <label>
            Page width
            <input
              type="range"
              min={480}
              max={960}
              step={20}
              value={width}
              onChange={(event) => prefs.set({ width: event.target.valueAsNumber })}
            />
            <output>{width}px</output>
          </label>
          <label>
            <input
              type="checkbox"
              checked={indent}
              onChange={(event) => prefs.set({ indent: event.target.checked })}
            />
            Indent paragraphs, as in a book
          </label>
          <label>
            <input
              type="checkbox"
              checked={typewriter}
              onChange={(event) => prefs.set({ typewriter: event.target.checked })}
            />
            Keep the line being written in the middle of the screen
          </label>
          <button
            type="button"
            className="button"
            onClick={() => {
              const { sidebar, textPanel, worldPanel } = prefs.get();
              prefs.set({ ...DEFAULT_PREFS, sidebar, textPanel, worldPanel });
            }}
          >
            Reset to defaults
          </button>
        </section>
        <section>
          <h2>This project</h2>
          <label>
            <input
              type="checkbox"
              checked={spellcheck}
              disabled={!canWrite}
              onChange={(event) => project.setSpellcheck(event.target.checked)}
            />
            Check spelling
          </label>
          {(canWrite || dictionary.length > 0) && (
            <p className="quiet">
              Your browser checks spelling here, with its own dictionary. The words you add below
              are for Wordy on your computer.
            </p>
          )}
          {dictionary.length > 0 && <p className="words">{dictionary.join(", ")}</p>}
          {canWrite && (
            <form
              className="inline"
              onSubmit={(event) => {
                event.preventDefault();
                if (word.trim()) room.addWord(word.trim());
                setWord("");
              }}
            >
              <input
                value={word}
                disabled={status !== "live"}
                placeholder="Add a word"
                aria-label="Add a word to the dictionary"
                onChange={(event) => setWord(event.target.value)}
              />
              <button type="submit" className="button" disabled={status !== "live"}>
                Add
              </button>
            </form>
          )}
          <p>
            {role === "owner" ? (
              <>
                <a href="/account">Share this project</a> or manage your computers on your account
                page.
              </>
            ) : (
              <a href="/account">Your account and computers</a>
            )}
          </p>
        </section>
        <section>
          <h2>Shortcuts</h2>
          <dl className="shortcuts">
            {[...READING_SHORTCUTS, ...(canWrite ? WRITING_SHORTCUTS : [])].map(([chord, does]) => (
              <div key={chord}>
                <dt>
                  <kbd>{chord}</kbd>
                </dt>
                <dd>{does}</dd>
              </div>
            ))}
          </dl>
        </section>
      </div>
    </div>
  );
}
