import { type CSSProperties, type ReactNode, useState, useSyncExternalStore } from "react";
import { saveFile } from "../app/exporter";
import { BUNDLED_FONT, canListFonts, everyFont, fonts, installedFonts } from "../app/fonts";
import { keys } from "../app/keys";
import { prefs, TEXT_DEFAULTS, type Theme } from "../app/prefs";
import { type Family, familyNamed, specimenColors, themes } from "../app/themes";
import { useCanWrite, usePrefs, useProjectStore, useSnapshot, useWorkspace } from "./hooks";
import { IconButton } from "./kit";

const useFamilies = () => useSyncExternalStore(themes.subscribe, themes.families);
const useOwnFonts = () => useSyncExternalStore(fonts.subscribe, fonts.own);

function Specimen({ family, theme }: { family: Family; theme: Theme }) {
  return (
    <span
      className="specimen"
      style={specimenColors(family) as CSSProperties}
      data-theme={theme}
      aria-hidden="true"
    >
      {theme !== "dark" && <span className="light">Aa</span>}
      {theme !== "light" && <span className="dark">Aa</span>}
    </span>
  );
}

const LIGHTS: Record<Theme, string> = {
  system: "Match this device",
  light: "Light",
  dark: "Dark",
};

export function AppearanceSettings() {
  const families = useFamilies();
  const { theme, family } = usePrefs();
  const chosen = familyNamed(family);
  return (
    <>
      <section>
        <h2 id="family">Theme</h2>
        <div className="themes" role="radiogroup" aria-labelledby="family">
          {families.map((one) => (
            <label key={one.name}>
              <input
                type="radio"
                name="family"
                checked={one === chosen}
                onChange={() => prefs.set({ family: one.name })}
              />
              <Specimen family={one} theme="system" />
              {one.name}
              <small>{one.about}</small>
            </label>
          ))}
        </div>
        <p className="quiet">
          Each theme has a light half and a dark half. Light or dark, below, picks which one shows.
        </p>
      </section>
      <section>
        <h2 id="light">Light or dark</h2>
        <div className="themes" role="radiogroup" aria-labelledby="light">
          {(Object.keys(LIGHTS) as Theme[]).map((one) => (
            <label key={one}>
              <input
                type="radio"
                name="theme"
                checked={theme === one}
                onChange={() => prefs.set({ theme: one })}
              />
              <Specimen family={chosen} theme={one} />
              {LIGHTS[one]}
            </label>
          ))}
        </div>
        <p className="quiet">
          Follow this device’s light or dark setting, or choose one. The sun or moon button at the
          bottom left and {keys("Mod+Alt+T")} switch between light and dark, and set the choice
          here.
        </p>
      </section>
    </>
  );
}

function Slider({
  label,
  unit = "px",
  value,
  onChange,
  ...range
}: {
  label: string;
  unit?: string;
  value: number;
  onChange: (value: number) => void;
  min: number;
  max: number;
  step: number;
}) {
  return (
    <label>
      {label}
      <input
        type="range"
        value={value}
        onChange={(event) => onChange(event.target.valueAsNumber)}
        {...range}
      />
      <output>
        {value}
        {unit}
      </output>
    </label>
  );
}

export function TextSettings() {
  const workspace = useWorkspace();
  const { project } = useProjectStore();
  const canWrite = useCanWrite();
  const spellcheck = useSnapshot((snapshot) => snapshot.spellcheck);
  const { font, fontSize, leading, width, indent, typewriter } = usePrefs();
  return (
    <>
      <div className="sample-page prose" aria-hidden="true">
        <p>
          She walked to the window and looked out at the rain, thinking of nothing in particular.
        </p>
        <p>The quick brown fox jumps over the lazy dog; 0123456789.</p>
      </div>
      <section>
        <h2>Type</h2>
        <FontChoice font={font} />
        <p className="quiet">{BUNDLED_FONT} comes with Wordy and is what the PDF export uses.</p>
        <Slider
          label="Text size"
          min={12}
          max={36}
          step={1}
          value={fontSize}
          onChange={(fontSize) => prefs.set({ fontSize })}
        />
        <Slider
          label="Line spacing"
          unit=""
          min={1.2}
          max={2.2}
          step={0.05}
          value={leading}
          onChange={(leading) => prefs.set({ leading })}
        />
        <Slider
          label="Column width"
          min={440}
          max={1100}
          step={40}
          value={width}
          onChange={(width) => prefs.set({ width })}
        />
        <p className="quiet">
          Column width is the widest the text gets; it narrows with the window. Headings scale with
          the size.
        </p>
      </section>
      <section>
        <h2 id="paragraphs">Paragraphs</h2>
        <div role="radiogroup" aria-labelledby="paragraphs" className="choices">
          <label>
            <input
              type="radio"
              name="indent"
              checked={indent}
              onChange={() => prefs.set({ indent: true })}
            />
            Indent first line
          </label>
          <label>
            <input
              type="radio"
              name="indent"
              checked={!indent}
              onChange={() => prefs.set({ indent: false })}
            />
            Space between
          </label>
        </div>
        <p className="quiet">
          How one paragraph is told from the next. Exports have their own setting.
        </p>
        <button
          type="button"
          className="button"
          onClick={() => {
            prefs.set(TEXT_DEFAULTS);
            workspace.notify("The text settings are back to how they started.");
          }}
        >
          Reset to defaults
        </button>
      </section>
      <section>
        <h2>While you write</h2>
        <label>
          <input
            type="checkbox"
            checked={typewriter}
            onChange={(event) => prefs.set({ typewriter: event.target.checked })}
          />
          Keep the line being written in the middle of the screen
        </label>
        <label>
          <input
            type="checkbox"
            checked={spellcheck}
            disabled={!canWrite}
            onChange={(event) => project.setSpellcheck(event.target.checked)}
          />
          Check spelling while typing in this project
        </label>
        <Dictionary />
      </section>
    </>
  );
}

