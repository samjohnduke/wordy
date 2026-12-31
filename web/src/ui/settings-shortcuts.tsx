import { REPLACE_KEYS } from "../app/commands";
import { keys, MAC } from "../app/keys";
import { useCanWrite } from "./hooks";

interface Shortcut {
  keys: string;
  does: string;
  writing?: boolean;
}

const either = (...chords: string[]) => chords.map((chord) => keys(chord)).join(" / ");
const GROUPS: Record<string, Shortcut[]> = {
  Navigation: [
    {
      keys: keys("Mod+P"),
      does: "Quick open: jump to any chapter, character or note; type > for commands",
    },
    {
      keys: keys("Mod+E"),
      does: "Focus the sidebar (arrows move, Enter opens, F2 renames, Delete moves to trash, Esc returns)",
    },
    { keys: either("Mod+Alt+↓", "Mod+Alt+↑"), does: "Next / previous page in this list" },
    { keys: keys("Mod+0"), does: "Home" },
    { keys: keys("Mod+,"), does: "Settings" },
    { keys: keys("Mod+Shift+F"), does: "Search the project" },
    { keys: keys("Mod+Shift+R"), does: "Show or hide the side panel" },
    { keys: keys("Mod+Alt+T"), does: "Switch between light and dark" },
  ],
  Writing: [
    {
      keys: keys("Mod+Shift+D"),
      does: "Focus mode: just the page, other paragraphs dimmed (Esc leaves)",
    },
    {
      keys: keys("Mod+Shift+Y"),
      does: "Typewriter scrolling: the line you are writing stays centred",
    },
    {
      keys: keys("Mod+J"),
      does: "Show the card for the name at the cursor (or rest the pointer on a name)",
    },
    { keys: MAC ? "⌘-click" : "Ctrl+click", does: "Open the full sheet for a name" },
    {
      keys: keys("Mod+Alt+N"),
      does: "New chapter, character or note next to the selection",
      writing: true,
    },
    {
      keys: either("Mod+Z", "Mod+Shift+Z"),
      does: "Undo / redo, in the text or for what you last moved, renamed, added or trashed",
      writing: true,
    },
    { keys: keys("Mod+S"), does: "Check that everything is saved" },
    { keys: keys("Mod+F"), does: "Find on this page" },
    { keys: keys(REPLACE_KEYS), does: "Find and replace on this page", writing: true },
    { keys: either("Mod+G", "Mod+Shift+G"), does: "Next / previous match" },
  ],
  Formatting: [
    { keys: either("Mod+B", "Mod+I", "Mod+U"), does: "Bold / italic / underline" },
    { keys: keys("Mod+Shift+H"), does: "Highlight" },
    { keys: keys("Mod+\\"), does: "Clear formatting" },
    { keys: `${keys("Mod+Alt+0")} / 1 / 2 / 3`, does: "Paragraph / heading 1 / 2 / 3" },
    { keys: keys("Mod+Alt+4"), does: "Quote" },
    { keys: `${keys("Mod+Shift+Enter")} or ***`, does: "Scene break" },
    { keys: either("Mod+K", "Mod+Shift+L"), does: "Insert link / remove link" },
    {
      keys: either("Mod+Shift+M", "Mod+Shift+E"),
      does: "Add comment / edit comment at the cursor",
    },
    { keys: "[[", does: "Link a character or place (type to filter, Enter to insert)" },
  ].map((one) => ({ ...one, writing: true })),
};

export function Shortcuts() {
  const canWrite = useCanWrite();
  return (
    <>
      {Object.entries(GROUPS).map(([group, all]) => {
        const shown = all.filter(({ writing }) => canWrite || !writing);
        return (
          shown.length > 0 && (
            <section key={group}>
              <h2>{group}</h2>
              <dl className="shortcuts">
                {shown.map((one) => (
                  <div key={one.keys}>
                    <dt>
                      <kbd>{one.keys}</kbd>
                    </dt>
                    <dd>{one.does}</dd>
                  </div>
                ))}
              </dl>
            </section>
          )
        );
      })}
      <p className="quiet">
        Your browser keeps a few keys for itself, such as the ones that switch and close tabs. For
        those, press {keys("Mod+P")} and type &gt; to find the command by name.
      </p>
    </>
  );
}