function FontChoice({ font }: { font: string }) {
  const own = useOwnFonts();
  const workspace = useWorkspace();
  const [installed, setInstalled] = useState(installedFonts);
  const added = [...new Set(own.map(({ family }) => family))];
  const missing = font && !added.includes(font) && !installed.includes(font);
  const options = (names: string[]): ReactNode =>
    names.map((name) => (
      <option key={name} value={name}>
        {name}
      </option>
    ));
  return (
    <div className="font-choice">
      <label>
        Font
        <select value={font} onChange={(event) => prefs.set({ font: event.target.value })}>
          <option value="">{BUNDLED_FONT}</option>
          {added.length > 0 && <optgroup label="Added by you">{options(added)}</optgroup>}
          <optgroup label="On this computer">
            {options(installed)}
            {missing && <option value={font}>{font}</option>}
          </optgroup>
        </select>
      </label>
      {canListFonts() && (
        <button
          type="button"
          className="button"
          onClick={() =>
            workspace.attempt(async () => {
              const found = await everyFont();
              if (found.length) setInstalled(found);
              workspace.notify(
                found.length
                  ? "Every font on this computer is now in the list."
                  : "Your browser didn’t share the list of fonts.",
              );
            })
          }
        >
          List every font…
        </button>
      )}
    </div>
  );
}

function Dictionary() {
  const { room } = useProjectStore();
  const canWrite = useCanWrite();
  const { dictionary, status } = useSnapshot((snapshot) => snapshot.room);
  const [word, setWord] = useState("");
  if (!canWrite && !dictionary.length) return null;
  return (
    <>
      <p className="quiet">
        Your browser checks spelling here, with its own dictionary. The words you add below are for
        Wordy on your computer.
      </p>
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
    </>
  );
}

function Files({
  label,
  accept,
  add,
  children,
}: {
  label: string;
  accept: string;
  add: (file: File) => Promise<void>;
  children?: ReactNode;
}) {
  const [errors, setErrors] = useState<string[]>([]);
  return (
    <>
      {errors.map((error) => (
        <p key={error} role="alert">
          {error}
        </p>
      ))}
      <div className="actions">
        <label className="button file">
          {label}
          <input
            type="file"
            multiple
            accept={accept}
            onChange={async ({ target }) => {
              const failed: string[] = [];
              for (const file of target.files ?? [])
                await add(file).catch((error: unknown) =>
                  failed.push(`${file.name}: ${error instanceof Error ? error.message : error}`),
                );
              target.value = "";
              setErrors(failed);
            }}
          />
        </label>
        {children}
      </div>
    </>
  );
}

export function AdvancedSettings() {
  const families = useFamilies();
  const ownFonts = useOwnFonts();
  const workspace = useWorkspace();
  const chosen = familyNamed(usePrefs().family);
  return (
    <>
      <section>
        <h2>Your themes</h2>
        <p className="quiet">
          Theme files made for Wordy on your computer work here too. They are kept in this browser
          and show up under Appearance. To make your own, save a copy of one, change its colours and
          add it.
        </p>
        <ul className="listing">
          {families.map(
            ({ name, own, about }) =>
              own && (
                <li key={own}>
                  <span>
                    {name}
                    <small>{about}</small>
                  </span>
                  <IconButton
                    icon="close"
                    label={`Remove ${name}`}
                    onClick={() => themes.remove(own)}
                  />
                </li>
              ),
          )}
        </ul>
        <Files label="Add themes…" accept=".json,application/json" add={themes.add}>
          <button
            type="button"
            className="button"
            onClick={() => {
              const stem = chosen.name.toLowerCase().replace(/[^a-z\d]+/g, "-");
              saveFile(
                new TextEncoder().encode(themes.source(chosen)),
                `my-${stem}.json`,
                "application/json",
              );
            }}
          >
            Save a copy of {chosen.name}
          </button>
        </Files>
      </section>
      <section>
        <h2>Your fonts</h2>
        <p className="quiet">
          Font files you add stay in this browser and can be chosen under Text.
        </p>
        <ul className="listing">
          {ownFonts.map(({ file, family }) => (
            <li key={file}>
              <span>
                {family}
                <small>{file}</small>
              </span>
              <IconButton
                icon="close"
                label={`Remove ${file}`}
                onClick={() => workspace.attempt(() => fonts.remove(file))}
              />
            </li>
          ))}
        </ul>
        <Files label="Add fonts…" accept=".ttf,.otf,.woff,.woff2" add={fonts.add} />
      </section>
      <section>
        <h2>Server</h2>
        <p>This browser syncs with {location.host}.</p>
        <p className="quiet">
          In a browser, Wordy always syncs with the site it was opened from. If you run your own
          Wordy server, open Wordy at that server’s address. Wordy on your computer has a setting
          for it in the same place.
        </p>
      </section>
    </>
  );
}
